//! Acting on a control: through its own accessibility action first, so the pointer does not
//! move and the window need not be in front; the real mouse and keyboard only as a fallback.

use std::time::{Duration, Instant};

use noyce_core::desktop::{Action, KeyChord, ScrollDir};
use objc2_application_services::AXUIElement;
use objc2_core_foundation::{CFNumber, CFRetained, CFString, CGPoint};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventType, CGMouseButton,
};

use super::super::macos_rules::{named_key, press_action, scroll_action, scrolled};
use super::ax::{self, MESSAGE_SECS};
use crate::Error;
use crate::desktop::NOYCE_INPUT_MARK;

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
        Action::Focus | Action::TypeText(_) | Action::Key(_) | Action::ClickAt { .. } => {
            Err(Error::DesktopNoPattern)
        }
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

/// The key that gives this character on the current keyboard layout, and whether with Shift.
/// None when it cannot be told. Not guessed from a US keyboard: on a French one, the key of
/// Command+A is the one of Command+Q.
fn key_for(source: &CGEventSource, c: char) -> Option<(u16, bool)> {
    let mut wanted = [0u16; 2];
    let wanted = &*c.encode_utf16(&mut wanted);
    for shift in [false, true] {
        for code in 0..=50u16 {
            let event = CGEvent::new_keyboard_event(Some(source), code, true)?;
            if shift {
                CGEvent::set_flags(Some(&event), CGEventFlags::MaskShift);
            }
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
            if text.get(..len as usize) == Some(wanted) {
                return Some((code, shift));
            }
        }
    }
    None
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
    let (code, shift) = key_for(&source, c).ok_or(Error::DesktopNoPattern)?;
    if shift {
        flags |= CGEventFlags::MaskShift;
    }
    key(&source, code, flags, &[])
}

/// Clicks the left button at a point of the screen.
pub(super) fn click_at(x: i32, y: i32) -> Result<(), Error> {
    let source = source()?;
    let at = CGPoint {
        x: f64::from(x),
        y: f64::from(y),
    };
    for kind in [
        CGEventType::MouseMoved,
        CGEventType::LeftMouseDown,
        CGEventType::LeftMouseUp,
    ] {
        let event = CGEvent::new_mouse_event(Some(&source), kind, at, CGMouseButton::Left)
            .ok_or(failed("CGEventCreateMouseEvent"))?;
        if kind != CGEventType::MouseMoved {
            CGEvent::set_integer_value_field(Some(&event), CGEventField::MouseEventClickState, 1);
        }
        post(&event);
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
