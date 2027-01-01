//! Acting on a control: its own UI Automation pattern first, so the cursor does not move and
//! the window need not be in front; the real mouse and keyboard only as a fallback.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use noyce_core::desktop::{Action, KeyChord, ScrollDir};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_RESTORE,
    SetForegroundWindow, ShowWindow,
};
use windows::core::{BSTR, Interface};

use super::list::minimized;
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
            Action::TypeText(_) | Action::Key(_) | Action::ClickAt { .. } => {
                Err(Error::DesktopNoPattern)
            }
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

/// Whether the keyboard focus is in a secure field. Unknown reads as yes.
pub(super) fn focus_is_password(auto: &IUIAutomation) -> bool {
    // SAFETY: COM calls on this thread's automation object; failures read as "yes".
    unsafe {
        auto.GetFocusedElement()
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
        if GetForegroundWindow() == hwnd {
            return Ok(());
        }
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

/// The keys for one character, and whether it has a key of its own on the current keyboard
/// layout (with Shift when it needs it). One that has none is sent as a packet.
fn char_keys(c: char) -> (Vec<INPUT>, bool) {
    let mut units = [0u16; 2];
    let units = c.encode_utf16(&mut units);
    if let [unit] = *units {
        // SAFETY: plain call.
        let scan = unsafe { VkKeyScanW(unit) };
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
pub(super) fn type_text(text: &str) -> Result<(), Error> {
    let keys: Vec<(Vec<INPUT>, Duration)> = text
        .chars()
        .filter(|c| *c != '\r')
        .map(|c| match c {
            '\n' => (press(VK_RETURN).to_vec(), KEY_GAP),
            '\t' => (press(VK_TAB).to_vec(), KEY_GAP),
            c => {
                let (keys, own) = char_keys(c);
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
    let mut after_packet = false;
    for (keys, gap) in keys {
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
        None => {
            let c = chord.key.chars().next().unwrap_or(' ');
            let mut units = [0u16; 2];
            let unit = c.encode_utf16(&mut units)[0];
            // SAFETY: plain call.
            let scan = unsafe { VkKeyScanW(unit) };
            if scan == -1 {
                // Not on this keyboard layout: only a bare character can be typed.
                return if mods.is_empty() {
                    type_text(&chord.key)
                } else {
                    Err(Error::DesktopNoPattern)
                };
            }
            if (scan >> 8) & 1 == 1 && !mods.contains(&VK_SHIFT) {
                mods.push(VK_SHIFT);
            }
            VIRTUAL_KEY((scan & 0xff) as u16)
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

/// Clicks the left button at a point given in screen pixels.
pub(super) fn click_at(x: i32, y: i32) -> Result<(), Error> {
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
    let mouse = |flags: MOUSE_EVENT_FLAGS| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: scale(x, left, width),
                dy: scale(y, top, height),
                mouseData: 0,
                dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                time: 0,
                dwExtraInfo: NOYCE_INPUT_MARK,
            },
        },
    };
    send(&[mouse(MOUSEEVENTF_MOVE)])?;
    std::thread::sleep(Duration::from_millis(20));
    send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)])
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
