//! Computer use on Linux: what apps say over the accessibility bus (AT-SPI) on one worker
//! thread. Real input only as a fallback and only on X11.

mod act;
mod bus;
mod capture;
mod events;
mod input;
mod session;
mod tree;
mod x11;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use noyce_core::desktop::{
    Action, DesktopNode, DesktopTree, Rect, Role, WindowInfo, WindowRef, is_navigation_key,
};
use x11rb::protocol::xproto::Window;

use super::worker::{self, Calls, Changes, Tree};
use super::{DesktopBackend, DesktopSession, InputSeq, InputWatch, OcrLine, Picture};
use crate::Error;
use bus::{Bus, Obj};
use events::Listener;
use session::Display;
use tree::{Element, Frame, Read};
use x11::X;

/// Whether the desktop's accessibility setting is known to be off.
pub(super) fn accessibility_setting_off() -> bool {
    bus::setting_off()
}

/// Whether this is a desktop a person can see, unlocked.
pub(super) fn session() -> DesktopSession {
    session::session()
}

/// How many windows [`Worker::read_before`] holds before it starts over.
const MAX_READ_BEFORE: usize = 512;

const NO_INPUT: Error = Error::DesktopPermission(
    "Wayland does not let Noyce press keys or click. Use the window's own controls, or sign in to an X11 session.",
);
const FOCUS_UNKNOWN: Error = Error::DesktopPermission(
    "This app does not say where the keyboard is, so it could be a password field. Nothing was typed.",
);
const KEYBOARD_ELSEWHERE: Error = Error::DesktopPermission(
    "Another window has the keyboard, so no key was sent. If this window has a dialog open, send the keys to the dialog, which is listed as a window.",
);

/// How often each cached window changed, and which apps a change may come from.
#[derive(Default)]
struct Shared {
    changes: Changes,
    /// The connections of the apps behind each window.
    apps: Mutex<HashMap<u64, HashSet<String>>>,
}

impl Shared {
    fn with_apps<T>(&self, work: impl FnOnce(&mut HashMap<u64, HashSet<String>>) -> T) -> T {
        work(&mut self.apps.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn bump(&self, window: u64) {
        self.changes.bump(window);
    }

    /// An app said something changed. It may concern any of its windows.
    fn bump_app(&self, app: &str) {
        self.with_apps(|apps| {
            self.changes
                .bump_where(|window| apps.get(&window).is_some_and(|known| known.contains(app)));
        });
    }

    fn seq(&self, window: u64) -> u64 {
        self.changes.seq(window)
    }

    fn forget(&self, window: u64) {
        self.changes.forget(window);
        self.with_apps(|apps| apps.remove(&window));
    }
}

struct Cached {
    tree: Tree<Element>,
    used: Instant,
}

/// A window and how to reach it.
struct Target {
    info: WindowInfo,
    /// What the app calls it, when the app describes itself at all.
    frame: Option<Obj>,
}

struct Worker {
    display: Display,
    shared: Arc<Shared>,
    bus: Option<Bus>,
    x: Option<X>,
    listener: Option<Listener>,
    cache: HashMap<u64, Cached>,
    /// Windows that answered once, so their apps are running and not still starting.
    read_before: HashSet<u64>,
    /// Wayland gives windows no numbers; these are made from the app's own names for them.
    named: HashMap<u64, Obj>,
}

fn ref_of(obj: &Obj) -> u64 {
    let mut hasher = DefaultHasher::new();
    obj.hash(&mut hasher);
    hasher.finish()
}

/// The display's own number of a window.
fn x_id(window: WindowRef) -> Result<Window, Error> {
    Window::try_from(window.0)
        .ok()
        .filter(|id| *id != 0)
        .ok_or(Error::DesktopWindowGone)
}

impl Worker {
    fn new(display: Display, shared: Arc<Shared>) -> Self {
        Self {
            display,
            shared,
            bus: None,
            x: None,
            listener: None,
            cache: HashMap::new(),
            read_before: HashSet::new(),
            named: HashMap::new(),
        }
    }

    /// The accessibility bus, opened on first use and again when it was restarted.
    fn bus(&mut self) -> Result<&Bus, Error> {
        if self.bus.as_ref().is_some_and(|b| b.conn.is_closed()) {
            self.bus = None;
        }
        match &mut self.bus {
            Some(bus) => Ok(bus),
            none => Ok(none.insert(zbus::block_on(Bus::open())?)),
        }
    }

    /// The display, opened on first use and again when it was restarted.
    fn x(&mut self) -> Result<&X, Error> {
        if self.x.as_ref().is_some_and(|x| !x.alive()) {
            self.x = None;
        }
        match &mut self.x {
            Some(x) => Ok(x),
            none => Ok(none.insert(X::open()?)),
        }
    }

    fn windows(&mut self) -> Result<Vec<WindowInfo>, Error> {
        match self.display {
            Display::X11 => Ok(self.x()?.windows()),
            Display::Wayland => Ok(self
                .described()?
                .into_iter()
                .map(|(_, info)| info)
                .collect()),
        }
    }

    /// Every window the apps describe, for a display that lists none itself.
    fn described(&mut self) -> Result<Vec<(Obj, WindowInfo)>, Error> {
        let bus = self.bus()?;
        let found: Vec<(Obj, WindowInfo)> = zbus::block_on(async {
            let apps = bus.apps().await?;
            let each = apps.iter().map(|app| async move {
                // An app that hangs is left out instead of holding up the list.
                let frames = tree::frames(bus, app).await.unwrap_or_default();
                if frames.is_empty() {
                    return Vec::new();
                }
                let name: String = bus
                    .get(app, bus::ACCESSIBLE, "Name")
                    .await
                    .unwrap_or_default();
                let pid = bus.pid(&app.bus).await.unwrap_or(0);
                frames
                    .into_iter()
                    .filter(|f| f.showing && !f.title.is_empty())
                    .map(|f| described_window(&name, pid, f))
                    .collect()
            });
            Ok::<_, Error>(join_all(each).await.into_iter().flatten().collect())
        })?;
        self.named = found
            .iter()
            .map(|(obj, info)| (info.window.0, obj.clone()))
            .collect();
        Ok(found)
    }

    /// Finds the window and refuses one that belongs to somebody else.
    fn usable(&mut self, window: WindowRef) -> Result<WindowInfo, Error> {
        let info = match self.display {
            Display::X11 => {
                let id = x_id(window)?;
                self.x()?.info(id).ok_or(Error::DesktopWindowGone)?
            }
            Display::Wayland => self.described_one(window)?.1,
        };
        if info.elevated {
            return Err(Error::DesktopElevated);
        }
        Ok(info)
    }

    fn described_one(&mut self, window: WindowRef) -> Result<(Obj, WindowInfo), Error> {
        self.described()?
            .into_iter()
            .find(|(_, info)| info.window == window)
            .ok_or(Error::DesktopWindowGone)
    }

    fn target(&mut self, window: WindowRef) -> Result<Target, Error> {
        let info = self.usable(window)?;
        let frame = match self.display {
            Display::Wayland => self.named.get(&window.0).cloned(),
            Display::X11 => {
                let bus = self.bus()?;
                zbus::block_on(frame_of(bus, &info))?
            }
        };
        Ok(Target { info, frame })
    }

    fn listen(&mut self) {
        if self.listener.as_ref().is_some_and(|l| !l.alive()) {
            self.listener = None;
        }
        if self.listener.is_none() {
            // Failing to listen is not fatal: waits then time out and the next read is fresh.
            match Listener::start(self.shared.clone()) {
                Ok(listener) => self.listener = Some(listener),
                Err(e) => tracing::warn!("desktop change events are off: {e}"),
            }
        }
    }

    fn forget(&mut self, window: u64) {
        self.cache.remove(&window);
        self.shared.forget(window);
        if self.cache.is_empty() {
            self.listener = None;
        }
    }

    fn forget_idle(&mut self) {
        let used = self.cache.iter().map(|(w, c)| (*w, c.used));
        for window in worker::idle(Instant::now(), used) {
            self.forget(window);
        }
    }

    fn snapshot(&mut self, window: WindowRef, fresh: bool) -> Result<DesktopTree, Error> {
        self.forget_idle();
        let mut read = self.try_snapshot(window, fresh);
        // An app that has just opened can need longer than one call may take for its first answer.
        // Only a window never read before is asked twice, so one that hangs later holds nobody up.
        if matches!(read, Err(Error::DesktopTimeout)) && !self.read_before.contains(&window.0) {
            read = self.try_snapshot(window, fresh);
        }
        if read.is_ok() {
            if self.read_before.len() >= MAX_READ_BEFORE {
                self.read_before.clear();
            }
            self.read_before.insert(window.0);
        } else {
            self.forget(window.0);
        }
        read
    }

    fn try_snapshot(&mut self, window: WindowRef, fresh: bool) -> Result<DesktopTree, Error> {
        let seq = self.shared.seq(window.0);
        // Not every app says when it changes, so a cached tree is trusted only for a moment.
        let cached = self
            .cache
            .get(&window.0)
            .is_some_and(|c| !fresh && c.tree.fresh(seq));
        if cached {
            let info = self.usable(window)?;
            if let Some(c) = self.cache.get_mut(&window.0) {
                c.used = Instant::now();
                return Ok(DesktopTree {
                    window: info,
                    root: c.tree.root.clone(),
                    truncated: c.tree.truncated,
                    seq,
                });
            }
        }
        let Target { info, frame } = self.target(window)?;
        let used = self.cache.iter().map(|(w, c)| (*w, c.used));
        if !self.cache.contains_key(&window.0)
            && let Some(oldest) = worker::crowded_out(used)
        {
            self.forget(oldest);
        }
        let read = match &frame {
            Some(frame) => {
                // Listen before reading, so nothing that changes meanwhile is missed.
                self.listen();
                self.shared.with_apps(|apps| {
                    apps.entry(window.0).or_default().insert(frame.bus.clone());
                });
                self.read(frame)?
            }
            None => nothing_said(&info),
        };
        self.shared.with_apps(|apps| {
            apps.entry(window.0)
                .or_default()
                .extend(read.elements.iter().map(|e| e.obj.bus.clone()));
        });
        let mut root = read.root;
        if root.name.is_empty() {
            root.name.clone_from(&info.title);
        }
        self.cache.insert(
            window.0,
            Cached {
                tree: Tree::new(root.clone(), read.truncated, read.elements, seq),
                used: Instant::now(),
            },
        );
        Ok(DesktopTree {
            window: info,
            root,
            truncated: read.truncated,
            seq,
        })
    }

    fn read(&mut self, frame: &Obj) -> Result<Read, Error> {
        let places = self.display == Display::X11;
        let bus = self.bus()?;
        match zbus::block_on(tree::read(bus, frame, places)) {
            Err(Error::DesktopElementGone) => Err(Error::DesktopWindowGone),
            read => read,
        }
    }

    fn act(&mut self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error> {
        self.usable(window)?;
        let done = self.act_inner(window, handle, action);
        // Whatever the app reports, what Noyce just did counts as a change.
        self.shared.bump(window.0);
        done
    }

    fn act_inner(&mut self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error> {
        match action {
            Action::ClickAt { x, y } => self.on_app(window, &[(*x, *y)])?.click_at(*x, *y),
            Action::Click {
                x,
                y,
                button,
                double,
                mods,
            } => self
                .on_app(window, &[(*x, *y)])?
                .click(*x, *y, *button, *double, *mods),
            Action::Hover { x, y } => self.on_app(window, &[(*x, *y)])?.hover(*x, *y),
            Action::Drag {
                x,
                y,
                to_x,
                to_y,
                mods,
            } => {
                let (from, to) = ((*x, *y), (*to_x, *to_y));
                self.on_app(window, &[from, to])?.drag(from, to, *mods)
            }
            Action::ScrollAt { x, y, dir } => {
                self.on_app(window, &[(*x, *y)])?.scroll_at(*x, *y, *dir)
            }
            Action::CloseWindow => {
                if self.display != Display::X11 {
                    return Err(NO_INPUT);
                }
                self.x()?.close_window(x_id(window)?)
            }
            Action::TypeText(text) => {
                self.in_front(window)?;
                self.may_type(window)?;
                self.with_keyboard(window)?.type_text(text)
            }
            Action::Key(chord) => {
                self.in_front(window)?;
                if !is_navigation_key(chord) {
                    self.may_type(window)?;
                }
                self.with_keyboard(window)?.press_key(chord)
            }
            own_way => {
                let cached = self.cache.get(&window.0).ok_or(Error::DesktopElementGone)?;
                let all = cached.tree.elements.clone();
                let el = all.get(handle as usize).ok_or(Error::DesktopElementGone)?;
                let bus = self.bus()?;
                if zbus::block_on(act::act(bus, &all, el, own_way))? {
                    return Ok(());
                }
                match (own_way, el.bounds) {
                    (Action::Scroll(dir), Some(at)) => {
                        let (x, y) = at.center();
                        self.in_front(window)?.wheel_at(x, y, *dir)
                    }
                    _ => Err(Error::DesktopNoPattern),
                }
            }
        }
    }

    /// The display, with the window in front, for real input. Never on a locked screen: the
    /// keys would go to whatever asks for the password there.
    fn in_front(&mut self, window: WindowRef) -> Result<&X, Error> {
        if self.display != Display::X11 {
            return Err(NO_INPUT);
        }
        match session::session() {
            DesktopSession::Available => {}
            DesktopSession::Locked => {
                return Err(Error::DesktopNoSession("The screen is locked."));
            }
            DesktopSession::Unavailable(why) => return Err(Error::DesktopNoSession(why)),
        }
        let id = x_id(window)?;
        let x = self.x()?;
        x.bring_to_front(id)?;
        Ok(x)
    }

    /// The display, once it is sure that keys sent now go to this window. Asked last, after the
    /// window was read: the window that was put in front may not have the keyboard, when a
    /// dialog of its own keeps it or another window took it meanwhile. The keys would land
    /// there, in something the agent was not shown.
    fn with_keyboard(&mut self, window: WindowRef) -> Result<&X, Error> {
        let id = x_id(window)?;
        let x = self.x()?;
        if x.has_keyboard(id) {
            Ok(x)
        } else {
            Err(KEYBOARD_ELSEWHERE)
        }
    }

    /// The display, with the window in front and on top at every point the mouse will act on.
    /// The mouse acts on whatever is there: it must be the app the person allowed.
    fn on_app(&mut self, window: WindowRef, points: &[(i32, i32)]) -> Result<&X, Error> {
        // Asked first: on Wayland the answer is that Noyce cannot use the mouse there, not that
        // the window is gone.
        let display = self.in_front(window)?;
        let id = x_id(window)?;
        if points
            .iter()
            .any(|(x, y)| !display.point_in_app(id, *x, *y))
        {
            return Err(Error::DesktopCovered);
        }
        Ok(display)
    }

    /// The second guard below the daemon's: nothing is ever typed into a secure field. The
    /// window is read anew for it, and not knowing where the keyboard is reads as "no".
    fn may_type(&mut self, window: WindowRef) -> Result<(), Error> {
        let tree = self.snapshot(window, true)?;
        typing_allowed(&tree.root, tree.truncated)
    }

    fn picture(
        &mut self,
        window: WindowRef,
        region: Option<Rect>,
    ) -> Result<(Picture, i32, i32), Error> {
        self.usable(window)?;
        if self.display != Display::X11 {
            return Err(capture::NO_PICTURE);
        }
        let id = x_id(window)?;
        capture::crop(self.x()?.picture(id)?, region)
    }
}

fn typing_allowed(root: &DesktopNode, truncated: bool) -> Result<(), Error> {
    let password = |n: &DesktopNode| n.states.password;
    if root.find(&|n| n.states.focused && password(n)).is_some() {
        return Err(Error::DesktopSecureFocus);
    }
    // The window itself may say it has the keyboard; that does not tell which field has.
    let known = root
        .children
        .iter()
        .any(|c| c.find(&|n| n.states.focused).is_some());
    // No control has the keyboard: then the keys go to the window, which is fine when all of it
    // was read and nothing in it is a secure field.
    let harmless = !truncated && !root.children.is_empty() && root.find(&password).is_none();
    if known || harmless {
        Ok(())
    } else {
        Err(FOCUS_UNKNOWN)
    }
}

/// A window whose app describes nothing: only that it is there.
fn nothing_said(info: &WindowInfo) -> Read {
    let mut root = DesktopNode::new(Role::Window, &info.title);
    root.states.focused = info.focused;
    root.bounds = Some(info.bounds);
    Read {
        root,
        truncated: false,
        elements: Vec::new(),
    }
}

fn described_window(app: &str, pid: u32, frame: Frame) -> (Obj, WindowInfo) {
    let process = x11::process(pid);
    let info = WindowInfo {
        window: WindowRef(ref_of(&frame.obj)),
        app: x11::app_id(&process, app),
        app_name: app.to_owned(),
        title: frame.title,
        pid,
        process_started: crate::process_start_time(pid).unwrap_or(0),
        focused: frame.active,
        elevated: process.foreign,
        // Wayland does not say where a window is.
        bounds: Rect::default(),
    };
    (frame.obj, info)
}

/// What the app behind a window of the display calls that window. Only apps of the same process
/// are asked, so another app that hangs delays nothing.
async fn frame_of(bus: &Bus, info: &WindowInfo) -> Result<Option<Obj>, Error> {
    let apps = bus.apps().await?;
    let pids = join_all(apps.iter().map(|app| bus.pid(&app.bus))).await;
    let mut frames = Vec::new();
    for (app, pid) in apps.iter().zip(pids) {
        // An app in a sandbox talks through a helper process, which cannot be told from the
        // helpers of other apps: the title alone has to be certain then.
        let proxied = || {
            pid.is_some_and(|pid| {
                std::fs::read_to_string(format!("/proc/{pid}/comm"))
                    .is_ok_and(|name| name.trim() == "xdg-dbus-proxy")
            })
        };
        if pid == Some(info.pid) {
            frames.extend(tree::frames(bus, app).await?);
        } else if proxied() {
            let titled = tree::frames(bus, app).await.unwrap_or_default();
            frames.extend(titled.into_iter().filter(|f| f.title == info.title));
        }
    }
    Ok(tree::same_window(&frames, &info.title, info.focused, info.bounds).map(|f| f.obj.clone()))
}

struct LinuxBackend {
    display: Display,
    calls: Calls<Worker>,
    shared: Arc<Shared>,
}

impl LinuxBackend {
    fn start(display: Display) -> Result<Self, Error> {
        let shared = Arc::new(Shared::default());
        let (calls, inbox) = Calls::new();
        let for_worker = shared.clone();
        std::thread::Builder::new()
            .name("noyce-desktop".into())
            .spawn(move || {
                let mut worker = Worker::new(display, for_worker);
                for job in inbox {
                    job(&mut worker);
                }
            })
            .map_err(Error::Io)?;
        Ok(Self {
            display,
            calls,
            shared,
        })
    }

    /// Runs `work` on the worker thread and waits for its answer.
    fn call<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Worker) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        self.calls.post(work)?.wait()
    }
}

impl DesktopBackend for LinuxBackend {
    fn windows(&self) -> Result<Vec<WindowInfo>, Error> {
        self.call(Worker::windows)
    }

    // What a snapshot takes as its window, without reading the controls.
    fn window(&self, window: WindowRef) -> Result<WindowInfo, Error> {
        self.call(move |worker| worker.usable(window))
    }

    fn snapshot(&self, window: WindowRef) -> Result<DesktopTree, Error> {
        self.call(move |worker| worker.snapshot(window, false))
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
        self.shared.changes.wait(window.0, after_seq, timeout)
    }

    fn capture(&self, window: WindowRef, region: Option<Rect>) -> Result<Picture, Error> {
        self.call(move |worker| Ok(worker.picture(window, region)?.0))
    }

    fn ocr(&self, window: WindowRef, region: Option<Rect>) -> Result<Vec<OcrLine>, Error> {
        // Reading the text takes seconds; the worker is free for other windows meanwhile.
        let (picture, left, top) = self.call(move |worker| worker.picture(window, region))?;
        capture::ocr(&picture, left, top)
    }

    fn bring_to_front(&self, window: WindowRef) -> Result<(), Error> {
        self.call(move |worker| {
            worker.usable(window)?;
            worker.in_front(window).map(|_| ())
        })
    }

    fn watch_input(&self, mode: InputWatch) -> Result<bool, Error> {
        input::watch(self.display, mode)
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
    static BACKEND: OnceLock<Arc<LinuxBackend>> = OnceLock::new();
    static STARTING: Mutex<()> = Mutex::new(());
    // Nothing that went wrong is remembered: the desktop may come up after the daemon.
    let _one = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(backend) = BACKEND.get() {
        return Ok(backend.clone());
    }
    let display = session::display().ok_or(Error::DesktopNoSession(
        "There is no desktop on this machine that a person can see.",
    ))?;
    let started = LinuxBackend::start(display)?;
    Ok(BACKEND.get_or_init(|| Arc::new(started)).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(password: bool, focused: bool) -> DesktopNode {
        let mut node = DesktopNode::new(Role::Edit, "field");
        node.states.password = password;
        node.states.focused = focused;
        node
    }

    fn window(children: Vec<DesktopNode>) -> DesktopNode {
        let mut root = DesktopNode::new(Role::Window, "app");
        root.children = children;
        root
    }

    #[test]
    fn nothing_is_typed_unless_the_keyboard_is_known_to_be_elsewhere() {
        let ok = |root: &DesktopNode, truncated| typing_allowed(root, truncated).is_ok();
        assert!(ok(&window(vec![field(false, true)]), false));
        assert!(!ok(&window(vec![field(true, true)]), false));
        assert!(!ok(
            &window(vec![field(true, true), field(false, true)]),
            false
        ));
        // No control has the keyboard.
        assert!(ok(&window(vec![field(false, false)]), false));
        assert!(!ok(&window(vec![field(true, false)]), false));
        assert!(!ok(&window(vec![field(false, false)]), true));
        // An app that says nothing about itself.
        let mut silent = window(Vec::new());
        silent.states.focused = true;
        assert!(!ok(&silent, false));
    }

    #[test]
    fn a_change_counts_for_the_windows_of_that_app_only() {
        let shared = Shared::default();
        assert_eq!((shared.seq(1), shared.seq(2)), (1, 1));
        shared.with_apps(|apps| apps.entry(1).or_default().insert(":1.5".into()));
        shared.bump_app(":1.5");
        assert_eq!((shared.seq(1), shared.seq(2)), (2, 1));
        shared.bump(2);
        assert_eq!(shared.seq(2), 2);
        shared.forget(1);
        shared.bump_app(":1.5");
        assert_eq!(shared.seq(1), 1);
    }
}
