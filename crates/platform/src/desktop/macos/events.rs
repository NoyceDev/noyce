//! Notices that an app changed, through an `AXObserver` on the worker's run loop. It only
//! counts. Apps do not always tell, so nothing depends on it: a read is trusted only for a
//! moment, and a wait that hears nothing ends by itself.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

use objc2_application_services::{AXError, AXObserver, AXUIElement};
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFString, kCFRunLoopDefaultMode,
};

use super::super::worker::Changes;

/// What is listened for, on the app as a whole.
const NOTIFICATIONS: [&str; 16] = [
    "AXValueChanged",
    "AXTitleChanged",
    "AXCreated",
    "AXUIElementDestroyed",
    "AXFocusedUIElementChanged",
    "AXFocusedWindowChanged",
    "AXWindowCreated",
    "AXSheetCreated",
    "AXLayoutChanged",
    "AXSelectedChildrenChanged",
    "AXSelectedRowsChanged",
    "AXRowCountChanged",
    "AXRowExpanded",
    "AXRowCollapsed",
    "AXMenuOpened",
    "AXMenuClosed",
];

struct Notice {
    shared: Arc<Changes>,
    window: u64,
}

/// Counts the changes of one app for one window until it is dropped. Made, called and
/// dropped on the worker thread.
pub(super) struct Listener {
    source: CFRetained<CFRunLoopSource>,
    notice: NonNull<Notice>,
    // Dropped last: the app is told to stop when the observer goes.
    _observer: CFRetained<AXObserver>,
}

unsafe extern "C-unwind" fn changed(
    _observer: NonNull<AXObserver>,
    _element: NonNull<AXUIElement>,
    _name: NonNull<CFString>,
    notice: *mut c_void,
) {
    // SAFETY: `notice` is the `Notice` of a `Listener`, which frees it only after taking the
    // observer off this thread's run loop, and this runs only from that run loop.
    let notice = unsafe { &*notice.cast::<Notice>() };
    notice.shared.bump(notice.window);
}

impl Listener {
    /// Starts listening. None when the app cannot be listened to, which is not fatal.
    pub(super) fn start(
        pid: u32,
        app: &AXUIElement,
        window: u64,
        shared: Arc<Changes>,
    ) -> Option<Self> {
        let run_loop = CFRunLoop::current()?;
        let mut observer: *mut AXObserver = std::ptr::null_mut();
        // SAFETY: `observer` is a writable local; on success it holds an object this call
        // owns. `changed` has the signature the API asks for.
        let observer = unsafe {
            let code = AXObserver::create(
                pid as libc::pid_t,
                Some(changed),
                NonNull::from(&mut observer),
            );
            if code != AXError::Success {
                return None;
            }
            CFRetained::from_raw(NonNull::new(observer)?)
        };
        let notice = NonNull::from(Box::leak(Box::new(Notice { shared, window })));
        // SAFETY: the observer is alive; its source is kept with it below.
        let source = unsafe { observer.run_loop_source() };
        let listener = Self {
            source,
            notice,
            _observer: observer,
        };
        for name in NOTIFICATIONS {
            let name = CFString::from_static_str(name);
            // SAFETY: `notice` stays valid until the listener is dropped, see `changed`.
            let code = unsafe {
                listener
                    ._observer
                    .add_notification(app, &name, notice.as_ptr().cast())
            };
            // An app that does not answer would take a second for each of them.
            if code == AXError::CannotComplete {
                break;
            }
        }
        // SAFETY: reads a constant of the system.
        let mode = unsafe { kCFRunLoopDefaultMode };
        run_loop.add_source(Some(&listener.source), mode);
        Some(listener)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // No callback can come after this: they come only from this source.
        self.source.invalidate();
        // SAFETY: `notice` came from `Box::leak` in `start` and is freed only here.
        drop(unsafe { Box::from_raw(self.notice.as_ptr()) });
    }
}
