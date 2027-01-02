//! The person's own mouse and keyboard while an agent has the screen: noticed, or held back.
//! The hooks exist only while this is on. They look at "was it the person", "was it Esc" and
//! "where was the click"; no other key is looked at or recorded.

use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use noyce_core::desktop::Rect;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED,
    MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL,
    WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_XBUTTONDOWN,
};

use crate::Error;
use crate::desktop::held::{self, Effect, Event};
use crate::desktop::{INPUT_LOCK_SECS, InputSeq, InputWatch, NOYCE_INPUT_MARK};

const WATCH: u8 = 1;
const LOCK: u8 = 2;

static MODE: AtomicU8 = AtomicU8::new(0);
/// When the lock ends by itself, in milliseconds since `START`.
static LOCK_UNTIL: AtomicU64 = AtomicU64::new(0);
/// The stop area: x, y, width, height. Width 0 is "none".
static STOP_AREA: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
static USER: AtomicU64 = AtomicU64::new(0);
static STOP: AtomicU64 = AtomicU64::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static WATCHER: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

/// Sorts an event by the rule of every system (`held::classify`). Noyce's own input is the
/// injected input that carries its mark.
fn classify(
    locked: bool,
    stop_area: Option<Rect>,
    injected: bool,
    extra: usize,
    event: Event,
) -> (Effect, bool) {
    let own = injected && extra == NOYCE_INPUT_MARK;
    held::classify(locked, stop_area, own, event)
}

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn locked() -> bool {
    MODE.load(Ordering::Relaxed) == LOCK && now_ms() < LOCK_UNTIL.load(Ordering::Relaxed)
}

fn stop_area() -> Option<Rect> {
    let [x, y, w, h] = [0, 1, 2, 3].map(|i| STOP_AREA[i].load(Ordering::Relaxed));
    (w > 0).then_some(Rect { x, y, w, h })
}

/// Counts the event and says whether to hold it back.
fn record(injected: bool, extra: usize, event: Event) -> bool {
    let (effect, hold) = classify(locked(), stop_area(), injected, extra, event);
    match effect {
        Effect::None => {}
        Effect::User => {
            USER.fetch_add(1, Ordering::Relaxed);
        }
        Effect::Stop => {
            // The person has the keyboard and mouse back before anything else hears of it.
            let _ = MODE.compare_exchange(LOCK, WATCH, Ordering::Relaxed, Ordering::Relaxed);
            USER.fetch_add(1, Ordering::Relaxed);
            STOP.fetch_add(1, Ordering::Relaxed);
        }
    }
    hold
}

extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for a low-level keyboard hook with `code >= 0`, `lparam` points to a
        // KBDLLHOOKSTRUCT that lives for this call.
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let kind = if matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
            Event::KeyDown {
                esc: event.vkCode == u32::from(VK_ESCAPE.0),
            }
        } else {
            Event::Other
        };
        let injected = event.flags.0 & LLKHF_INJECTED.0 != 0;
        if record(injected, event.dwExtraInfo, kind) {
            return LRESULT(1);
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

extern "system" fn mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for a low-level mouse hook with `code >= 0`, `lparam` points to an
        // MSLLHOOKSTRUCT that lives for this call.
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let kind = match wparam.0 as u32 {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL => Event::Press {
                x: event.pt.x,
                y: event.pt.y,
            },
            _ => Event::Other,
        };
        if record(event.flags & LLMHF_INJECTED != 0, event.dwExtraInfo, kind) {
            return LRESULT(1);
        }
    }
    // SAFETY: passes the event on unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn run(ready: std::sync::mpsc::Sender<Option<u32>>) {
    // SAFETY: installs two hooks owned by this thread and removed before it ends; the
    // callbacks are `extern "system"` functions that live for the whole program.
    unsafe {
        // Click positions in real screen pixels, as the stop area is.
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard), None, 0);
        let pointer = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse), None, 0);
        let (keys, pointer) = match (keys, pointer) {
            (Ok(keys), Ok(pointer)) => (keys, pointer),
            (keys, pointer) => {
                for hook in [keys, pointer].into_iter().flatten() {
                    let _ = UnhookWindowsHookEx(hook);
                }
                let _ = ready.send(None);
                return;
            }
        };
        let _ = ready.send(Some(GetCurrentThreadId()));
        // Low-level hooks are called through this thread's message loop.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
        let _ = UnhookWindowsHookEx(keys);
        let _ = UnhookWindowsHookEx(pointer);
    }
}

/// Starts, changes or stops the watch. Asking for the same thing again is fine, and asking
/// for the lock again keeps it for another [`INPUT_LOCK_SECS`].
pub(super) fn watch(mode: InputWatch) -> Result<(), Error> {
    let mut watcher = WATCHER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if mode == InputWatch::Off {
        MODE.store(0, Ordering::Relaxed);
        if let Some((thread_id, handle)) = watcher.take() {
            // SAFETY: posts a quit message to the watcher thread's queue; the id is the one
            // it reported, and the thread is joined right after.
            let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
            let _ = handle.join();
        }
        return Ok(());
    }
    if watcher.is_none() {
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("noyce-desktop-input".into())
            .spawn(move || run(tx))
            .map_err(Error::Io)?;
        match rx.recv() {
            Ok(Some(thread_id)) => *watcher = Some((thread_id, handle)),
            _ => {
                let _ = handle.join();
                return Err(Error::DesktopOs {
                    call: "SetWindowsHookEx",
                    code: 0,
                });
            }
        }
    }
    match mode {
        InputWatch::Lock { stop_area } => {
            let area = stop_area.unwrap_or(Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            });
            for (slot, value) in STOP_AREA.iter().zip([area.x, area.y, area.w, area.h]) {
                slot.store(value, Ordering::Relaxed);
            }
            LOCK_UNTIL.store(now_ms() + INPUT_LOCK_SECS * 1_000, Ordering::Relaxed);
            MODE.store(LOCK, Ordering::Relaxed);
        }
        _ => MODE.store(WATCH, Ordering::Relaxed),
    }
    Ok(())
}

pub(super) fn seq() -> InputSeq {
    InputSeq {
        user: USER.load(Ordering::Relaxed),
        stop: STOP.load(Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Event = Event::KeyDown { esc: false };
    const ESC: Event = Event::KeyDown { esc: true };
    const CLICK: Event = Event::Press { x: 50, y: 50 };
    const AREA: Option<Rect> = Some(Rect {
        x: 40,
        y: 40,
        w: 20,
        h: 20,
    });

    #[test]
    fn own_input_is_never_the_persons_and_never_held() {
        for locked in [false, true] {
            for event in [KEY, ESC, CLICK, Event::Other] {
                assert_eq!(
                    classify(locked, AREA, true, NOYCE_INPUT_MARK, event),
                    (Effect::None, false)
                );
            }
        }
        // Another program's injected input counts as the person's, and the mark alone proves
        // nothing: only injected events carry Noyce's.
        assert_eq!(classify(true, None, true, 0, KEY), (Effect::User, true));
        assert_eq!(
            classify(true, None, false, NOYCE_INPUT_MARK, KEY),
            (Effect::User, true)
        );
    }
}
