//! The person's own mouse and keyboard while an agent has the screen: noticed, or held back.
//! The event tap exists only while this is on. It looks at "was it the person", "was it Esc"
//! and "where was the click"; no other key is looked at or recorded.
//!
//! One tap serves both modes, as the hooks do on Windows: while only watching, every event is
//! passed on as it came. That needs the Accessibility permission, which computer use needs
//! anyway, and not Input Monitoring as well.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::Instant;

use noyce_core::desktop::Rect;
use objc2_core_foundation::{CFMachPort, CFRetained, CFRunLoop, kCFRunLoopDefaultMode};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
};

use super::super::macos_rules::{self as rules, ACCESSIBILITY};
use crate::Error;
use crate::desktop::held::{Effect, Event, classify};
use crate::desktop::{INPUT_LOCK_SECS, InputSeq, InputWatch, NOYCE_INPUT_MARK};

const WATCH: u8 = 1;
const LOCK: u8 = 2;
/// How often the watcher checks that the system did not switch its tap off.
const CHECK_SECS: f64 = 1.0;

static MODE: AtomicU8 = AtomicU8::new(0);
/// When the lock ends by itself, in milliseconds since `START`.
static LOCK_UNTIL: AtomicU64 = AtomicU64::new(0);
/// The stop area: x, y, width, height. Width 0 is "none".
static STOP_AREA: [AtomicI32; 4] = [const { AtomicI32::new(0) }; 4];
static USER: AtomicU64 = AtomicU64::new(0);
static STOP: AtomicU64 = AtomicU64::new(0);
static START: OnceLock<Instant> = OnceLock::new();
/// The tap, for its own callback. Set and cleared by the watcher thread, which also runs the
/// callback.
static TAP: AtomicPtr<CFMachPort> = AtomicPtr::new(std::ptr::null_mut());
/// Whether the tap gets events. Off when the permission was taken away meanwhile.
static WORKS: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
static WATCHER: Mutex<Option<(Loop, JoinHandle<()>)>> = Mutex::new(None);

// `CarbonEventsCore.h` of HIToolbox, which no binding in use here has.
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// Whether an app has secure keyboard entry on: a password field has the keyboard, or
/// Terminal's option is set. Key presses then reach no tap.
fn secure_entry() -> bool {
    // SAFETY: takes nothing and only reads a setting of the login session.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

/// Ends a hold that cannot be kept any more, so that nothing is held when it was last said
/// that it is: with secure keyboard entry on, the mouse would be held while the keys, Esc
/// among them, go by unseen. Whoever asks for the hold again is told.
fn let_go() {
    let holds = rules::lock_holds(WORKS.load(Ordering::Relaxed), secure_entry());
    if !holds {
        let _ = MODE.compare_exchange(LOCK, WATCH, Ordering::Relaxed, Ordering::Relaxed);
    }
}

/// The watcher's run loop, to stop it from another thread.
struct Loop(CFRetained<CFRunLoop>);
// SAFETY: only `stop` is called on it, which Apple documents as safe from any thread, and
// Core Foundation's reference counts are atomic.
unsafe impl Send for Loop {}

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
fn record(own: bool, event: Event) -> bool {
    let (effect, hold) = classify(locked(), stop_area(), own, event);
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

/// Switches the tap back on if the system switched it off, and notes whether that worked.
fn keep_on() {
    // SAFETY: `TAP` is null or the tap that the watcher thread keeps alive, and this runs
    // only on that thread.
    if let Some(tap) = unsafe { TAP.load(Ordering::Relaxed).as_ref() } {
        if !CGEvent::tap_is_enabled(tap) {
            CGEvent::tap_enable(tap, true);
        }
        WORKS.store(CGEvent::tap_is_enabled(tap), Ordering::Relaxed);
    }
}

unsafe extern "C-unwind" fn tapped(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: *mut CGEvent,
    _info: *mut c_void,
) -> *mut CGEvent {
    if matches!(
        kind,
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
    ) {
        keep_on();
        return event;
    }
    // SAFETY: for an input event, `event` is null or an event that lives for this call.
    let Some(input) = (unsafe { event.as_ref() }) else {
        return event;
    };
    let input = Some(input);
    let at = CGEvent::location(input);
    let own = CGEvent::integer_value_field(input, CGEventField::EventSourceUserData)
        == NOYCE_INPUT_MARK as i64;
    let keycode = CGEvent::integer_value_field(input, CGEventField::KeyboardEventKeycode);
    let flags = CGEvent::flags(input).0;
    if record(own, rules::event(kind.0, keycode, flags, at.x, at.y)) {
        return std::ptr::null_mut();
    }
    event
}

type Tapped = unsafe extern "C-unwind" fn(
    CGEventTapProxy,
    CGEventType,
    *mut CGEvent,
    *mut c_void,
) -> *mut CGEvent;
type TappedNonNull = unsafe extern "C-unwind" fn(
    CGEventTapProxy,
    CGEventType,
    NonNull<CGEvent>,
    *mut c_void,
) -> *mut CGEvent;

fn run(ready: &mpsc::Sender<Option<Loop>>) {
    // SAFETY: the two types differ only in that `Tapped` allows a null event, which the
    // system may pass when it only says that the tap was switched off; a nullable and a
    // non-null pointer are passed the same way.
    let callback = unsafe { std::mem::transmute::<Tapped, TappedNonNull>(tapped) };
    // SAFETY: `tapped` lives for the whole program and uses no `user_info`.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            rules::watched_events(),
            Some(callback),
            std::ptr::null_mut(),
        )
    };
    let source = tap
        .as_ref()
        .and_then(|tap| CFMachPort::new_run_loop_source(None, Some(tap), 0));
    let (Some(tap), Some(source), Some(run_loop)) = (tap, source, CFRunLoop::current()) else {
        let _ = ready.send(None);
        return;
    };
    // SAFETY: reads a constant of the system.
    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&source), mode);
    TAP.store(CFRetained::as_ptr(&tap).as_ptr(), Ordering::Relaxed);
    keep_on();
    let _ = ready.send(Some(Loop(run_loop)));
    while !QUIT.load(Ordering::Relaxed) {
        CFRunLoop::run_in_mode(mode, CHECK_SECS, false);
        keep_on();
        if MODE.load(Ordering::Relaxed) == LOCK {
            let_go();
        }
    }
    WORKS.store(false, Ordering::Relaxed);
    TAP.store(std::ptr::null_mut(), Ordering::Relaxed);
    // The tap is gone with its port, and with it every hold on the person's input.
    source.invalidate();
    tap.invalidate();
}

/// Starts, changes or stops the watch, and says whether input is now held back. Asking for
/// the same thing again is fine, and asking for the lock again keeps it for another
/// [`INPUT_LOCK_SECS`]. While an app has secure keyboard entry on, nothing is held and the
/// answer is no ([`rules::lock_holds`]).
pub(super) fn watch(mode: InputWatch) -> Result<bool, Error> {
    let mut watcher = WATCHER.lock().unwrap_or_else(PoisonError::into_inner);
    if mode == InputWatch::Off {
        MODE.store(0, Ordering::Relaxed);
        if let Some((run_loop, handle)) = watcher.take() {
            QUIT.store(true, Ordering::Relaxed);
            run_loop.0.stop();
            let _ = handle.join();
        }
        return Ok(false);
    }
    if watcher.is_none() {
        QUIT.store(false, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("noyce-desktop-input".into())
            .spawn(move || run(&tx))
            .map_err(Error::Io)?;
        match rx.recv() {
            Ok(Some(run_loop)) => *watcher = Some((run_loop, handle)),
            _ => {
                let _ = handle.join();
                // The one reason macOS has for refusing a tap.
                return Err(Error::DesktopPermission(ACCESSIBILITY));
            }
        }
    }
    let InputWatch::Lock { stop_area } = mode else {
        MODE.store(WATCH, Ordering::Relaxed);
        return Ok(false);
    };
    let area = stop_area.unwrap_or_default();
    for (slot, value) in STOP_AREA.iter().zip([area.x, area.y, area.w, area.h]) {
        slot.store(value, Ordering::Relaxed);
    }
    LOCK_UNTIL.store(now_ms() + INPUT_LOCK_SECS * 1_000, Ordering::Relaxed);
    let holds = rules::lock_holds(WORKS.load(Ordering::Relaxed), secure_entry());
    MODE.store(if holds { LOCK } else { WATCH }, Ordering::Relaxed);
    Ok(holds)
}

/// The watch as it is now, in one line: for a failing test or a report of a problem. Counts
/// only, no key.
pub(super) fn report() -> String {
    let mode = match MODE.load(Ordering::Relaxed) {
        LOCK => "lock",
        WATCH => "watch",
        _ => "off",
    };
    let left = LOCK_UNTIL.load(Ordering::Relaxed).saturating_sub(now_ms());
    // The keys the system takes to be held down, as a click made now would carry them.
    let held = CGEventSource::flags_state(CGEventSourceStateID::CombinedSessionState).0;
    format!(
        "input watch {mode}, holding {}, {left} ms of the lock left, tap works {}, secure keyboard entry {}, stop area {:?}, {:?}, modifier flags {held:#x}",
        locked(),
        WORKS.load(Ordering::Relaxed),
        secure_entry(),
        stop_area(),
        seq(),
    )
}

pub(super) fn seq() -> InputSeq {
    InputSeq {
        user: USER.load(Ordering::Relaxed),
        stop: STOP.load(Ordering::Relaxed),
    }
}
