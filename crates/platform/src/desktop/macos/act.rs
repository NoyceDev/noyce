//! Acting on a control: through its own accessibility action first, so the pointer does not
//! move and the window need not be in front; the real mouse and keyboard only as a fallback.

use std::time::{Duration, Instant};

use noyce_core::desktop::{Action, KeyChord, Mods, MouseButton, ScrollDir};
use objc2_application_services::AXUIElement;
use objc2_core_foundation::{
    CFNumber, CFPreferencesAppSynchronize, CFPreferencesCopyAppValue, CFRetained, CFString, CGPoint,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton, CGScrollEventUnit,
};

use super::super::macos_rules::{
    KeyText, chord_key, layout_was_read, named_key, press_action, scroll_action, scrolled,
    us_letters,
};
use super::ax::{self, MESSAGE_SECS};
use crate::Error;
use crate::desktop::{NOYCE_INPUT_MARK, drag_path};

/// How long the app gets to come to the front.
const FRONT_WAIT: Duration = Duration::from_secs(1);

/// Performs an action that may open a dialog or a menu. The app then does not answer until
/// that closes; the press itself has happened by then.
fn press(el: &AXUIElement, action: &str) -> Result<(), Error> {
    let began = Instant::now();
    match ax::perform(el, action) {
        Err(Error::DesktopTimeout) if began.elapsed().as_secs_f32() >= MESSAGE_SECS * 0.9 => Ok(()),
        done => done,
    }
}

fn press_any(el: &AXUIElement) -> Result<(), Error> {
    let action = press_action(&ax::action_names(el)?).ok_or(Error::DesktopNoPattern)?;
    press(el, action)
}

fn set_value(el: &AXUIElement, text: &str) -> Result<(), Error> {
    // The second guard below the daemon's: a secure field is neither read nor written.
    if ax::secure_now(el) {
        return Err(Error::DesktopNoPattern);
    }
    if !ax::settable(el, "AXValue")? {
        return Err(Error::DesktopNoPattern);
    }
    let numeric =
        ax::attribute(el, "AXValue").is_ok_and(|v| v.downcast_ref::<CFNumber>().is_some());
    if numeric {
        let n: f64 = text.trim().parse().map_err(|_| Error::DesktopNoPattern)?;
        return ax::set(el, "AXValue", CFNumber::new_f64(n).as_ref());
    }
    ax::set(el, "AXValue", CFString::from_str(text).as_ref())
}

fn expand(el: &AXUIElement, open: bool) -> Result<(), Error> {
    for name in ["AXExpanded", "AXDisclosing"] {
        if ax::settable(el, name)? {
            return ax::set_flag(el, name, open);
        }
    }
    let actions = ax::action_names(el)?;
    if !open {
        // An open menu hangs below its button.
        let menus = ax::elements(el, "AXChildren").unwrap_or_default();
        return match menus.first() {
            Some(menu) => press(menu, "AXCancel"),
            None => Ok(()),
        };
    }
    // Already open, and the app offers no way to set it: pressing again would close it.
    if ax::flag(el, "AXExpanded")? == Some(true) {
        return Ok(());
    }
    match press_action(&actions) {
        Some(action) => press(el, action),
        None if actions.iter().any(|a| a == "AXShowMenu") => press(el, "AXShowMenu"),
        None => Err(Error::DesktopNoPattern),
    }
}

fn scroll(el: &AXUIElement, dir: ScrollDir) -> Result<(), Error> {
    let actions = ax::action_names(el)?;
    if let Some(action) = scroll_action(&actions, dir) {
        return ax::perform(el, action);
    }
    let bar = match dir {
        ScrollDir::Up | ScrollDir::Down => "AXVerticalScrollBar",
        ScrollDir::Left | ScrollDir::Right => "AXHorizontalScrollBar",
    };
    if let Ok(bar) = ax::element(el, bar) {
        let now = ax::attribute(&bar, "AXValue")?;
        let now = now.downcast_ref::<CFNumber>().and_then(CFNumber::as_f64);
        let to = scrolled(now.ok_or(Error::DesktopNoPattern)?, dir);
        return ax::set(&bar, "AXValue", CFNumber::new_f64(to).as_ref());
    }
    // The control is a scroll bar itself.
    let step = match dir {
        ScrollDir::Up | ScrollDir::Left => "AXDecrement",
        ScrollDir::Down | ScrollDir::Right => "AXIncrement",
    };
    if actions.iter().any(|a| a == step) {
        return ax::perform(el, step);
    }
    Err(Error::DesktopNoPattern)
}

/// Uses the control's own accessibility action.
pub(super) fn act_on(el: &AXUIElement, action: &Action) -> Result<(), Error> {
    match action {
        Action::Invoke | Action::Toggle => press_any(el),
        Action::SetValue(text) => set_value(el, text),
        Action::Select if ax::settable(el, "AXSelected")? => ax::set_flag(el, "AXSelected", true),
        Action::Select => press_any(el),
        Action::Expand(open) => expand(el, *open),
        Action::Scroll(dir) => scroll(el, *dir),
        Action::Focus if ax::settable(el, "AXFocused")? => ax::set_flag(el, "AXFocused", true),
        Action::Focus
        | Action::TypeText(_)
        | Action::Key(_)
        | Action::ClickAt { .. }
        | Action::Click { .. }
        | Action::Hover { .. }
        | Action::Drag { .. }
        | Action::ScrollAt { .. }
        | Action::CloseWindow => Err(Error::DesktopNoPattern),
    }
}

/// Puts the window in front and waits until the keyboard is its app's and the window's.
pub(super) fn bring_to_front(app: &AXUIElement, window: &ax::El) -> Result<(), Error> {
    let in_front = || {
        ax::flag(app, "AXFrontmost").is_ok_and(|on| on == Some(true))
            && ax::element(app, "AXFocusedWindow").is_ok_and(|w| {
                // A sheet (Save, Open) has the keyboard of the window it hangs on.
                w == *window || ax::element(&w, "AXParent").is_ok_and(|on| on == *window)
            })
    };
    if ax::flag(window, "AXMinimized")? == Some(true) {
        ax::set_flag(window, "AXMinimized", false)?;
    }
    if in_front() {
        return Ok(());
    }
    // Each may be refused; what counts is where the window ends up.
    let _ = ax::set_flag(app, "AXFrontmost", true);
    let _ = ax::perform(window, "AXRaise");
    let _ = ax::set_flag(window, "AXMain", true);
    let until = Instant::now() + FRONT_WAIT;
    while !in_front() {
        if Instant::now() > until {
            return Err(Error::DesktopOs {
                call: "AXRaise",
                code: 0,
            });
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn failed(call: &'static str) -> Error {
    Error::DesktopOs { call, code: 0 }
}

/// Where Noyce's events come from: a source of its own, so that keys the person holds down
/// are not mixed into them.
fn source() -> Result<CFRetained<CGEventSource>, Error> {
    CGEventSource::new(CGEventSourceStateID::Private).ok_or(failed("CGEventSourceCreate"))
}

/// Sends an event marked as Noyce's, so the watcher does not take it for the person's.
fn post(event: &CGEvent) {
    CGEvent::set_integer_value_field(
        Some(event),
        CGEventField::EventSourceUserData,
        NOYCE_INPUT_MARK as i64,
    );
    CGEvent::post(CGEventTapLocation::SessionEventTap, Some(event));
}

fn key(source: &CGEventSource, code: u16, flags: CGEventFlags, text: &[u16]) -> Result<(), Error> {
    for down in [true, false] {
        let event = CGEvent::new_keyboard_event(Some(source), code, down)
            .ok_or(failed("CGEventCreateKeyboardEvent"))?;
        if !flags.is_empty() {
            // Keys such as the arrows bring flags of their own, which stay.
            CGEvent::set_flags(Some(&event), CGEvent::flags(Some(&event)) | flags);
        }
        if !text.is_empty() {
            // SAFETY: the pointer and length are of a live slice, which the call copies.
            unsafe {
                CGEvent::keyboard_set_unicode_string(Some(&event), text.len() as _, text.as_ptr());
            }
        }
        post(&event);
    }
    Ok(())
}

/// Types text as the keyboard would, any script.
pub(super) fn type_text(text: &str) -> Result<(), Error> {
    let source = source()?;
    for c in text.chars() {
        let none = CGEventFlags::empty();
        match c {
            '\r' => continue,
            '\n' => key(&source, 36, none, &[])?,
            '\t' => key(&source, 48, none, &[])?,
            c => key(&source, 0, none, c.encode_utf16(&mut [0; 2]))?,
        }
        // Apps drop keys from one very large burst.
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// What every key gives on the keyboard layout that is on now, without Shift and with it, as
/// a made-up press of the key says. Nothing is sent. Keys that give nothing are left out.
fn keys_of(source: Option<&CGEventSource>) -> Vec<KeyText> {
    let mut keys = Vec::new();
    for shift in [false, true] {
        for code in 0..=50u16 {
            let Some(event) = CGEvent::new_keyboard_event(source, code, true) else {
                continue;
            };
            // Said outright: a source that follows the real keyboard would bring in the keys
            // the person holds down.
            let flags = if shift {
                CGEventFlags::MaskShift
            } else {
                CGEventFlags::empty()
            };
            CGEvent::set_flags(Some(&event), flags);
            let mut text = [0u16; 4];
            let mut len = 0;
            // SAFETY: at most `text.len()` units are written to `text`, and `len` is a
            // writable local.
            unsafe {
                CGEvent::keyboard_get_unicode_string(
                    Some(&event),
                    text.len() as _,
                    &mut len,
                    text.as_mut_ptr(),
                );
            }
            let text = text.get(..len as usize).map(String::from_utf16_lossy);
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                keys.push((code, shift, text));
            }
        }
    }
    keys
}

/// Where a made-up key press can take its keyboard from. Which of them knows the layout
/// depends on the program: one without a window of its own may get it from none.
const KEYBOARDS: [(&str, Option<CGEventSourceStateID>); 4] = [
    ("private", Some(CGEventSourceStateID::Private)),
    ("session", Some(CGEventSourceStateID::CombinedSessionState)),
    ("hid", Some(CGEventSourceStateID::HIDSystemState)),
    ("none", None),
];

/// The keys as [`keys_of`] reads them from one of [`KEYBOARDS`]. None when that keyboard
/// cannot be had.
fn keys_from(state: Option<CGEventSourceStateID>) -> Option<Vec<KeyText>> {
    match state {
        Some(state) => Some(keys_of(Some(&*CGEventSource::new(state)?))),
        None => Some(keys_of(None)),
    }
}

/// The keyboard layout that is on now, from the first of [`KEYBOARDS`] that knows it. Empty
/// or without a letter when none does.
// Text Input Sources (`TISCopyCurrentKeyboardLayoutInputSource` with `UCKeyTranslate`) is not
// asked: it is for a program's first thread only, and macOS 14 and newer stop a program that
// calls it from another. This runs on a worker thread, and the first one is not free.
fn layout() -> Vec<KeyText> {
    let mut read = Vec::new();
    for (_, state) in KEYBOARDS {
        read = keys_from(state).unwrap_or_default();
        if layout_was_read(&read) {
            break;
        }
    }
    read
}

/// The name macOS has for the keyboard layout that is on (`com.apple.keylayout.US`), from the
/// person's settings. None when they do not say.
fn layout_id() -> Option<String> {
    let settings = CFString::from_static_str("com.apple.HIToolbox");
    // What this program read earlier may be from before the person changed the layout.
    CFPreferencesAppSynchronize(&settings);
    let key = CFString::from_static_str("AppleCurrentKeyboardLayoutInputSourceID");
    let id = CFPreferencesCopyAppValue(&key, &settings)?;
    id.downcast_ref::<CFString>().map(ToString::to_string)
}

/// The key that gives this character on the current keyboard layout, and whether with Shift.
/// None when there is none, or when it cannot be told.
fn key_for(c: char) -> Option<(u16, bool)> {
    let read = layout();
    // Asked only when the keys say nothing.
    let us = !layout_was_read(&read) && us_letters(layout_id().as_deref());
    chord_key(c, &read, us)
}

/// What the keyboard looks like to Noyce, in one line: for a failing test or a report of a
/// problem. Nothing the person typed is in it.
pub(super) fn keyboard_report() -> String {
    let mut out = format!("keyboard layout {:?}", layout_id());
    for (name, state) in KEYBOARDS {
        let source = state.and_then(CGEventSource::new);
        let kind = CGEventSource::keyboard_type(source.as_deref());
        match keys_from(state) {
            Some(keys) => {
                let first = |shift| {
                    let mut found = keys
                        .iter()
                        .filter(|(code, with, _)| *code == 0 && *with == shift);
                    found.next().map_or("", |(_, _, text)| text.as_str())
                };
                out += &format!(
                    "; {name}: type {kind}, {} of 102 keys give text, key 0 gives {:?} and {:?} with Shift, read {}",
                    keys.len(),
                    first(false),
                    first(true),
                    layout_was_read(&keys),
                );
            }
            None => out += &format!("; {name}: no such keyboard"),
        }
    }
    out + &format!("; a is key {:?}", key_for('a'))
}

/// Presses a key or a chord.
pub(super) fn press_key(chord: &KeyChord) -> Result<(), Error> {
    let source = source()?;
    let mut flags = CGEventFlags::empty();
    flags.set(CGEventFlags::MaskControl, chord.ctrl);
    flags.set(CGEventFlags::MaskAlternate, chord.alt);
    flags.set(CGEventFlags::MaskShift, chord.shift);
    flags.set(CGEventFlags::MaskCommand, chord.meta);
    if let Some(code) = named_key(&chord.key) {
        return key(&source, code, flags, &[]);
    }
    // A bare character is typed, whatever key it is on.
    if flags.is_empty() {
        return type_text(&chord.key);
    }
    let c = chord.key.chars().next().ok_or(Error::DesktopNoPattern)?;
    let (code, shift) = key_for(c).ok_or(Error::DesktopNoPattern)?;
    if shift {
        flags |= CGEventFlags::MaskShift;
    }
    key(&source, code, flags, &[])
}

/// How long the app gets between two mouse events to take the first.
const MOUSE_GAP: Duration = Duration::from_millis(20);

fn mouse(
    source: &CGEventSource,
    kind: CGEventType,
    (x, y): (i32, i32),
    button: CGMouseButton,
    flags: CGEventFlags,
) -> Result<CFRetained<CGEvent>, Error> {
    let at = CGPoint {
        x: f64::from(x),
        y: f64::from(y),
    };
    let event = CGEvent::new_mouse_event(Some(source), kind, at, button)
        .ok_or(failed("CGEventCreateMouseEvent"))?;
    if !flags.is_empty() {
        CGEvent::set_flags(Some(&event), flags);
    }
    Ok(event)
}

fn held(mods: Mods) -> CGEventFlags {
    let mut flags = CGEventFlags::empty();
    flags.set(CGEventFlags::MaskControl, mods.ctrl);
    flags.set(CGEventFlags::MaskAlternate, mods.alt);
    flags.set(CGEventFlags::MaskShift, mods.shift);
    flags.set(CGEventFlags::MaskCommand, mods.meta);
    flags
}

fn send(event: &CGEvent) {
    post(event);
    std::thread::sleep(MOUSE_GAP);
}

fn move_to(source: &CGEventSource, at: (i32, i32), flags: CGEventFlags) -> Result<(), Error> {
    let moved = mouse(
        source,
        CGEventType::MouseMoved,
        at,
        CGMouseButton::Left,
        flags,
    )?;
    send(&moved);
    Ok(())
}

/// Moves the pointer to a point of the screen, nothing pressed.
pub(super) fn hover(x: i32, y: i32) -> Result<(), Error> {
    let source = source()?;
    move_to(&source, (x, y), CGEventFlags::empty())
}

/// Clicks the left button at a point of the screen.
pub(super) fn click_at(x: i32, y: i32) -> Result<(), Error> {
    click(x, y, MouseButton::Left, false, Mods::default())
}

/// Clicks a button at a point, once or twice, with keys held.
pub(super) fn click(
    x: i32,
    y: i32,
    button: MouseButton,
    double: bool,
    mods: Mods,
) -> Result<(), Error> {
    let (down, up, button) = match button {
        MouseButton::Left => (
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGMouseButton::Left,
        ),
        MouseButton::Right => (
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGMouseButton::Right,
        ),
        MouseButton::Middle => (
            CGEventType::OtherMouseDown,
            CGEventType::OtherMouseUp,
            CGMouseButton::Center,
        ),
    };
    let source = source()?;
    let flags = held(mods);
    move_to(&source, (x, y), flags)?;
    // The second click of a double click says that it is the second.
    for count in 1..=if double { 2 } else { 1 } {
        // Both are made first, so a button that went down always comes up.
        let pair = [
            mouse(&source, down, (x, y), button, flags)?,
            mouse(&source, up, (x, y), button, flags)?,
        ];
        for event in &pair {
            CGEvent::set_integer_value_field(
                Some(event),
                CGEventField::MouseEventClickState,
                count,
            );
            send(event);
        }
    }
    Ok(())
}

/// Holds the left button from one point to another.
pub(super) fn drag(from: (i32, i32), to: (i32, i32), mods: Mods) -> Result<(), Error> {
    let source = source()?;
    let flags = held(mods);
    let left = CGMouseButton::Left;
    move_to(&source, from, flags)?;
    let down = mouse(&source, CGEventType::LeftMouseDown, from, left, flags)?;
    // Made before the press, so a button that went down always comes up.
    let up = mouse(&source, CGEventType::LeftMouseUp, to, left, flags)?;
    send(&down);
    let moved = drag_path(from, to).try_for_each(|at| -> Result<(), Error> {
        let dragged = mouse(&source, CGEventType::LeftMouseDragged, at, left, flags)?;
        send(&dragged);
        Ok(())
    });
    send(&up);
    moved
}

/// Turns the wheel three lines with the pointer at a point.
pub(super) fn scroll_at(x: i32, y: i32, dir: ScrollDir) -> Result<(), Error> {
    const LINES: i32 = 3;
    // Up and left count as positive.
    let (down, across) = match dir {
        ScrollDir::Up => (LINES, 0),
        ScrollDir::Down => (-LINES, 0),
        ScrollDir::Left => (0, LINES),
        ScrollDir::Right => (0, -LINES),
    };
    let source = source()?;
    move_to(&source, (x, y), CGEventFlags::empty())?;
    let wheel = CGEvent::new_scroll_wheel_event2(
        Some(&source),
        CGScrollEventUnit::Line,
        2,
        down,
        across,
        0,
    )
    .ok_or(failed("CGEventCreateScrollWheelEvent2"))?;
    CGEvent::set_location(
        Some(&wheel),
        CGPoint {
            x: f64::from(x),
            y: f64::from(y),
        },
    );
    send(&wheel);
    Ok(())
}

/// Asks the window to close by pressing its close button. The app may still ask about unsaved
/// work.
pub(super) fn close_window(window: &ax::El) -> Result<(), Error> {
    let button = ax::element(window, "AXCloseButton")?;
    ax::perform(&button, "AXPress")
}
