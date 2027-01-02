//! Computer use on macOS: the Accessibility API on one worker thread, real input only as a
//! fallback. What needs no system call is in `macos_rules`.
#![allow(unsafe_code)]

mod act;
mod ax;
mod capture;
mod events;
mod input;
mod list;

use std::collections::HashMap;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use noyce_core::desktop::{
    Action, DesktopNode, DesktopTree, Rect, WindowInfo, WindowRef, is_navigation_key,
};
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, kCFRunLoopDefaultMode,
};

use super::macos_rules::ACCESSIBILITY;
use super::worker::{self, Calls, Changes, Job, Tree};
use super::{DesktopBackend, InputSeq, InputWatch, OcrLine, Picture};
use crate::Error;
use ax::El;
use events::Listener;
use list::Found;

/// Whether this is a desktop a person can see, unlocked, that Noyce may use.
pub(super) fn session() -> super::DesktopSession {
    list::session()
}

/// The permission of macOS that computer use still lacks, in words for the person.
pub(super) fn permission_missing() -> Option<&'static str> {
    super::macos_rules::permission_missing(ax::trusted(), capture::may())
}

/// Asks macOS for the permissions computer use needs, each only when the person has not
/// given it yet: Accessibility, and Screen Recording for pictures of windows.
pub(super) fn request_access() {
    if !ax::trusted() {
        ax::ask_trust();
    }
    if !capture::may() {
        capture::ask();
    }
}

/// What computer use sees of the keyboard and of its own watch on the person's input, in one
/// line. Nothing the person typed is in it.
pub(super) fn diagnostics() -> String {
    format!(
        "{}; {}; accessibility allowed {}, pictures allowed {}",
        act::keyboard_report(),
        input::report(),
        ax::trusted(),
        capture::may()
    )
}

/// Longest the worker sleeps before it looks whether a window went unused.
const IDLE_CHECK_SECS: f64 = 30.0;

/// A window the worker knows.
struct Known {
    app: El,
    window: El,
    _listener: Option<Listener>,
    tree: Option<Tree<El>>,
    used: Instant,
}

fn usable(window: WindowRef) -> Result<Found, Error> {
    list::find(window).ok_or(Error::DesktopWindowGone)
}

struct Worker {
    shared: Arc<Changes>,
    known: HashMap<u64, Known>,
}

impl Worker {
    fn forget(&mut self, window: u64) {
        self.known.remove(&window);
        self.shared.forget(window);
    }

    fn forget_idle(&mut self) {
        let used = self.known.iter().map(|(w, k)| (*w, k.used));
        for window in worker::idle(Instant::now(), used) {
            self.forget(window);
        }
    }

    /// Looks the window up, and forgets it when it is gone.
    fn look_up(&mut self, window: WindowRef) -> Result<Found, Error> {
        if !ax::trusted() {
            return Err(Error::DesktopPermission(ACCESSIBILITY));
        }
        let found = usable(window);
        if found.is_err() {
            self.forget(window.0);
        }
        found
    }

    /// The window's elements, found on first use. It is listened to from then on.
    fn open(&mut self, found: &Found) -> Result<&mut Known, Error> {
        let window = found.info.window.0;
        if !self.known.contains_key(&window) {
            let app = ax::app(found.info.pid);
            let element = list::element(found, &app)?;
            let used = self.known.iter().map(|(w, k)| (*w, k.used));
            if let Some(oldest) = worker::crowded_out(used) {
                self.forget(oldest);
            }
            // Electron apps build their tree only when asked to; others refuse this.
            let _ = ax::set_flag(&app, "AXManualAccessibility", true);
            // Listen before reading, so nothing that changes meanwhile is missed.
            let _ = self.shared.seq(window);
            let listener = Listener::start(found.info.pid, &app, window, self.shared.clone());
            self.known.insert(
                window,
                Known {
                    app,
                    window: element,
                    _listener: listener,
                    tree: None,
                    used: Instant::now(),
                },
            );
        }
        let known = self
            .known
            .get_mut(&window)
            .ok_or(Error::DesktopWindowGone)?;
        known.used = Instant::now();
        Ok(known)
    }

    fn snapshot(&mut self, window: WindowRef) -> Result<DesktopTree, Error> {
        self.forget_idle();
        let found = self.look_up(window)?;
        let mut tried = self.read(&found);
        // A window that changes while it is read can fail the read; it settles within
        // moments. An app that does not answer is not asked twice.
        if !matches!(
            tried,
            Ok(_) | Err(Error::DesktopTimeout | Error::DesktopPermission(_))
        ) {
            self.forget(window.0);
            std::thread::sleep(Duration::from_millis(40));
            tried = self.read(&found);
        }
        if tried.is_err() {
            self.forget(window.0);
        }
        let (root, truncated, seq) = tried?;
        let mut info = found.info;
        if info.title.is_empty() {
            // The window list has no titles without the Screen Recording permission.
            info.title = Some(root.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| info.app_name.clone());
        }
        Ok(DesktopTree {
            window: info,
            root,
            truncated,
            seq,
        })
    }

    fn read(&mut self, found: &Found) -> Result<(DesktopNode, bool, u64), Error> {
        let shared = self.shared.clone();
        let known = self.open(found)?;
        let seq = shared.seq(found.info.window.0);
        // Not every app says when it changes, so a cached tree is trusted only for a moment.
        if let Some(tree) = &known.tree
            && tree.fresh(seq)
        {
            return Ok((tree.root.clone(), tree.truncated, seq));
        }
        let mut elements = Vec::new();
        let (root, truncated) = ax::read_tree(&known.app, &known.window, &mut elements)?;
        known.tree = Some(Tree::new(root.clone(), truncated, elements, seq));
        Ok((root, truncated, seq))
    }

    fn act(&mut self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error> {
        let found = self.look_up(window)?;
        let done = self.act_inner(&found, handle, action);
        // Whatever the app reports, what Noyce just did counts as a change.
        self.shared.bump(window.0);
        done
    }

    fn act_inner(&mut self, found: &Found, handle: u32, action: &Action) -> Result<(), Error> {
        // Real keys and clicks never go to a locked screen: they would land in whatever asks
        // for the password there. The yes for this step may be minutes old.
        let real_input = matches!(
            action,
            Action::ClickAt { .. }
                | Action::Click { .. }
                | Action::Hover { .. }
                | Action::Drag { .. }
                | Action::ScrollAt { .. }
                | Action::TypeText(_)
                | Action::Key(_)
        );
        if real_input {
            match list::session() {
                super::DesktopSession::Available => {}
                super::DesktopSession::Locked => {
                    return Err(Error::DesktopNoSession("The screen is locked."));
                }
                super::DesktopSession::Unavailable(why) => {
                    return Err(Error::DesktopNoSession(why));
                }
            }
        }
        match action {
            Action::ClickAt { x, y } => {
                self.on_app(found, &[(*x, *y)])?;
                act::click_at(*x, *y)
            }
            Action::Click {
                x,
                y,
                button,
                double,
                mods,
            } => {
                self.on_app(found, &[(*x, *y)])?;
                act::click(*x, *y, *button, *double, *mods)
            }
            Action::Hover { x, y } => {
                self.on_app(found, &[(*x, *y)])?;
                act::hover(*x, *y)
            }
            Action::Drag {
                x,
                y,
                to_x,
                to_y,
                mods,
            } => {
                let (from, to) = ((*x, *y), (*to_x, *to_y));
                self.on_app(found, &[from, to])?;
                act::drag(from, to, *mods)
            }
            Action::ScrollAt { x, y, dir } => {
                self.on_app(found, &[(*x, *y)])?;
                act::scroll_at(*x, *y, *dir)
            }
            Action::CloseWindow => {
                let known = self.open(found)?;
                act::close_window(&known.window)
            }
            Action::TypeText(text) => {
                // The second guard below the daemon's: nothing is ever typed into a secure
                // field.
                let app = self.bring_to_front(found)?;
                if ax::focus_is_secure(&app) {
                    return Err(Error::DesktopSecureFocus);
                }
                act::type_text(text)
            }
            Action::Key(chord) => {
                let app = self.bring_to_front(found)?;
                if !is_navigation_key(chord) && ax::focus_is_secure(&app) {
                    return Err(Error::DesktopSecureFocus);
                }
                act::press_key(chord)
            }
            own => {
                let element = self
                    .known
                    .get(&found.info.window.0)
                    .and_then(|k| k.tree.as_ref())
                    .and_then(|t| t.elements.get(handle as usize))
                    .ok_or(Error::DesktopElementGone)?;
                act::act_on(element, own)
            }
        }
    }

    /// Puts the window in front and refuses unless its app is on top at every point the mouse
    /// will act on: the mouse acts on whatever is there.
    fn on_app(&mut self, found: &Found, points: &[(i32, i32)]) -> Result<(), Error> {
        self.bring_to_front(found)?;
        if points
            .iter()
            .any(|(x, y)| !list::point_in_app(found.info.pid, *x, *y))
        {
            return Err(Error::DesktopCovered);
        }
        Ok(())
    }

    /// Puts the window in front and gives its app.
    fn bring_to_front(&mut self, found: &Found) -> Result<El, Error> {
        let known = self.open(found)?;
        act::bring_to_front(&known.app, &known.window)?;
        Ok(known.app.clone())
    }
}

/// Wakes the worker, which sleeps in its run loop.
struct Bell {
    run_loop: CFRetained<CFRunLoop>,
    source: CFRetained<CFRunLoopSource>,
}
// SAFETY: only `signal` and `wake_up` are called from other threads, which Apple documents as
// safe from any thread, and Core Foundation's reference counts are atomic.
unsafe impl Send for Bell {}
// SAFETY: as above.
unsafe impl Sync for Bell {}

unsafe extern "C-unwind" fn rung(_info: *mut std::ffi::c_void) {}

impl Bell {
    /// A bell for the run loop of this thread.
    fn hang() -> Option<Self> {
        let run_loop = CFRunLoop::current()?;
        let mut context = CFRunLoopSourceContext {
            version: 0,
            info: std::ptr::null_mut(),
            retain: None,
            release: None,
            copyDescription: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: Some(rung),
        };
        // SAFETY: `context` is a version 0 context whose one callback does nothing; the call
        // copies it.
        let source = unsafe { CFRunLoopSource::new(None, 0, &mut context) }?;
        // SAFETY: reads a constant of the system.
        run_loop.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
        Some(Self { run_loop, source })
    }

    fn ring(&self) {
        self.source.signal();
        self.run_loop.wake_up();
    }
}

fn work(shared: Arc<Changes>, inbox: &mpsc::Receiver<Job<Worker>>) {
    ax::limit_messages();
    let mut worker = Worker {
        shared,
        known: HashMap::new(),
    };
    // SAFETY: reads a constant of the system.
    let mode = unsafe { kCFRunLoopDefaultMode };
    loop {
        // What apps said meanwhile is counted before the next job looks at the counts.
        CFRunLoop::run_in_mode(mode, 0.0, false);
        match inbox.try_recv() {
            Ok(job) => autoreleasepool(|_| job(&mut worker)),
            Err(TryRecvError::Empty) => {
                // Until the bell rings (it stays rung if that was just now) or an app speaks.
                CFRunLoop::run_in_mode(mode, IDLE_CHECK_SECS, true);
                worker.forget_idle();
            }
            Err(TryRecvError::Disconnected) => return,
        }
    }
}

struct MacBackend {
    calls: Calls<Worker>,
    bell: Bell,
    shared: Arc<Changes>,
}

impl MacBackend {
    fn start() -> Result<Self, Error> {
        let shared = Arc::new(Changes::default());
        let (calls, inbox) = Calls::new();
        let (ready, started) = mpsc::channel();
        let for_worker = shared.clone();
        std::thread::Builder::new()
            .name("noyce-desktop".into())
            .spawn(move || {
                let _ = ready.send(Bell::hang());
                work(for_worker, &inbox);
            })
            .map_err(Error::Io)?;
        let bell = started.recv().ok().flatten().ok_or(Error::DesktopOs {
            call: "CFRunLoopSourceCreate",
            code: 0,
        })?;
        Ok(Self {
            calls,
            bell,
            shared,
        })
    }

    /// Runs `work` on the worker thread, which sleeps in its run loop until the bell rings, and
    /// waits for its answer.
    fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Worker) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let answer = self.calls.post(work)?;
        self.bell.ring();
        answer.wait()
    }
}

impl DesktopBackend for MacBackend {
    fn windows(&self) -> Result<Vec<WindowInfo>, Error> {
        self.call(|_| {
            if ax::trusted() {
                Ok(list::list_windows())
            } else {
                Err(Error::DesktopPermission(ACCESSIBILITY))
            }
        })
    }

    fn window(&self, window: WindowRef) -> Result<WindowInfo, Error> {
        self.call(move |worker| {
            let info = worker.look_up(window)?.info;
            if info.title.is_empty() {
                // Without the Screen Recording permission the window list has no titles, and
                // the title says what the window shows: it is read with the controls, as before.
                return worker.snapshot(window).map(|tree| tree.window);
            }
            Ok(info)
        })
    }

    fn snapshot(&self, window: WindowRef) -> Result<DesktopTree, Error> {
        self.call(move |worker| worker.snapshot(window))
    }

    fn act(&self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error> {
        let action = action.clone();
        self.call(move |worker| worker.act(window, handle, &action))
    }

    fn wait_change(
        &self,
        window: WindowRef,
        after_seq: u64,
        timeout: Duration,
    ) -> Result<u64, Error> {
        self.shared.wait(window.0, after_seq, timeout)
    }

    // Pictures need nothing of the worker, so they do not hold it up.
    fn capture(&self, window: WindowRef, region: Option<Rect>) -> Result<Picture, Error> {
        autoreleasepool(|_| capture::capture(&usable(window)?, region))
    }

    fn ocr(&self, window: WindowRef, region: Option<Rect>) -> Result<Vec<OcrLine>, Error> {
        autoreleasepool(|_| capture::ocr(&usable(window)?, region))
    }

    fn bring_to_front(&self, window: WindowRef) -> Result<(), Error> {
        self.call(move |worker| {
            let found = worker.look_up(window)?;
            worker.bring_to_front(&found).map(|_| ())
        })
    }

    fn watch_input(&self, mode: InputWatch) -> Result<bool, Error> {
        input::watch(mode)
    }

    fn input(&self) -> InputSeq {
        input::seq()
    }

    fn screen_taken(&self) -> bool {
        matches!(session(), super::DesktopSession::Locked)
    }

    fn release(&self, window: WindowRef) {
        let _ = self.call(move |worker| {
            worker.forget(window.0);
            Ok(())
        });
    }
}

pub(super) fn backend() -> Result<Arc<dyn DesktopBackend>, Error> {
    static BACKEND: OnceLock<Option<Arc<MacBackend>>> = OnceLock::new();
    BACKEND
        .get_or_init(|| MacBackend::start().ok().map(Arc::new))
        .clone()
        .map(|backend| backend as Arc<dyn DesktopBackend>)
        .ok_or(Error::DesktopOs {
            call: "Accessibility",
            code: 0,
        })
}
