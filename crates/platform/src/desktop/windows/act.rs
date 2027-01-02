//! Acting on a control: its own UI Automation pattern first, so the cursor does not move and
//! the window need not be in front; the real mouse and keyboard only as a fallback.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use noyce_core::desktop::{Action, KeyChord, Mods, MouseButton, ScrollDir};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetSystemMetrics,
    GetWindowThreadProcessId, PostMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE, SetForegroundWindow, ShowWindow, WM_CLOSE,
};
use windows::core::{BSTR, Interface};

use super::list::{minimized, on_top_of};
use super::uia::os;
use crate::Error;
use crate::desktop::NOYCE_INPUT_MARK;

/// How long a pattern call may take before Noyce stops waiting for it. A button that opens a
/// dialog can hold its caller until the dialog closes; the press has happened by then.
const PATTERN_WAIT: Duration = Duration::from_millis(1_500);

/// A UI Automation element handed to another thread.
struct Agile(IUIAutomationElement);
// SAFETY: every thread that touches the element is in the process's multithreaded apartment,
// where UI Automation's client objects may be used from any thread.
unsafe impl Send for Agile {}

fn pattern<T: Interface>(el: &IUIAutomationElement, id: UIA_PATTERN_ID) -> Result<T, Error> {
    // SAFETY: COM call on a live element; a missing pattern gives an error or a null pointer,
    // both turned into `DesktopNoPattern`.
    unsafe { el.GetCurrentPattern(id) }
        .ok()
        .and_then(|p| p.cast().ok())
        .ok_or(Error::DesktopNoPattern)
}

fn run_pattern(el: &IUIAutomationElement, action: &Action) -> Result<(), Error> {
    // SAFETY: COM calls on patterns just fetched from a live element; results are checked.
    unsafe {
        match action {
            Action::Invoke => pattern::<IUIAutomationInvokePattern>(el, UIA_InvokePatternId)?
                .Invoke()
                .map_err(|e| os("Invoke", &e)),
            Action::SetValue(text) => {
                if el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(true) {
                    return Err(Error::DesktopNoPattern);
                }
                pattern::<IUIAutomationValuePattern>(el, UIA_ValuePatternId)?
                    .SetValue(&BSTR::from(text.as_str()))
                    .map_err(|e| os("SetValue", &e))
            }
            Action::Toggle => pattern::<IUIAutomationTogglePattern>(el, UIA_TogglePatternId)?
                .Toggle()
                .map_err(|e| os("Toggle", &e)),
            Action::Select => {
                pattern::<IUIAutomationSelectionItemPattern>(el, UIA_SelectionItemPatternId)?
                    .Select()
                    .map_err(|e| os("Select", &e))
            }
            Action::Expand(open) => {
                let p =
                    pattern::<IUIAutomationExpandCollapsePattern>(el, UIA_ExpandCollapsePatternId)?;
                if *open { p.Expand() } else { p.Collapse() }.map_err(|e| os("Expand", &e))
            }
            Action::Scroll(dir) => {
                let (h, v) = match dir {
                    ScrollDir::Up => (ScrollAmount_NoAmount, ScrollAmount_LargeDecrement),
                    ScrollDir::Down => (ScrollAmount_NoAmount, ScrollAmount_LargeIncrement),
                    ScrollDir::Left => (ScrollAmount_LargeDecrement, ScrollAmount_NoAmount),
                    ScrollDir::Right => (ScrollAmount_LargeIncrement, ScrollAmount_NoAmount),
                };
                pattern::<IUIAutomationScrollPattern>(el, UIA_ScrollPatternId)?
                    .Scroll(h, v)
                    .map_err(|e| os("Scroll", &e))
            }
            Action::Focus => el.SetFocus().map_err(|e| os("SetFocus", &e)),
            Action::TypeText(_)
            | Action::Key(_)
            | Action::ClickAt { .. }
            | Action::Click { .. }
            | Action::Hover { .. }
            | Action::Drag { .. }
            | Action::ScrollAt { .. }
            | Action::CloseWindow => Err(Error::DesktopNoPattern),
        }
    }
}

/// Uses the control's own pattern, on a helper thread so a call that the app holds open
/// cannot hold Noyce.
pub(super) fn act_pattern(el: &IUIAutomationElement, action: &Action) -> Result<(), Error> {
    let (tx, rx) = mpsc::channel();
    let el = Agile(el.clone());
    let action = action.clone();
    let spawned = std::thread::Builder::new()
        .name("noyce-desktop-act".into())
        .spawn(move || {
            let el = el;
            // SAFETY: joins the multithreaded apartment for the length of this thread; paired
            // with CoUninitialize below when it succeeded.
            let joined = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let _ = tx.send(run_pattern(&el.0, &action));
            drop(el);
            if joined {
                // SAFETY: pairs with the successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
        });
    if spawned.is_err() {
        return Err(Error::DesktopOs {
            call: "spawn",
            code: 0,
        });
    }
    match rx.recv_timeout(PATTERN_WAIT) {
        Ok(result) => result,
        // Still inside the app: a dialog opened. The press itself went through.
        Err(_) => Ok(()),
    }
}

/// The text field of an editable combo box, when `el` is that field or the combo box itself.
/// Such a box keeps what was typed into it (the file name in a Save window) and does not notice
/// a value written from outside, so its text has to be typed.
pub(super) fn combo_edit(
    auto: &IUIAutomation,
    el: &IUIAutomationElement,
) -> Option<IUIAutomationElement> {
    // SAFETY: COM calls on this thread's automation object and live elements; every failure
    // reads as "not such a field".
    unsafe {
        let walker = auto.ControlViewWalker().ok()?;
        let kind = |e: &IUIAutomationElement| e.CurrentControlType().ok();
        if kind(el) == Some(UIA_EditControlTypeId) {
            let parent = walker.GetParentElement(el).ok()?;
            return (kind(&parent) == Some(UIA_ComboBoxControlTypeId)).then(|| el.clone());
        }
        if kind(el) != Some(UIA_ComboBoxControlTypeId) {
            return None;
        }
        let mut child = walker.GetFirstChildElement(el).ok();
        for _ in 0..COMBO_PARTS {
            let part = child?;
            if kind(&part) == Some(UIA_EditControlTypeId) {
                return Some(part);
            }
            child = walker.GetNextSiblingElement(&part).ok();
        }
        None
    }
}

/// Whether the keyboard focus is in a secure field. Unknown reads as yes.
pub(super) fn focus_is_password(auto: &IUIAutomation) -> bool {
    // Right after the focused thing went away (a deleted file, a closed menu) there is no
    // focused element for a moment.
    for _ in 0..FOCUS_TRIES {
        // SAFETY: COM calls on this thread's automation object.
        let known = unsafe {
            auto.GetFocusedElement()
                .and_then(|el| el.CurrentIsPassword())
        };
        if let Ok(secure) = known {
            return secure.as_bool();
        }
        std::thread::sleep(KEY_GAP * 5);
    }
    // No element has the focus: ask the window that has the keyboard instead.
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..GUITHREADINFO::default()
    };
    // SAFETY: `info` is a writable local of the size it states; the COM call is on this
    // thread's automation object. Every failure reads as "yes".
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        if GetGUIThreadInfo(thread, &mut info).is_err() {
            return true;
        }
        let holder = if info.hwndFocus.is_invalid() {
            info.hwndActive
        } else {
            info.hwndFocus
        };
        auto.ElementFromHandle(holder)
            .and_then(|el| el.CurrentIsPassword())
            .map(|b| b.as_bool())
            .unwrap_or(true)
    }
}

/// Puts the window in front and waits until it is.
pub(super) fn bring_to_front(hwnd: HWND) -> Result<(), Error> {
    // SAFETY: plain window calls; a window that is gone makes them fail, which is reported.
    unsafe {
        if minimized(hwnd) {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // The app's own dialog, menu or panel over this window has the keyboard already, and
        // must keep it: the keys are meant for it.
        let over = on_top_of(hwnd);
        let now = GetForegroundWindow();
        if now == hwnd || over.contains(&now) {
            return Ok(());
        }
        // A window that waits behind a dialog of its own cannot take the keyboard; the dialog
        // in front can.
        let hwnd = match over.last() {
            Some(dialog) if !IsWindowEnabled(hwnd).as_bool() => *dialog,
            _ => hwnd,
        };
        // Windows lets a process take the foreground only while it shares input with the
        // thread that has it.
        let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let me = GetCurrentThreadId();
        let attached = front != 0 && front != me && AttachThreadInput(me, front, true).as_bool();
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(me, front, false);
        }
        let until = Instant::now() + Duration::from_millis(500);
        while GetForegroundWindow() != hwnd {
            if Instant::now() > until {
                return Err(Error::DesktopOs {
                    call: "SetForegroundWindow",
                    code: 0,
                });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}

fn key_input(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    // The arrows and the keys above them exist twice; without this mark Windows takes the ones
    // on the number pad, and with Num Lock on lets go of Shift before them.
    let extended = [
        VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_INSERT, VK_DELETE,
    ]
    .contains(&vk);
    let flags = if extended {
        flags | KEYEVENTF_EXTENDEDKEY
    } else {
        flags
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: NOYCE_INPUT_MARK,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> Result<(), Error> {
    if inputs.is_empty() {
        return Ok(());
    }
    // SAFETY: `inputs` is a valid slice of INPUT and the size is that of INPUT.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        // Input is dropped when the window in front runs elevated, or on the secure desktop.
        Err(Error::DesktopOs {
            call: "SendInput",
            code: 0,
        })
    }
}

fn press(vk: VIRTUAL_KEY) -> [INPUT; 2] {
    [
        key_input(vk, 0, KEYBD_EVENT_FLAGS(0)),
        key_input(vk, 0, KEYEVENTF_KEYUP),
    ]
}

/// The keyboard as the app in front has it: its layout, and whether Caps Lock is on.
fn keyboard() -> (HKL, bool) {
    // SAFETY: plain calls; a window that is gone gives thread 0, which means this thread.
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        (
            GetKeyboardLayout(thread),
            GetKeyState(i32::from(VK_CAPITAL.0)) & 1 == 1,
        )
    }
}

/// The keys for one character, and whether it has a key of its own on the keyboard layout of
/// the app that gets it (with Shift when it needs it). One that has none is sent as a packet,
/// and so is a letter while Caps Lock is on, which would turn its case around.
fn char_keys(c: char, (layout, caps): (HKL, bool)) -> (Vec<INPUT>, bool) {
    let mut units = [0u16; 2];
    let units = c.encode_utf16(&mut units);
    if let [unit] = *units
        && !(caps && c.is_alphabetic())
    {
        // SAFETY: plain call.
        let scan = unsafe { VkKeyScanExW(unit, layout) };
        // Bit 0 of the high byte is Shift; Ctrl or Alt there would be a shortcut, not a letter.
        if scan != -1 && (scan >> 8) & !1 == 0 {
            let key = press(VIRTUAL_KEY((scan & 0xff) as u16));
            let keys = if (scan >> 8) & 1 == 1 {
                let mut keys = vec![key_input(VK_SHIFT, 0, KEYBD_EVENT_FLAGS(0))];
                keys.extend(key);
                keys.push(key_input(VK_SHIFT, 0, KEYEVENTF_KEYUP));
                keys
            } else {
                key.to_vec()
            };
            return (keys, true);
        }
    }
    let packets = units
        .iter()
        .flat_map(|unit| {
            [
                key_input(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE),
                key_input(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
            ]
        })
        .collect();
    (packets, false)
}

/// How many parts of a combo box are looked at for its text field.
const COMBO_PARTS: usize = 8;

/// How often the focused element is asked for before the window with the keyboard is asked.
const FOCUS_TRIES: u32 = 4;

/// How long an app gets to take one key before the next. Windows 11 Notepad drops keys that
/// arrive faster, and takes a shortcut sent right after them for a letter.
const KEY_GAP: Duration = Duration::from_millis(10);
/// The same around a character sent as a packet, which that app mixes up with its neighbours
/// for longer.
const PACKET_GAP: Duration = Duration::from_millis(40);
/// Between Shift and the key it is held for.
const SHIFT_GAP: Duration = Duration::from_millis(5);
/// The longest typing may take: well inside the time one action has, and inside the time the
/// person's input is held back for.
const TYPING_MAX: Duration = Duration::from_secs(6);

/// Types text as the keyboard would, any script.
/// The keys for a text and the wait after each, or an error when typing it would take longer
/// than an action has.
fn typing_plan(text: &str) -> Result<Vec<(Vec<INPUT>, Duration)>, Error> {
    let keyboard = keyboard();
    let keys: Vec<(Vec<INPUT>, Duration)> = text
        .chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' => (press(VK_RETURN).to_vec(), KEY_GAP),
            '\t' => (press(VK_TAB).to_vec(), KEY_GAP),
            c => {
                let (keys, own) = char_keys(c, keyboard);
                (keys, if own { KEY_GAP } else { PACKET_GAP })
            }
        })
        .collect();
    // Past the time an action has, the typing would go on after the caller gave up.
    let switches = keys
        .windows(2)
        .filter(|pair| pair[0].1 != pair[1].1)
        .count() as u32;
    let shifted = keys.iter().filter(|(keys, _)| keys.len() == 4).count() as u32;
    let needed = keys.iter().map(|(_, gap)| *gap).sum::<Duration>()
        + PACKET_GAP * 4 * switches
        + SHIFT_GAP * 2 * shifted;
    if needed > TYPING_MAX {
        return Err(Error::DesktopTooMuchToType);
    }
    Ok(keys)
}

/// Whether the text can be typed in one go: asked before a field is emptied for it.
pub(super) fn can_type(text: &str) -> Result<(), Error> {
    typing_plan(text).map(drop)
}

pub(super) fn type_text(text: &str) -> Result<(), Error> {
    let mut after_packet = false;
    for (keys, gap) in typing_plan(text)? {
        // Going from keys to packets and back, the app needs longer still: it loses the Shift
        // of a key that comes soon after a packet.
        if (gap == PACKET_GAP) != after_packet {
            std::thread::sleep(PACKET_GAP * 4);
        }
        // Shift gets a moment of its own on each side: sent in one go with its key, the app now
        // and then takes the key without it.
        if let [shift, key @ .., unshift] = keys.as_slice()
            && key.len() == 2
            && gap == KEY_GAP
        {
            send(std::slice::from_ref(shift))?;
            std::thread::sleep(SHIFT_GAP);
            send(key)?;
            std::thread::sleep(SHIFT_GAP);
            send(std::slice::from_ref(unshift))?;
        } else {
            send(&keys)?;
        }
        std::thread::sleep(gap);
        after_packet = gap == PACKET_GAP;
    }
    // The app is still taking the last keys.
    std::thread::sleep(PACKET_GAP);
    Ok(())
}

fn named_key(name: &str) -> Option<VIRTUAL_KEY> {
    Some(match name {
        "enter" => VK_RETURN,
        "tab" => VK_TAB,
        "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" => VK_DELETE,
        "insert" => VK_INSERT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" => VK_PRIOR,
        "pagedown" => VK_NEXT,
        f if f.starts_with('f') => {
            let n: u16 = f[1..].parse().ok().filter(|n| (1..=12).contains(n))?;
            VIRTUAL_KEY(VK_F1.0 + n - 1)
        }
        _ => return None,
    })
}

/// Presses a key or a chord.
pub(super) fn press_key(chord: &KeyChord) -> Result<(), Error> {
    let mut mods = Vec::new();
    let mut add = |on: bool, vk: VIRTUAL_KEY| {
        if on {
            mods.push(vk);
        }
    };
    add(chord.ctrl, VK_CONTROL);
    add(chord.alt, VK_MENU);
    add(chord.shift, VK_SHIFT);
    add(chord.meta, VK_LWIN);
    let key = match named_key(&chord.key) {
        Some(vk) => vk,
        // One character alone is typed, whatever keys the layout needs for it (AltGr too).
        None if mods.is_empty() => return type_text(&chord.key),
        None => {
            let c = chord.key.chars().next().unwrap_or(' ');
            if c.is_ascii_alphanumeric() {
                // A shortcut goes by the key, not by what the layout prints on it: Ctrl+S is
                // the S key on a Russian keyboard too.
                VIRTUAL_KEY(c.to_ascii_uppercase() as u16)
            } else {
                let mut units = [0u16; 2];
                let unit = c.encode_utf16(&mut units)[0];
                // SAFETY: plain call.
                let scan = unsafe { VkKeyScanExW(unit, keyboard().0) };
                // Not on the layout of the app in front, or only with AltGr, which is Ctrl+Alt
                // and would change the shortcut.
                if scan == -1 || (scan >> 8) & 0b110 != 0 {
                    return Err(Error::DesktopNoPattern);
                }
                if (scan >> 8) & 1 == 1 && !mods.contains(&VK_SHIFT) {
                    mods.push(VK_SHIFT);
                }
                VIRTUAL_KEY((scan & 0xff) as u16)
            }
        }
    };
    let mut inputs: Vec<INPUT> = mods
        .iter()
        .map(|m| key_input(*m, 0, KEYBD_EVENT_FLAGS(0)))
        .collect();
    inputs.extend(press(key));
    inputs.extend(mods.iter().rev().map(|m| key_input(*m, 0, KEYEVENTF_KEYUP)));
    send(&inputs)
}

/// One mouse event at a point given in screen pixels; `data` is the wheel's turn.
fn mouse_at(x: i32, y: i32, flags: MOUSE_EVENT_FLAGS, data: i32) -> Result<INPUT, Error> {
    // SAFETY: plain calls.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    if width <= 1 || height <= 1 {
        return Err(Error::DesktopOs {
            call: "GetSystemMetrics",
            code: 0,
        });
    }
    let scale = |v: i32, origin: i32, size: i32| {
        ((i64::from(v - origin) * 65_535) / i64::from(size - 1)).clamp(0, 65_535) as i32
    };
    Ok(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: scale(x, left, width),
                dy: scale(y, top, height),
                mouseData: data as u32,
                dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                time: 0,
                dwExtraInfo: NOYCE_INPUT_MARK,
            },
        },
    })
}

/// How long the app gets between two mouse events to take the first.
const MOUSE_GAP: Duration = Duration::from_millis(20);

/// Runs `work` with these keys held, and lets them go whatever it answers.
fn holding(mods: Mods, work: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
    let keys: Vec<VIRTUAL_KEY> = [
        (mods.ctrl, VK_CONTROL),
        (mods.alt, VK_MENU),
        (mods.shift, VK_SHIFT),
        (mods.meta, VK_LWIN),
    ]
    .into_iter()
    .filter_map(|(on, key)| on.then_some(key))
    .collect();
    let down: Vec<INPUT> = keys
        .iter()
        .map(|key| key_input(*key, 0, KEYBD_EVENT_FLAGS(0)))
        .collect();
    let up: Vec<INPUT> = keys
        .iter()
        .rev()
        .map(|key| key_input(*key, 0, KEYEVENTF_KEYUP))
        .collect();
    send(&down)?;
    if !down.is_empty() {
        std::thread::sleep(MOUSE_GAP);
    }
    let done = work();
    // A key left down would change everything the person does next.
    let released = send(&up);
    done.and(released)
}

/// Moves the pointer to a point given in screen pixels.
pub(super) fn hover(x: i32, y: i32) -> Result<(), Error> {
    send(&[mouse_at(x, y, MOUSEEVENTF_MOVE, 0)?])?;
    std::thread::sleep(MOUSE_GAP);
    Ok(())
}

/// Clicks the left button at a point given in screen pixels.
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
    let (down, up) = match button {
        MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    hover(x, y)?;
    holding(mods, || {
        let pair = [mouse_at(x, y, down, 0)?, mouse_at(x, y, up, 0)?];
        send(&pair)?;
        if double {
            // Well inside the time the system counts two clicks as one double click.
            std::thread::sleep(MOUSE_GAP * 3);
            send(&pair)?;
        }
        Ok(())
    })
}

/// Holds the left button from one point to another, moving as a hand would: an app that
/// draws or drags needs the way between, not a jump.
pub(super) fn drag(x: i32, y: i32, to_x: i32, to_y: i32, mods: Mods) -> Result<(), Error> {
    const MOVES: i32 = 16;
    hover(x, y)?;
    holding(mods, || {
        send(&[mouse_at(x, y, MOUSEEVENTF_LEFTDOWN, 0)?])?;
        let moved = (1..=MOVES).try_for_each(|step| {
            std::thread::sleep(MOUSE_GAP);
            let at = |from: i32, to: i32| from + (to - from) * step / MOVES;
            send(&[mouse_at(at(x, to_x), at(y, to_y), MOUSEEVENTF_MOVE, 0)?])
        });
        std::thread::sleep(MOUSE_GAP * 2);
        // The button comes up even when a move failed.
        let released = send(&[mouse_at(to_x, to_y, MOUSEEVENTF_LEFTUP, 0)?]);
        moved.and(released)
    })
}

/// Turns the wheel three notches with the pointer at a point.
pub(super) fn scroll_at(x: i32, y: i32, dir: ScrollDir) -> Result<(), Error> {
    const NOTCHES: i32 = 3 * 120;
    let (flags, turn) = match dir {
        ScrollDir::Up => (MOUSEEVENTF_WHEEL, NOTCHES),
        ScrollDir::Down => (MOUSEEVENTF_WHEEL, -NOTCHES),
        ScrollDir::Left => (MOUSEEVENTF_HWHEEL, -NOTCHES),
        ScrollDir::Right => (MOUSEEVENTF_HWHEEL, NOTCHES),
    };
    hover(x, y)?;
    send(&[mouse_at(x, y, flags, turn)?])
}

/// Asks the window to close, as its close button would. The app may still ask about unsaved
/// work.
pub(super) fn close_window(hwnd: HWND) -> Result<(), Error> {
    // SAFETY: a message to any handle value; a stale one is refused by the system.
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .map_err(|e| os("PostMessageW", &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_keys() {
        assert_eq!(named_key("enter"), Some(VK_RETURN));
        assert_eq!(named_key("f1"), Some(VK_F1));
        assert_eq!(named_key("f12"), Some(VK_F12));
        assert_eq!(named_key("f13"), None);
        assert_eq!(named_key("a"), None);
    }
}
