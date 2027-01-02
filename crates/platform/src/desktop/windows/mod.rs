//! Computer use on Windows: UI Automation on one worker thread, real input only as a fallback.
#![allow(unsafe_code)]

mod act;
mod capture;
mod input;
mod list;
mod uia;

use std::collections::HashMap;
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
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

use super::worker::{self, Calls, Changes, Tree};
use super::{DesktopBackend, InputSeq, InputWatch, OcrLine, Picture};
use crate::Error;
use list::{hwnd, window_info};

/// Whether this is a desktop a person can see, unlocked.
pub(super) fn session() -> super::DesktopSession {
    list::session()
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
    shared: Arc<Changes>,
    window: Option<u64>,
}

impl Handler {
    /// One window changed, or (no window) something that may concern any of them.
    fn changed(&self) {
        match self.window {
            Some(window) => self.shared.bump(window),
            None => self.shared.bump_where(|_| true),
        }
    }
}

impl IUIAutomationStructureChangedEventHandler_Impl for Handler_Impl {
    fn HandleStructureChangedEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
        _change: StructureChangeType,
        _runtime_id: *const SAFEARRAY,
    ) -> windows::core::Result<()> {
        self.changed();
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
        self.changed();
        Ok(())
    }
}

impl IUIAutomationFocusChangedEventHandler_Impl for Handler_Impl {
    fn HandleFocusChangedEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
    ) -> windows::core::Result<()> {
        self.changed();
        Ok(())
    }
}

impl IUIAutomationEventHandler_Impl for Handler_Impl {
    fn HandleAutomationEvent(
        &self,
        _sender: Ref<'_, IUIAutomationElement>,
        _event: UIA_EVENT_ID,
    ) -> windows::core::Result<()> {
        self.changed();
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

/// How long an app is left alone after something was pressed in it, before it is read again.
/// Windows Settings, read in the first milliseconds after System > Advanced was pressed, stops
/// for good, with any program that reads it (its own thread never comes back; seen on Windows
/// 11 26300 with a plain UI Automation client too). Read 50 ms later it is fine.
const TAKE_IN: Duration = Duration::from_millis(60);

/// Whether an action may make the app go somewhere else, so that it gets [`TAKE_IN`]. Text
/// being typed, the pointer moving and scrolling do not.
const fn rests_after(action: &Action) -> bool {
    !matches!(
        action,
        Action::TypeText(_) | Action::Hover { .. } | Action::Scroll(_) | Action::ScrollAt { .. }
    )
}

struct Cached {
    tree: Tree<IUIAutomationElement>,
    used: Instant,
}

struct Worker {
    auto: IUIAutomation,
    request: IUIAutomationCacheRequest,
    level_request: IUIAutomationCacheRequest,
    shared: Arc<Changes>,
    cache: HashMap<u64, Cached>,
}

impl Worker {
    fn new(shared: Arc<Changes>) -> Result<Self, Error> {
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
        let used = self.cache.iter().map(|(w, c)| (*w, c.used));
        for window in worker::idle(Instant::now(), used) {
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
            let used = self.cache.iter().map(|(w, c)| (*w, c.used));
            if let Some(oldest) = worker::crowded_out(used) {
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
            && cached.tree.fresh(seq)
        {
            cached.used = Instant::now();
            return Ok(DesktopTree {
                window: info,
                root: cached.tree.root.clone(),
                truncated: cached.tree.truncated,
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
                tree: Tree::new(root.clone(), truncated, elements, seq),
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
        if done.is_ok() && rests_after(action) {
            std::thread::sleep(TAKE_IN);
        }
        // Whatever the app reports, what Noyce just did counts as a change.
        self.shared.bump(window.0);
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
                    .and_then(|c| c.tree.elements.get(handle as usize))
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

struct WindowsBackend {
    calls: Calls<Worker>,
    shared: Arc<Changes>,
}

impl WindowsBackend {
    fn start() -> Result<Self, Error> {
        let shared = Arc::new(Changes::default());
        let (calls, inbox) = Calls::new();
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
        Ok(Self { calls, shared })
    }

    /// Runs `work` on the worker thread and waits for its answer.
    fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Worker) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        self.calls.post(work)?.wait()
    }
}

impl DesktopBackend for WindowsBackend {
    fn windows(&self) -> Result<Vec<WindowInfo>, Error> {
        self.call(|_| Ok(list::list_windows()))
    }

    // Asked before every step that reads no controls: one window's own facts, not the list of
    // them all. On the worker, so it is answered in turn with the reads and the steps.
    fn window(&self, window: WindowRef) -> Result<WindowInfo, Error> {
        self.call(move |_| Worker::usable(window))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_is_left_alone_after_a_press_and_not_while_text_is_typed() {
        for pressed in [
            Action::Invoke,
            Action::Select,
            Action::Toggle,
            Action::Expand(true),
            Action::ClickAt { x: 1, y: 1 },
        ] {
            assert!(rests_after(&pressed), "{pressed:?}");
        }
        assert!(!rests_after(&Action::TypeText("a".to_owned())));
    }
}
