//! Computer use on Windows: UI Automation on one worker thread, real input only as a fallback.
#![allow(unsafe_code)]

mod act;
mod capture;
mod input;
mod list;
mod uia;

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use noyce_core::desktop::{
    Action, DesktopNode, DesktopTree, KeyChord, Rect, WindowInfo, WindowRef, is_navigation_key,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::core::{Interface, Ref, implement};

use super::{
    CACHE_IDLE_SECS, DesktopBackend, InputSeq, InputWatch, MAX_CACHED_WINDOWS, OcrLine, Picture,
};
use crate::Error;
use list::{hwnd, window_info};

/// Whether this is a desktop a person can see, unlocked.
pub(super) fn session() -> super::DesktopSession {
    list::session()
}

/// Longest any one request to the worker may take.
const CALL_TIMEOUT: Duration = Duration::from_secs(8);

/// How long a cached tree is returned without reading the window again.
const CACHE_FRESH: Duration = Duration::from_millis(250);

/// How often each cached window changed, and the bell that rings when one does.
#[derive(Default)]
struct Shared {
    seqs: Mutex<HashMap<u64, u64>>,
    changed: Condvar,
}

impl Shared {
    /// One window changed, or (`None`) something that may concern any of them.
    fn bump(&self, window: Option<u64>) {
        let mut seqs = self.seqs.lock().unwrap_or_else(PoisonError::into_inner);
        match window {
            Some(w) => {
                if let Some(seq) = seqs.get_mut(&w) {
                    *seq += 1;
                }
            }
            None => seqs.values_mut().for_each(|seq| *seq += 1),
        }
        drop(seqs);
        self.changed.notify_all();
    }

    fn seq(&self, window: u64) -> u64 {
        let mut seqs = self.seqs.lock().unwrap_or_else(PoisonError::into_inner);
        *seqs.entry(window).or_insert(1)
    }

    fn forget(&self, window: u64) {
        self.seqs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&window);
    }
}

/// Receives UI Automation's change events. It only counts: it never calls back into UI
/// Automation, which the event threads do not allow.
#[implement(
    IUIAutomationStructureChangedEventHandler,
    IUIAutomationPropertyChangedEventHandler,
    IUIAutomationFocusChangedEventHandler,
    IUIAutomationEventHandler
)]
struct Handler {
    shared: Arc<Shared>,
    window: Option<u64>,
}

impl IUIAutomationStructureChangedEventHandler_Impl for Handler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
        _change: StructureChangeType,
        _runtime_id: *const SAFEARRAY,
    ) -> windows::core::Result<()> {
        self.shared.bump(self.window);
        Ok(())
    }
}

impl IUIAutomationPropertyChangedEventHandler_Impl for Handler_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
        _property: UIA_PROPERTY_ID,
        _value: &VARIANT,
    ) -> windows::core::Result<()> {
        self.shared.bump(self.window);
        Ok(())
    }
}

impl IUIAutomationFocusChangedEventHandler_Impl for Handler_Impl {
    fn HandleFocusChangedEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
    ) -> windows::core::Result<()> {
        self.shared.bump(self.window);
        Ok(())
    }
}

impl IUIAutomationEventHandler_Impl for Handler_Impl {
    fn HandleAutomationEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
        _event: UIA_EVENT_ID,
    ) -> windows::core::Result<()> {
        self.shared.bump(self.window);
        Ok(())
    }
}

// A control's value is not in this list on purpose: its change event carries the whole new
// value, and for a text of more than about 16,000 characters (a long document in Notepad)
// the process ended with a corrupted heap (0xC0000374) right after typing. A text that
// changed is heard through `UIA_Text_TextChangedEventId`; other values are seen at the next
// read.
const WATCHED_PROPERTIES: &[UIA_PROPERTY_ID] = &[
    UIA_NamePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
];

const WATCHED_EVENTS: &[UIA_EVENT_ID] = &[
    UIA_Window_WindowOpenedEventId,
    UIA_Window_WindowClosedEventId,
    UIA_MenuOpenedEventId,
    UIA_MenuClosedEventId,
    UIA_Text_TextChangedEventId,
    UIA_SelectionItem_ElementSelectedEventId,
    UIA_Invoke_InvokedEventId,
];

struct Cached {
    root: DesktopNode,
    truncated: bool,
    elements: Vec<IUIAutomationElement>,
    read_seq: u64,
    read: Instant,
    used: Instant,
}

struct Worker {
    auto: IUIAutomation,
    request: IUIAutomationCacheRequest,
    level_request: IUIAutomationCacheRequest,
    shared: Arc<Shared>,
    cache: HashMap<u64, Cached>,
}

impl Worker {
    fn new(shared: Arc<Shared>) -> Result<Self, Error> {
        // SAFETY: this thread joins the multithreaded apartment for its whole life and makes
        // its own automation object; results are checked.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(|e| uia::os("CoInitializeEx", &e))?;
            let auto: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| uia::os("CoCreateInstance", &e))?;
            // An app that stopped answering must not hold the worker for long.
            if let Ok(auto2) = auto.cast::<IUIAutomation2>() {
                let _ = auto2.SetConnectionTimeout(2_000);
                let _ = auto2.SetTransactionTimeout(4_000);
            }
            let request = uia::cache_request(&auto, true)?;
            let level_request = uia::cache_request(&auto, false)?;
            Ok(Self {
                auto,
                request,
                level_request,
                shared,
                cache: HashMap::new(),
            })
        }
    }

    /// Listens for changes in one window. Failing to listen is not fatal: waits then time out
    /// and the next read is a fresh one.
    fn listen(&self, window: u64) {
        let handler = Handler {
            shared: self.shared.clone(),
            window: Some(window),
        };
        let structure: IUIAutomationStructureChangedEventHandler = handler.into();
        // SAFETY: COM calls on this thread's automation object with interfaces that live until
        // `RemoveAllEventHandlers`; failures are ignored on purpose (see above).
        unsafe {
            let Ok(root) = self.auto.ElementFromHandle(hwnd(WindowRef(window))) else {
                return;
            };
            let _ = self.auto.AddStructureChangedEventHandler(
                &root,
                TreeScope_Subtree,
                None,
                &structure,
            );
            if let Ok(property) = structure.cast::<IUIAutomationPropertyChangedEventHandler>() {
                let _ = self.auto.AddPropertyChangedEventHandlerNativeArray(
                    &root,
                    TreeScope_Subtree,
                    None,
                    &property,
                    WATCHED_PROPERTIES,
                );
            }
            if let Ok(event) = structure.cast::<IUIAutomationEventHandler>() {
                for id in WATCHED_EVENTS {
                    let _ = self.auto.AddAutomationEventHandler(
                        *id,
                        &root,
                        TreeScope_Subtree,
                        None,
                        &event,
                    );
                }
            }
        }
    }

    /// Listens for the keyboard focus moving anywhere: it may concern any cached window.
    fn listen_focus(&self) {
        let focus: IUIAutomationFocusChangedEventHandler = Handler {
            shared: self.shared.clone(),
            window: None,
        }
        .into();
        // SAFETY: as in `listen`.
        let _ = unsafe { self.auto.AddFocusChangedEventHandler(None, &focus) };
    }

    /// Drops a window and sets the listeners up again for the ones that stay.
    fn forget(&mut self, window: u64) {
        self.cache.remove(&window);
        self.shared.forget(window);
        // SAFETY: COM call on this thread's automation object.
        let _ = unsafe { self.auto.RemoveAllEventHandlers() };
        if !self.cache.is_empty() {
            self.listen_focus();
            for kept in self.cache.keys() {
                self.listen(*kept);
            }
        }
    }

    fn forget_idle(&mut self) {
        let idle = Duration::from_secs(CACHE_IDLE_SECS);
        let gone: Vec<u64> = self
            .cache
            .iter()
            .filter(|(_, c)| c.used.elapsed() > idle)
            .map(|(w, _)| *w)
            .collect();
        for window in gone {
            self.forget(window);
        }
    }

    fn usable(window: WindowRef) -> Result<WindowInfo, Error> {
        let info = window_info(hwnd(window)).ok_or(Error::DesktopWindowGone)?;
        if info.elevated {
            return Err(Error::DesktopElevated);
        }
        Ok(info)
    }

    fn snapshot(&mut self, window: WindowRef) -> Result<DesktopTree, Error> {
        self.forget_idle();
        let info = match Self::usable(window) {
            Ok(info) => info,
            Err(e) => {
                self.forget(window.0);
                return Err(e);
            }
        };
        let known = self.cache.contains_key(&window.0);
        if !known {
            if self.cache.len() >= MAX_CACHED_WINDOWS
                && let Some(oldest) = self
                    .cache
                    .iter()
                    .min_by_key(|(_, c)| c.used)
                    .map(|(w, _)| *w)
            {
                self.forget(oldest);
            }
            let first = self.cache.is_empty();
            // Listen before reading, so nothing that changes meanwhile is missed.
            let _ = self.shared.seq(window.0);
            self.listen(window.0);
            if first {
                self.listen_focus();
            }
        }
        let seq = self.shared.seq(window.0);
        // Not every app says when it changes, so a cached tree is trusted only for a moment.
        if let Some(cached) = self.cache.get_mut(&window.0)
            && cached.read_seq == seq
            && cached.read.elapsed() < CACHE_FRESH
        {
            cached.used = Instant::now();
            return Ok(DesktopTree {
                window: info,
                root: cached.root.clone(),
                truncated: cached.truncated,
                seq,
            });
        }
        // shortcut: a change re-reads the whole window in one bulk call instead of patching
        // the cached tree; upgrade to per-element refresh if large apps miss the speed targets.
        let mut elements = Vec::new();
        let mut read = self.read(window, &mut elements);
        // A window that changes while it is read can fail the read; it settles within moments.
        if read.is_err() {
            std::thread::sleep(Duration::from_millis(40));
            read = self.read(window, &mut elements);
        }
        let (root, truncated) = match read {
            Ok(read) => read,
            Err(e) => {
                self.forget(window.0);
                return Err(e);
            }
        };
        self.cache.insert(
            window.0,
            Cached {
                root: root.clone(),
                truncated,
                elements,
                read_seq: seq,
                read: Instant::now(),
                used: Instant::now(),
            },
        );
        Ok(DesktopTree {
            window: info,
            root,
            truncated,
            seq,
        })
    }

    fn read(
        &self,
        window: WindowRef,
        elements: &mut Vec<IUIAutomationElement>,
    ) -> Result<(DesktopNode, bool), Error> {
        uia::read_tree(
            &self.auto,
            &self.request,
            &self.level_request,
            hwnd(window),
            elements,
        )
    }

    fn act(&mut self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error> {
        Self::usable(window)?;
        let done = self.act_inner(window, handle, action);
        // Whatever the app reports, what Noyce just did counts as a change.
        self.shared.bump(Some(window.0));
        done
    }

    fn act_inner(&mut self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error> {
        let front = || act::bring_to_front(hwnd(window));
        // The second guard below the daemon's: nothing is ever typed into a secure field.
        let secure = || act::focus_is_password(&self.auto);
        // The mouse acts on whatever is on top: it must be the app the person allowed.
        let on_app = |x: i32, y: i32| {
            if list::point_in_app(hwnd(window), x, y) {
                Ok(())
            } else {
                Err(Error::DesktopCovered)
            }
        };
        match action {
            Action::ClickAt { x, y } => {
                front()?;
                on_app(*x, *y)?;
                act::click_at(*x, *y)
            }
            Action::Click {
                x,
                y,
                button,
                double,
                mods,
            } => {
                front()?;
                on_app(*x, *y)?;
                act::click(*x, *y, *button, *double, *mods)
            }
            Action::Hover { x, y } => {
                front()?;
                on_app(*x, *y)?;
                act::hover(*x, *y)
            }
            Action::Drag {
                x,
                y,
                to_x,
                to_y,
                mods,
            } => {
                front()?;
                on_app(*x, *y)?;
                on_app(*to_x, *to_y)?;
                act::drag(*x, *y, *to_x, *to_y, *mods)
            }
            Action::ScrollAt { x, y, dir } => {
                front()?;
                on_app(*x, *y)?;
                act::scroll_at(*x, *y, *dir)
            }
            Action::CloseWindow => act::close_window(hwnd(window)),
            Action::TypeText(text) => {
                front()?;
                if secure() {
                    return Err(Error::DesktopSecureFocus);
                }
                act::type_text(text)
            }
            Action::Key(chord) => {
                front()?;
                if !is_navigation_key(chord) && secure() {
                    return Err(Error::DesktopSecureFocus);
                }
                act::press_key(chord)
            }
            pattern => {
                let element = self
                    .cache
                    .get(&window.0)
                    .and_then(|c| c.elements.get(handle as usize))
                    .ok_or(Error::DesktopElementGone)?;
                if let Action::SetValue(text) = pattern
                    && let Some(field) = act::combo_edit(&self.auto, element)
                {
                    // Typed, a line break is Enter and a tab leaves the field: neither belongs
                    // in one line of text. And nothing is emptied for a text too long to type.
                    if text.contains(['\n', '\r', '\t']) {
                        return Err(Error::DesktopNoPattern);
                    }
                    act::can_type(text)?;
                    front()?;
                    act::act_pattern(&field, &Action::Focus)?;
                    if secure() {
                        return Err(Error::DesktopSecureFocus);
                    }
                    // Over what is there: select it all, clear it, type.
                    for (ctrl, key) in [(true, "a"), (false, "delete")] {
                        act::press_key(&KeyChord {
                            ctrl,
                            alt: false,
                            shift: false,
                            meta: false,
                            key: key.to_owned(),
                        })?;
                    }
                    return act::type_text(text);
                }
                act::act_pattern(element, pattern)
            }
        }
    }
}

type Job = Box<dyn FnOnce(&mut Worker) + Send>;

struct WindowsBackend {
    jobs: Mutex<mpsc::Sender<Job>>,
    shared: Arc<Shared>,
}

impl WindowsBackend {
    fn start() -> Result<Self, Error> {
        let shared = Arc::new(Shared::default());
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (ready, started) = mpsc::channel();
        let for_worker = shared.clone();
        std::thread::Builder::new()
            .name("noyce-desktop".into())
            .spawn(move || {
                let mut worker = match Worker::new(for_worker) {
                    Ok(worker) => {
                        let _ = ready.send(Ok(()));
                        worker
                    }
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                for job in inbox {
                    job(&mut worker);
                }
            })
            .map_err(Error::Io)?;
        started.recv().map_err(|_| Error::DesktopTimeout)??;
        Ok(Self {
            jobs: Mutex::new(jobs),
            shared,
        })
    }

    /// Runs `work` on the worker thread and waits for its answer.
    fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Worker) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let (reply, answer) = mpsc::channel();
        let job: Job = Box::new(move |worker| {
            let _ = reply.send(work(worker));
        });
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(job)
            .map_err(|_| Error::DesktopTimeout)?;
        answer
            .recv_timeout(CALL_TIMEOUT)
            .map_err(|_| Error::DesktopTimeout)?
    }
}

impl DesktopBackend for WindowsBackend {
    fn windows(&self) -> Result<Vec<WindowInfo>, Error> {
        self.call(|_| Ok(list::list_windows()))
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
        let until = Instant::now() + timeout;
        let mut seqs = self
            .shared
            .seqs
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            let now = seqs.get(&window.0).copied().unwrap_or(0);
            if now > after_seq {
                return Ok(now);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::DesktopTimeout);
            }
            seqs = self
                .shared
                .changed
                .wait_timeout(seqs, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn capture(&self, window: WindowRef, region: Option<Rect>) -> Result<Picture, Error> {
        self.call(move |_| {
            Worker::usable(window)?;
            capture::capture(hwnd(window), region)
        })
    }

    fn ocr(&self, window: WindowRef, region: Option<Rect>) -> Result<Vec<OcrLine>, Error> {
        self.call(move |_| {
            Worker::usable(window)?;
            capture::ocr(hwnd(window), region)
        })
    }

    fn bring_to_front(&self, window: WindowRef) -> Result<(), Error> {
        self.call(move |_| {
            Worker::usable(window)?;
            act::bring_to_front(hwnd(window))
        })
    }

    fn watch_input(&self, mode: InputWatch) -> Result<bool, Error> {
        input::watch(mode)?;
        Ok(matches!(mode, InputWatch::Lock { .. }))
    }

    fn input(&self) -> InputSeq {
        input::seq()
    }

    fn release(&self, window: WindowRef) {
        let _ = self.call(move |worker| {
            worker.forget(window.0);
            Ok(())
        });
    }
}

pub(super) fn backend() -> Result<Arc<dyn DesktopBackend>, Error> {
    static BACKEND: OnceLock<Option<Arc<WindowsBackend>>> = OnceLock::new();
    BACKEND
        .get_or_init(|| WindowsBackend::start().ok().map(Arc::new))
        .clone()
        .map(|backend| backend as Arc<dyn DesktopBackend>)
        .ok_or(Error::DesktopOs {
            call: "UI Automation",
            code: 0,
        })
}
