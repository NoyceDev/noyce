//! The X11 display: which windows there are, putting one in front, its picture, and real key
//! presses and clicks (XTest) for what a control cannot do itself.

use std::time::{Duration, Instant};

use noyce_core::desktop::{
    AppId, KeyChord, Mods, MouseButton, Rect, ScrollDir, WindowInfo, WindowRef,
};
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::composite::{self, ConnectionExt as _};
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, ImageFormat,
    ImageOrder, InputFocus, KeyButMask, MapState, StackMode, Window,
};
use x11rb::protocol::xtest;
use x11rb::rust_connection::RustConnection;

use super::input::{self, Fake};
use crate::Error;
use crate::desktop::on_top::{Stacked, on_top_of};
use crate::desktop::{Picture, drag_path};

x11rb::atom_manager! {
    /// The names the display knows things by.
    pub(super) Atoms: AtomsCookie {
        UTF8_STRING,
        WM_STATE,
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST_STACKING,
        _NET_CLIENT_LIST,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_SUPPORTED,
        _NET_CLOSE_WINDOW,
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
    }
}

/// How long the app gets between two mouse events to take the first.
const MOUSE_GAP: Duration = Duration::from_millis(20);

/// Most windows looked at: a display has a few dozen.
const MAX_WINDOWS: u32 = 1_024;

pub(super) fn failed(call: &'static str) -> Error {
    Error::DesktopOs { call, code: 0 }
}

/// Programs that run other programs: their name says nothing about which app it is.
const RUNTIMES: &[&str] = &[
    "electron",
    "gjs",
    "gjs-console",
    "java",
    "mono",
    "node",
    "perl",
    "python",
    "ruby",
    "wine",
    "wine-preloader",
    "wine64",
    "wine64-preloader",
];

fn is_runtime(program: &str) -> bool {
    let base = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    RUNTIMES.contains(&program) || RUNTIMES.contains(&base)
}

/// What the system says about the process behind a window.
pub(super) struct Process {
    /// Its program file, without the folder.
    program: Option<String>,
    /// It belongs to somebody else, so Noyce has no business in it.
    pub(super) foreign: bool,
}

pub(super) fn process(pid: u32) -> Process {
    use std::os::unix::fs::MetadataExt as _;
    let owner = |path: &str| std::fs::metadata(path).ok().map(|m| m.uid());
    let (theirs, ours) = (owner(&format!("/proc/{pid}")), owner("/proc/self"));
    let program = std::fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|exe| {
            let name = exe.file_name()?.to_string_lossy().into_owned();
            // What the kernel adds once an update replaced the file.
            Some(name.trim_end_matches(" (deleted)").to_owned())
        });
    Process {
        program,
        // Not knowing whose it is reads as somebody else's. The administrator may use all.
        foreign: theirs.is_none() || (theirs != ours && ours != Some(0)),
    }
}

/// Which app it is: the program file, which a window cannot make up, or `named` (what the app
/// calls itself) when the program only runs others.
pub(super) fn app_id(process: &Process, named: &str) -> AppId {
    let program = process
        .program
        .as_deref()
        .map(str::to_lowercase)
        .filter(|p| named.is_empty() || !is_runtime(p));
    AppId(program.unwrap_or_else(|| named.to_lowercase()))
}

/// A window under a point: one step of the way from the screen down to the deepest one.
struct Hit {
    window: Window,
    /// The process behind it, 0 when unknown.
    pid: u32,
    /// The window manager marked it as an app window, not a frame around one.
    client: bool,
}

/// Whether a click goes to `target` or another window of its process. `path` is what lies at the
/// point, outermost first; `frame` is the window directly on the screen that holds `target`.
fn takes_click(path: &[Hit], target: Window, frame: Window, pid: u32) -> bool {
    if path.iter().any(|h| h.window == target) {
        return true;
    }
    let ours = |h: &Hit| pid != 0 && h.pid == pid;
    // Another app window decides for itself, whatever holds it.
    if let Some(app) = path.iter().find(|h| h.client) {
        return ours(app);
    }
    // No app window there: the title bar or border of the target, or a menu of its process.
    path.first().is_some_and(|top| top.window == frame) || path.iter().any(ours)
}

/// Whether `window` owns `other`: `other` is a dialog of it, or a dialog of one of its dialogs.
/// `owner_of` says which window a dialog belongs to.
fn owns(owner_of: impl Fn(Window) -> Option<Window>, window: Window, other: Window) -> bool {
    // Dialogs do not nest deeply, and windows that name each other must not be followed for ever.
    std::iter::successors(owner_of(other), |at| owner_of(*at))
        .take(8)
        .any(|owner| owner == window)
}

/// Asks until the answer is yes or the time is up.
fn waited(longest: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + longest;
    loop {
        if done() {
            return true;
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) struct X {
    pub(super) conn: RustConnection,
    pub(super) root: Window,
    pub(super) atoms: Atoms,
    /// The display server counts processes as this one does. In a container or under WSL it may
    /// not, and then its numbers mean nothing here.
    same_pids: bool,
}

impl X {
    pub(super) fn open() -> Result<Self, Error> {
        const CLOSED: Error =
            Error::DesktopNoSession("The desktop of this machine cannot be reached.");
        let (conn, screen) = x11rb::connect(None).map_err(|_| CLOSED)?;
        let root = conn.setup().roots.get(screen).ok_or(CLOSED)?.root;
        let atoms = Atoms::new(&conn)
            .ok()
            .and_then(|a| a.reply().ok())
            .ok_or(CLOSED)?;
        let mut x = Self {
            conn,
            root,
            atoms,
            same_pids: false,
        };
        let own = x.conn.setup().resource_id_base;
        x.same_pids = x.client_pid(own) == Some(std::process::id());
        Ok(x)
    }

    /// Whether the display still answers.
    pub(super) fn alive(&self) -> bool {
        self.conn
            .get_input_focus()
            .is_ok_and(|asked| asked.reply().is_ok())
    }

    fn numbers(&self, window: Window, property: u32) -> Vec<u32> {
        self.conn
            .get_property(false, window, property, AtomEnum::ANY, 0, MAX_WINDOWS)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    fn text(&self, window: Window, property: u32, kind: u32) -> Option<Vec<u8>> {
        let reply = self
            .conn
            .get_property(false, window, property, kind, 0, 1_024)
            .ok()?
            .reply()
            .ok()?;
        (!reply.value.is_empty()).then_some(reply.value)
    }

    fn title(&self, window: Window) -> String {
        if let Some(name) = self.text(window, self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING) {
            return String::from_utf8_lossy(&name).into_owned();
        }
        // The old property holds Latin-1, whose bytes are the characters' numbers.
        self.text(window, AtomEnum::WM_NAME.into(), AtomEnum::ANY.into())
            .map(|name| name.iter().map(|b| char::from(*b)).collect())
            .unwrap_or_default()
    }

    /// What the app calls itself: the second word of `WM_CLASS`.
    fn class(&self, window: Window) -> String {
        let raw = self
            .text(window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into())
            .unwrap_or_default();
        let mut words = raw.split(|b| *b == 0).filter(|w| !w.is_empty());
        let first = words.next();
        words
            .next()
            .or(first)
            .map(|w| w.iter().map(|b| char::from(*b)).collect())
            .unwrap_or_default()
    }

    /// The process that made something on the display, as the display server knows it.
    fn client_pid(&self, client: u32) -> Option<u32> {
        let spec = ClientIdSpec {
            client,
            mask: ClientIdMask::LOCAL_CLIENT_PID,
        };
        self.conn
            .res_query_client_ids(&[spec])
            .ok()?
            .reply()
            .ok()?
            .ids
            .first()?
            .value
            .first()
            .copied()
            .filter(|pid| *pid > 0 && *pid < u32::MAX)
    }

    /// The process behind a window. What the window itself says could be made up, so it counts
    /// only where the display server cannot tell.
    fn pid(&self, window: Window) -> u32 {
        self.same_pids
            .then(|| self.client_pid(window))
            .flatten()
            .or_else(|| {
                self.numbers(window, self.atoms._NET_WM_PID)
                    .first()
                    .copied()
            })
            .unwrap_or(0)
    }

    pub(super) fn bounds(&self, window: Window) -> Option<Rect> {
        let size = self.conn.get_geometry(window).ok()?.reply().ok()?;
        let at = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        Some(Rect {
            x: at.dst_x.into(),
            y: at.dst_y.into(),
            w: size.width.into(),
            h: size.height.into(),
        })
    }

    fn children(&self, window: Window) -> Vec<Window> {
        self.conn
            .query_tree(window)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map(|reply| reply.children)
            .unwrap_or_default()
    }

    /// The app windows a window manager looks after, front to back.
    fn managed(&self) -> Vec<Window> {
        for list in [
            self.atoms._NET_CLIENT_LIST_STACKING,
            self.atoms._NET_CLIENT_LIST,
        ] {
            let mut found = self.numbers(self.root, list);
            if !found.is_empty() {
                found.reverse();
                return found;
            }
        }
        // A window manager that keeps no list still marks each window it took on. It is the
        // window itself or one inside the frame put around it.
        let marked = |w: &Window| !self.numbers(*w, self.atoms.WM_STATE).is_empty();
        let mut found = Vec::new();
        for top in self.children(self.root).into_iter().rev() {
            if marked(&top) {
                found.push(top);
            } else {
                found.extend(self.children(top).into_iter().filter(marked));
            }
        }
        if !found.is_empty() {
            return found;
        }
        // No window manager at all: whatever is shown and has a title.
        let mut shown = self.children(self.root);
        shown.reverse();
        shown.retain(|w| self.viewable(*w));
        shown
    }

    fn viewable(&self, window: Window) -> bool {
        self.conn
            .get_window_attributes(window)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some_and(|a| a.map_state == MapState::VIEWABLE && !a.override_redirect)
    }

    /// Whether the keyboard goes to this window or one inside it.
    fn has_focus(&self, window: Window) -> bool {
        let Some(mut at) = self
            .conn
            .get_input_focus()
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map(|reply| reply.focus)
        else {
            return false;
        };
        // 0 and 1 are "nowhere" and "where the pointer is".
        while at > 1 && at != self.root {
            if at == window {
                return true;
            }
            let Some(tree) = self
                .conn
                .query_tree(at)
                .ok()
                .and_then(|asked| asked.reply().ok())
            else {
                return false;
            };
            at = tree.parent;
        }
        false
    }

    /// The window the window manager gives the keyboard to, when it says.
    fn active(&self) -> Option<Window> {
        self.numbers(self.root, self.atoms._NET_ACTIVE_WINDOW)
            .first()
            .copied()
            .filter(|active| *active != 0)
    }

    /// The window this one is a dialog of.
    fn owner(&self, window: Window) -> Option<Window> {
        self.numbers(window, AtomEnum::WM_TRANSIENT_FOR.into())
            .first()
            .copied()
    }

    fn in_front(&self, window: Window) -> bool {
        match self.active() {
            Some(active) => active == window,
            None => self.has_focus(window),
        }
    }

    /// Whether keys sent now go to this window: the window manager names it as the one in
    /// front, where it names one, and the display has the keyboard in it. A window manager
    /// says so a moment after it moved the keyboard, so this waits for that.
    pub(super) fn has_keyboard(&self, window: Window) -> bool {
        waited(Duration::from_millis(200), || {
            self.in_front(window) && self.has_focus(window)
        })
    }

    /// What Noyce knows about a window, or none when it is gone.
    pub(super) fn info(&self, window: Window) -> Option<WindowInfo> {
        let bounds = self.bounds(window)?;
        let pid = self.pid(window);
        let process = process(pid);
        let class = self.class(window);
        let app = app_id(&process, &class);
        Some(WindowInfo {
            window: WindowRef(window.into()),
            app_name: if class.is_empty() {
                app.0.clone()
            } else {
                class
            },
            app,
            title: self.title(window),
            pid,
            process_started: crate::process_start_time(pid).unwrap_or(0),
            focused: self.in_front(window),
            elevated: process.foreign,
            bounds,
        })
    }

    /// Every window a person can see and switch to, front to back.
    pub(super) fn windows(&self) -> Vec<WindowInfo> {
        let not_an_app = [
            self.atoms._NET_WM_WINDOW_TYPE_DESKTOP,
            self.atoms._NET_WM_WINDOW_TYPE_DOCK,
        ];
        self.managed()
            .into_iter()
            .filter(|w| {
                self.numbers(*w, self.atoms._NET_WM_WINDOW_TYPE)
                    .iter()
                    .all(|kind| !not_an_app.contains(kind))
            })
            .filter_map(|w| self.info(w))
            .filter(|info| !info.title.is_empty())
            .collect()
    }

    /// Puts the window in front and waits until it is. A dialog of its own that has the
    /// keyboard keeps it: ask [`X::has_keyboard`] before sending keys.
    pub(super) fn bring_to_front(&self, window: Window) -> Result<(), Error> {
        if self.in_front(window) && self.has_focus(window) {
            return Ok(());
        }
        // 2: asked for by a tool the person uses, which window managers allow.
        let ask = ClientMessageEvent::new(
            32,
            window,
            self.atoms._NET_ACTIVE_WINDOW,
            [2, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        let _ = self.conn.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ask,
        );
        let _ = self.conn.flush();
        if self.wait_front(window, Duration::from_millis(500)) {
            return Ok(());
        }
        // The window manager keeps the keyboard in a dialog of this window. Taking it away
        // would not help: the app hands its keys to the dialog all the same.
        if self
            .active()
            .is_some_and(|now| owns(|w| self.owner(w), window, now))
        {
            return Ok(());
        }
        // No window manager, or one that does not do this: take the focus directly.
        let up = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        let _ = self.conn.configure_window(window, &up);
        let focused = self
            .conn
            .set_input_focus(InputFocus::PARENT, window, x11rb::CURRENT_TIME)
            .is_ok_and(|asked| asked.check().is_ok());
        if focused && self.wait_front(window, Duration::from_millis(300)) {
            return Ok(());
        }
        Err(failed("_NET_ACTIVE_WINDOW"))
    }

    fn wait_front(&self, window: Window, longest: Duration) -> bool {
        waited(longest, || self.has_focus(window))
    }

    /// Sends one key, button or pointer event as if a device had.
    fn fake(&self, what: Fake, x: i16, y: i16) -> Result<(), Error> {
        input::own(what);
        let (kind, detail) = what.wire();
        xtest::fake_input(&self.conn, kind, detail, 0, self.root, x, y, 0)
            .map_err(|_| failed("XTestFakeInput"))?
            .check()
            .map_err(|_| failed("XTestFakeInput"))
    }

    fn place(x: i32, y: i32) -> Result<(i16, i16), Error> {
        match (i16::try_from(x), i16::try_from(y)) {
            (Ok(x), Ok(y)) => Ok((x, y)),
            _ => Err(failed("XTestFakeInput")),
        }
    }

    /// Whether a click at a screen point reaches `target` or another window of its process. The
    /// display server says what is there, by the same shapes it delivers the click by.
    pub(super) fn point_in_app(&self, target: Window, x: i32, y: i32) -> bool {
        let Ok((x, y)) = Self::place(x, y) else {
            return false;
        };
        let child_of = |window: Window| {
            self.conn
                .translate_coordinates(self.root, window, x, y)
                .ok()?
                .reply()
                .ok()
                .map(|reply| reply.child)
                .filter(|child| *child != x11rb::NONE)
        };
        let path: Vec<Hit> = std::iter::successors(child_of(self.root), |at| child_of(*at))
            .map(|window| Hit {
                window,
                pid: self.pid(window),
                client: !self.numbers(window, self.atoms.WM_STATE).is_empty(),
            })
            .collect();
        takes_click(&path, target, self.top_of(target), self.pid(target))
    }

    /// Moves the pointer there and gives the app a moment to take that.
    fn point(&self, x: i32, y: i32) -> Result<(), Error> {
        let (x, y) = Self::place(x, y)?;
        self.fake(Fake::Move, x, y)?;
        std::thread::sleep(MOUSE_GAP);
        Ok(())
    }

    fn press_button(&self, button: u8) -> Result<(), Error> {
        self.fake(Fake::ButtonDown(button), 0, 0)?;
        self.fake(Fake::ButtonUp(button), 0, 0)
    }

    /// Runs `work` with these keys held, and lets them go whatever it answers.
    fn holding(&self, mods: Mods, work: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
        let wanted: Vec<u32> = [
            (mods.ctrl, keysym::CONTROL),
            (mods.alt, keysym::ALT),
            (mods.shift, keysym::SHIFT),
            (mods.meta, keysym::SUPER),
        ]
        .into_iter()
        .filter_map(|(on, sym)| on.then_some(sym))
        .collect();
        if wanted.is_empty() {
            return work();
        }
        let keyboard = self.keyboard()?;
        let keys = wanted
            .into_iter()
            .map(|sym| keyboard.find(sym).map(|(key, _)| key))
            .collect::<Option<Vec<u8>>>()
            .ok_or(Error::DesktopNoPattern)?;
        let done = keys
            .iter()
            .try_for_each(|key| self.fake(Fake::KeyDown(*key), 0, 0))
            .and_then(|()| {
                std::thread::sleep(MOUSE_GAP);
                work()
            });
        // A key left down would change everything the person does next.
        keys.iter().rev().fold(done, |done, key| {
            let up = self.fake(Fake::KeyUp(*key), 0, 0);
            done.and(up)
        })
    }

    /// Clicks the left button at a point given in screen pixels.
    pub(super) fn click_at(&self, x: i32, y: i32) -> Result<(), Error> {
        self.click(x, y, MouseButton::Left, false, Mods::default())
    }

    /// Clicks a button at a point, once or twice, with keys held.
    pub(super) fn click(
        &self,
        x: i32,
        y: i32,
        button: MouseButton,
        double: bool,
        mods: Mods,
    ) -> Result<(), Error> {
        let button = match button {
            MouseButton::Left => 1,
            MouseButton::Middle => 2,
            MouseButton::Right => 3,
        };
        let _busy = input::pointer_in_use();
        self.point(x, y)?;
        self.holding(mods, || {
            self.press_button(button)?;
            if double {
                // Well inside the time apps count two clicks as one double click.
                std::thread::sleep(MOUSE_GAP * 3);
                self.press_button(button)?;
            }
            Ok(())
        })
    }

    /// Moves the pointer to a point, nothing pressed.
    pub(super) fn hover(&self, x: i32, y: i32) -> Result<(), Error> {
        let _busy = input::pointer_in_use();
        self.point(x, y)
    }

    /// Holds the left button from one point to another.
    pub(super) fn drag(&self, from: (i32, i32), to: (i32, i32), mods: Mods) -> Result<(), Error> {
        let _busy = input::pointer_in_use();
        self.point(from.0, from.1)?;
        self.holding(mods, || {
            self.fake(Fake::ButtonDown(1), 0, 0)?;
            std::thread::sleep(MOUSE_GAP);
            let moved = drag_path(from, to).try_for_each(|(x, y)| self.point(x, y));
            std::thread::sleep(MOUSE_GAP);
            // The button comes up even when a move failed.
            let released = self.fake(Fake::ButtonUp(1), 0, 0);
            moved.and(released)
        })
    }

    /// Turns the wheel three notches with the pointer at a point.
    pub(super) fn scroll_at(&self, x: i32, y: i32, dir: ScrollDir) -> Result<(), Error> {
        self.wheel(x, y, dir, 3)
    }

    /// Turns the wheel over a point, for a control that cannot scroll itself.
    pub(super) fn wheel_at(&self, x: i32, y: i32, dir: ScrollDir) -> Result<(), Error> {
        self.wheel(x, y, dir, 5)
    }

    fn wheel(&self, x: i32, y: i32, dir: ScrollDir, notches: usize) -> Result<(), Error> {
        let button = match dir {
            ScrollDir::Up => 4,
            ScrollDir::Down => 5,
            ScrollDir::Left => 6,
            ScrollDir::Right => 7,
        };
        let _busy = input::pointer_in_use();
        self.point(x, y)?;
        (0..notches).try_for_each(|_| self.press_button(button))
    }

    /// Asks the window to close, as its close button would. The app may still ask about unsaved
    /// work.
    pub(super) fn close_window(&self, window: Window) -> Result<(), Error> {
        let managed = self
            .numbers(self.root, self.atoms._NET_SUPPORTED)
            .contains(&self.atoms._NET_CLOSE_WINDOW);
        let (to, mask, kind, data) = if managed {
            // 2: asked for by a tool the person uses.
            (
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                self.atoms._NET_CLOSE_WINDOW,
                [x11rb::CURRENT_TIME, 2, 0, 0, 0],
            )
        } else if self
            .numbers(window, self.atoms.WM_PROTOCOLS)
            .contains(&self.atoms.WM_DELETE_WINDOW)
        {
            // No window manager that does it: ask the app itself.
            (
                window,
                EventMask::NO_EVENT,
                self.atoms.WM_PROTOCOLS,
                [self.atoms.WM_DELETE_WINDOW, x11rb::CURRENT_TIME, 0, 0, 0],
            )
        } else {
            return Err(Error::DesktopNoPattern);
        };
        let ask = ClientMessageEvent::new(32, window, kind, data);
        self.conn
            .send_event(false, to, mask, ask)
            .map_err(|_| failed("SendEvent"))?
            .check()
            .map_err(|_| failed("SendEvent"))
    }

    fn press(&self, key: u8, shift: Option<u8>) -> Result<(), Error> {
        if let Some(shift) = shift {
            self.fake(Fake::KeyDown(shift), 0, 0)?;
        }
        let pressed = self
            .fake(Fake::KeyDown(key), 0, 0)
            .and_then(|()| self.fake(Fake::KeyUp(key), 0, 0));
        // Let go of Shift even when the key failed, or it stays down.
        if let Some(shift) = shift {
            self.fake(Fake::KeyUp(shift), 0, 0)?;
        }
        pressed
    }

    fn keyboard(&self) -> Result<Keyboard, Error> {
        let setup = self.conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = self
            .conn
            .get_keyboard_mapping(first, last - first + 1)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .ok_or(failed("GetKeyboardMapping"))?;
        let mods = self
            .conn
            .query_pointer(self.root)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map_or(KeyButMask::default(), |reply| reply.mask);
        Ok(Keyboard {
            first,
            per_key: map.keysyms_per_keycode.max(1),
            keysyms: map.keysyms,
            caps: u16::from(mods) & u16::from(KeyButMask::LOCK) != 0,
            // Bits 13 and 14: which of several layouts is on.
            other_layout: u16::from(mods) >> 13 & 3 != 0,
        })
    }

    fn map_key(&self, key: u8, per_key: u8, keysym: u32) -> Result<(), Error> {
        self.conn
            .change_keyboard_mapping(1, key, per_key, &vec![keysym; per_key.into()])
            .map_err(|_| failed("ChangeKeyboardMapping"))?
            .check()
            .map_err(|_| failed("ChangeKeyboardMapping"))
    }

    /// Types text as the keyboard would, any script. A character this keyboard lacks is put on
    /// a key nobody uses for as long as it is needed.
    pub(super) fn type_text(&self, text: &str) -> Result<(), Error> {
        let keyboard = self.keyboard()?;
        let shift = keyboard.find(keysym::SHIFT).map(|(key, _)| key);
        let spare = keyboard.spare();
        let wanted: Vec<u32> = text
            .chars()
            .filter(|c| *c != '\r' && *c != '\0')
            .map(keysym::of)
            .collect();
        let mut rest = wanted.as_slice();
        while !rest.is_empty() {
            let mut lent: Vec<(u32, u8)> = Vec::new();
            let mut steps = Vec::new();
            for sym in rest {
                let own = keyboard.find(*sym).filter(|(_, shifted)| {
                    !keyboard.other_layout && (!shifted || shift.is_some())
                        || keysym::is_control(*sym)
                });
                let step = match own {
                    Some((key, shifted)) => {
                        let turned = keyboard.caps && keysym::is_letter(*sym);
                        (key, (shifted != turned).then_some(shift).flatten())
                    }
                    None => match lent.iter().find(|(s, _)| s == sym) {
                        Some((_, key)) => (*key, None),
                        None => match spare.get(lent.len()) {
                            Some(key) => {
                                lent.push((*sym, *key));
                                (*key, None)
                            }
                            // The spare keys are used up: type this much, then lend them anew.
                            None if !lent.is_empty() => break,
                            None => return Err(Error::DesktopNoPattern),
                        },
                    },
                };
                steps.push(step);
            }
            rest = &rest[steps.len()..];
            let typed = self.type_steps(&keyboard, &lent, &steps);
            if !lent.is_empty() {
                // Apps look keys up when they get to them, so the keys go back a moment later.
                std::thread::sleep(Duration::from_millis(250));
                for (_, key) in &lent {
                    let _ = self.map_key(*key, keyboard.per_key, 0);
                }
            }
            typed?;
        }
        Ok(())
    }

    fn type_steps(
        &self,
        keyboard: &Keyboard,
        lent: &[(u32, u8)],
        steps: &[(u8, Option<u8>)],
    ) -> Result<(), Error> {
        for (sym, key) in lent {
            self.map_key(*key, keyboard.per_key, *sym)?;
        }
        if !lent.is_empty() {
            std::thread::sleep(Duration::from_millis(50));
        }
        for (i, (key, shift)) in steps.iter().enumerate() {
            self.press(*key, *shift)?;
            // Apps drop keys from one very large burst.
            if i % 32 == 31 {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        Ok(())
    }

    /// Presses a key or a chord.
    pub(super) fn press_key(&self, chord: &KeyChord) -> Result<(), Error> {
        let keyboard = self.keyboard()?;
        let bare = !(chord.ctrl || chord.alt || chord.shift || chord.meta);
        let wanted = match keysym::named(&chord.key) {
            Some(sym) => sym,
            None if bare => return self.type_text(&chord.key),
            None => keysym::of(chord.key.chars().next().unwrap_or(' ')),
        };
        let (key, shifted) = keyboard
            .chord_key(chord, wanted)
            .ok_or(Error::DesktopNoPattern)?;
        let mut held = Vec::new();
        for (on, sym) in [
            (chord.ctrl, keysym::CONTROL),
            (chord.alt, keysym::ALT),
            (chord.shift || shifted, keysym::SHIFT),
            (chord.meta, keysym::SUPER),
        ] {
            if on {
                held.push(keyboard.find(sym).ok_or(Error::DesktopNoPattern)?.0);
            }
        }
        let mut result = Ok(());
        for key in &held {
            result = result.and_then(|()| self.fake(Fake::KeyDown(*key), 0, 0));
        }
        result = result.and_then(|()| self.press(key, None));
        // Every modifier is let go, whatever failed before.
        for key in held.iter().rev() {
            let up = self.fake(Fake::KeyUp(*key), 0, 0);
            result = result.and(up);
        }
        result
    }

    /// The window's pixels, also where another window covers it, with what its app shows on top
    /// of it (an open menu, a list, a dialog of it) drawn in: the picture is what the person
    /// sees of the app, and nothing of another app.
    pub(super) fn picture(&self, window: Window) -> Result<Picture, Error> {
        if !self.viewable(window) {
            return Err(Error::DesktopNoSession(
                "The window is minimized, so there is nothing to take a picture of.",
            ));
        }
        let mut picture = self.own_picture(window, true)?;
        if let Some(base) = self.bounds(window) {
            for over in self.on_top_of(window) {
                // One that cannot be drawn is left out; the window itself is still worth having.
                // A popup is never made to keep its pixels: that takes the mouse from an open menu.
                if let Ok(drawn) = self.own_picture(over.id as Window, over.listed) {
                    let (left, top) = (over.bounds.x - base.x, over.bounds.y - base.y);
                    super::capture::paste(&mut picture, &drawn, left, top);
                }
            }
        }
        for px in picture.rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        Ok(picture)
    }

    /// What the app shows on top of `window`, back to front. A window the window manager looks
    /// after is `listed` and sits inside the frame put around it; a popup is itself on the screen.
    fn on_top_of(&self, window: Window) -> Vec<Stacked> {
        let frames: Vec<(Window, Window)> = self
            .managed()
            .into_iter()
            .map(|w| (self.top_of(w), w))
            .collect();
        let mut stack = Vec::new();
        // The display lists what is on the screen from the back to the front.
        for top in self.children(self.root).into_iter().rev() {
            let Some(shown) = self
                .conn
                .get_window_attributes(top)
                .ok()
                .and_then(|asked| asked.reply().ok())
            else {
                continue;
            };
            let inside = frames.iter().find(|(frame, _)| *frame == top).map(|f| f.1);
            let Some(id) = inside.or(shown.override_redirect.then_some(top)) else {
                continue;
            };
            let mut one = Stacked {
                id: id.into(),
                listed: inside.is_some(),
                ..Stacked::default()
            };
            if shown.map_state == MapState::VIEWABLE
                && let Some(bounds) = self.bounds(id)
            {
                one.shown = true;
                one.bounds = bounds;
                one.pid = self.pid(id);
                one.owner = self.owner(id).map(u64::from);
            }
            stack.push(one);
        }
        on_top_of(&stack, window.into())
    }

    /// One window's own pixels. Without a compositor the display keeps them only when asked
    /// to, for a moment, if `keep` allows that.
    fn own_picture(&self, window: Window, keep: bool) -> Result<Picture, Error> {
        let known = self
            .conn
            .extension_information(composite::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some();
        // The version has to be asked before anything else.
        let ready = known
            && self
                .conn
                .composite_query_version(0, 4)
                .is_ok_and(|asked| asked.reply().is_ok());
        if !ready {
            return Err(Error::DesktopPermission(
                "This display cannot give a picture of one window.",
            ));
        }
        // Reading the screen would show whatever lies over the window, which nobody allowed. A
        // compositor keeps each top window's own pixels; without one, they are kept for a moment.
        let top = self.top_of(window);
        match self.kept_pixels(top) {
            Some(pixmap) => self.part(window, top, pixmap),
            None if keep => self.keep_and_read(window, top),
            None => Err(failed("NameWindowPixmap")),
        }
    }

    /// The window directly on the screen that holds this one: the frame around it, or itself.
    fn top_of(&self, window: Window) -> Window {
        let mut at = window;
        while let Some(tree) = self
            .conn
            .query_tree(at)
            .ok()
            .and_then(|asked| asked.reply().ok())
        {
            if tree.parent == self.root || tree.parent == 0 {
                break;
            }
            at = tree.parent;
        }
        at
    }

    fn kept_pixels(&self, top: Window) -> Option<u32> {
        let pixmap = self.conn.generate_id().ok()?;
        self.conn
            .composite_name_window_pixmap(top, pixmap)
            .is_ok_and(|asked| asked.check().is_ok())
            .then_some(pixmap)
    }

    fn keep_and_read(&self, window: Window, top: Window) -> Result<Picture, Error> {
        let kept = self
            .conn
            .composite_redirect_window(top, composite::Redirect::AUTOMATIC)
            .is_ok_and(|asked| asked.check().is_ok());
        if !kept {
            return Err(failed("RedirectWindow"));
        }
        // The app draws the part that was covered again.
        std::thread::sleep(Duration::from_millis(150));
        let picture = match self.kept_pixels(top) {
            Some(pixmap) => self.part(window, top, pixmap),
            None => Err(failed("NameWindowPixmap")),
        };
        let _ = self
            .conn
            .composite_unredirect_window(top, composite::Redirect::AUTOMATIC);
        let _ = self.conn.flush();
        picture
    }

    /// The window's part of the pixels of its top window.
    fn part(&self, window: Window, top: Window, pixmap: u32) -> Result<Picture, Error> {
        let place = || {
            let size = self.conn.get_geometry(window).ok()?.reply().ok()?;
            let border = self.conn.get_geometry(top).ok()?.reply().ok()?.border_width;
            let at = self
                .conn
                .translate_coordinates(window, top, 0, 0)
                .ok()?
                .reply()
                .ok()?;
            Some(Rect {
                x: i32::from(at.dst_x) + i32::from(border),
                y: i32::from(at.dst_y) + i32::from(border),
                w: size.width.into(),
                h: size.height.into(),
            })
        };
        let picture = place()
            .ok_or(Error::DesktopWindowGone)
            .and_then(|at| Ok(super::capture::crop(self.pixels(pixmap)?, Some(at))?.0));
        let _ = self.conn.free_pixmap(pixmap);
        let _ = self.conn.flush();
        picture
    }

    fn pixels(&self, pixmap: u32) -> Result<Picture, Error> {
        let size = self
            .conn
            .get_geometry(pixmap)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .ok_or(Error::DesktopWindowGone)?;
        let (width, height) = (size.width, size.height);
        let image = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, pixmap, 0, 0, width, height, u32::MAX)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .ok_or(failed("GetImage"))?;
        let setup = self.conn.setup();
        let wide = setup
            .pixmap_formats
            .iter()
            .any(|f| f.depth == image.depth && f.bits_per_pixel == 32);
        let (width, height) = (u32::from(width), u32::from(height));
        if !wide
            || !matches!(image.depth, 24 | 32)
            || setup.image_byte_order != ImageOrder::LSB_FIRST
            || image.data.len() != width as usize * height as usize * 4
        {
            return Err(failed("GetImage (unknown pixels)"));
        }
        // Only a window of 32 bits says how solid each pixel is; the last byte of others is
        // nothing.
        let solid = image.depth != 32;
        let mut rgba = image.data;
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            if solid {
                px[3] = 255;
            }
        }
        Ok(Picture {
            rgba,
            width,
            height,
        })
    }
}

/// The keyboard as it is set up now.
struct Keyboard {
    first: u8,
    per_key: u8,
    keysyms: Vec<u32>,
    caps: bool,
    other_layout: bool,
}

impl Keyboard {
    fn keys(&self) -> impl Iterator<Item = (u8, &[u32])> {
        (self.first..=u8::MAX).zip(self.keysyms.chunks(self.per_key.into()))
    }

    /// The key for a symbol, and whether Shift goes with it.
    fn find(&self, sym: u32) -> Option<(u8, bool)> {
        [0, 1].into_iter().find_map(|column| {
            self.keys()
                .find(|(_, syms)| syms.get(column) == Some(&sym))
                .map(|(key, _)| (key, column == 1))
        })
    }

    /// Keys that mean nothing.
    fn spare(&self) -> Vec<u8> {
        self.keys()
            .filter(|(_, syms)| syms.iter().all(|s| *s == 0))
            .map(|(key, _)| key)
            .collect()
    }

    /// The key a chord ends in (`wanted` is its symbol), and whether Shift goes with it. A
    /// shortcut goes by the key, not by what the layout prints on it: where this layout has no
    /// key for a Latin letter or a digit (Russian alone), Ctrl+S is the key S has on a US
    /// keyboard, as it is for a person. Text that is typed never comes here.
    fn chord_key(&self, chord: &KeyChord, wanted: u32) -> Option<(u8, bool)> {
        self.find(wanted).or_else(|| {
            let mut chars = chord.key.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                return None;
            };
            let shortcut = chord.ctrl || chord.alt || chord.meta;
            let key = us_key(c).filter(|_| shortcut)?;
            // A keyboard without that key would press nothing.
            self.keys()
                .any(|(known, syms)| known == key && syms.iter().any(|s| *s != 0))
                .then_some((key, false))
        })
    }
}

/// The key a Latin letter or a digit has on a US keyboard. A key has the same number on every
/// Linux display, whatever the layout prints on it: the kernel's number for it plus 8.
fn us_key(c: char) -> Option<u8> {
    // The rows of the keyboard, left to right, and the kernel's number of the first key of each.
    const ROWS: [(&str, u8); 4] = [
        ("1234567890", 2),
        ("qwertyuiop", 16),
        ("asdfghjkl", 30),
        ("zxcvbnm", 44),
    ];
    let c = c.to_ascii_lowercase();
    ROWS.iter().find_map(|(row, first)| {
        let at = u8::try_from(row.find(c)?).ok()?;
        Some(first + at + 8)
    })
}

/// Numbers of the keys' meanings (`keysymdef.h`).
pub(super) mod keysym {
    pub(super) const SHIFT: u32 = 0xffe1;
    pub(super) const CONTROL: u32 = 0xffe3;
    pub(super) const ALT: u32 = 0xffe9;
    pub(super) const SUPER: u32 = 0xffeb;
    pub(in super::super) const ESCAPE: u32 = 0xff1b;
    const RETURN: u32 = 0xff0d;
    const TAB: u32 = 0xff09;

    /// The symbol of a character.
    pub(super) fn of(c: char) -> u32 {
        match c {
            '\n' => RETURN,
            '\t' => TAB,
            ' '..='~' | '\u{a0}'..='\u{ff}' => c.into(),
            _ => 0x0100_0000 | u32::from(c),
        }
    }

    /// Enter and Tab are the same key in every layout.
    pub(super) fn is_control(sym: u32) -> bool {
        matches!(sym, RETURN | TAB)
    }

    pub(super) fn is_letter(sym: u32) -> bool {
        char::from_u32(sym).is_some_and(char::is_alphabetic)
    }

    /// The symbol of a key named in a chord.
    pub(super) fn named(name: &str) -> Option<u32> {
        Some(match name {
            "enter" => RETURN,
            "tab" => TAB,
            "escape" => ESCAPE,
            "space" => 0x20,
            "backspace" => 0xff08,
            "delete" => 0xffff,
            "insert" => 0xff63,
            "home" => 0xff50,
            "left" => 0xff51,
            "up" => 0xff52,
            "right" => 0xff53,
            "down" => 0xff54,
            "pageup" => 0xff55,
            "pagedown" => 0xff56,
            "end" => 0xff57,
            f => {
                let n: u32 = f.strip_prefix('f')?.parse().ok()?;
                (1..=12).contains(&n).then_some(0xffbe + n - 1)?
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_their_symbols() {
        assert_eq!(keysym::named("enter"), Some(0xff0d));
        assert_eq!(keysym::named("f1"), Some(0xffbe));
        assert_eq!(keysym::named("f12"), Some(0xffc9));
        for name in noyce_core::desktop::KEY_NAMES {
            assert!(keysym::named(name).is_some(), "{name}");
        }
        for other in ["f13", "f", "a"] {
            assert_eq!(keysym::named(other), None);
        }
        assert_eq!(keysym::of('a'), 0x61);
        assert_eq!(keysym::of('ü'), 0xfc);
        assert_eq!(keysym::of('я'), 0x0100_044f);
        assert_eq!(keysym::of('\n'), 0xff0d);
    }

    #[test]
    fn keys_are_found_with_and_without_shift() {
        // Keys 8 to 11: nothing, a/A, 1/!, Shift.
        let keyboard = Keyboard {
            first: 8,
            per_key: 2,
            keysyms: vec![0, 0, 0x61, 0x41, 0x31, 0x21, keysym::SHIFT, 0],
            caps: false,
            other_layout: false,
        };
        assert_eq!(keyboard.find(0x61), Some((9, false)));
        assert_eq!(keyboard.find(0x41), Some((9, true)));
        assert_eq!(keyboard.find(0x21), Some((10, true)));
        assert_eq!(keyboard.find(0xfc), None);
        assert_eq!(keyboard.spare(), [8]);
    }

    /// A keyboard of keys 8 to 255 with these keys on it: number, symbol, symbol with Shift.
    fn layout(keys: &[(u8, u32, u32)]) -> Keyboard {
        let mut keysyms = vec![0; 2 * 248];
        for (key, plain, shifted) in keys {
            let at = usize::from(key - 8) * 2;
            keysyms[at] = *plain;
            keysyms[at + 1] = *shifted;
        }
        Keyboard {
            first: 8,
            per_key: 2,
            keysyms,
            caps: false,
            other_layout: false,
        }
    }

    fn chord(mods: &str, key: &str) -> KeyChord {
        KeyChord {
            ctrl: mods.contains('c'),
            alt: mods.contains('a'),
            shift: mods.contains('s'),
            meta: mods.contains('m'),
            key: key.to_owned(),
        }
    }

    #[test]
    fn letters_and_digits_have_their_us_keys() {
        // The numbers `xev` shows on any Linux display.
        for (c, key) in [
            ('1', 10),
            ('0', 19),
            ('q', 24),
            ('p', 33),
            ('a', 38),
            ('s', 39),
            ('l', 46),
            ('z', 52),
            ('c', 54),
            ('v', 55),
            ('m', 58),
            ('S', 39),
        ] {
            assert_eq!(us_key(c), Some(key), "{c}");
        }
        let all: std::collections::HashSet<u8> =
            ('a'..='z').chain('0'..='9').filter_map(us_key).collect();
        assert_eq!(all.len(), 36);
        for other in ['-', ' ', 'ы', 'ß', '\n'] {
            assert_eq!(us_key(other), None, "{other:?}");
        }
    }

    #[test]
    fn a_shortcut_goes_by_the_key_where_the_layout_has_no_latin_letters() {
        // Russian alone: the keys of 1, A and S print 1, ф and ы.
        let russian = layout(&[
            (10, 0x31, 0x21),
            (38, keysym::of('ф'), keysym::of('Ф')),
            (39, keysym::of('ы'), keysym::of('Ы')),
            (50, keysym::SHIFT, 0),
        ]);
        let key = |mods, key: &str| {
            let wanted = keysym::of(key.chars().next().unwrap_or(' '));
            russian.chord_key(&chord(mods, key), wanted)
        };
        assert_eq!(key("c", "s"), Some((39, false)));
        assert_eq!(key("cs", "S"), Some((39, false)));
        assert_eq!(key("a", "a"), Some((38, false)));
        assert_eq!(key("m", "a"), Some((38, false)));
        // What the layout has is found on it.
        assert_eq!(key("c", "1"), Some((10, false)));
        assert_eq!(key("c", "ы"), Some((39, false)));
        assert_eq!(key("c", "!"), Some((10, true)));
        // Shift alone makes a capital letter, which is text: not a shortcut.
        assert_eq!(key("s", "s"), None);
        assert_eq!(key("", "s"), None);
        // No key of this keyboard, and no letter or digit.
        assert_eq!(key("c", "z"), None);
        assert_eq!(key("c", "-"), None);
        assert_eq!(key("c", "ю"), None);

        // A layout that has the letter keeps its own key for it: S is where O is on Dvorak.
        let dvorak = layout(&[(47, 0x73, 0x53), (39, 0x6f, 0x4f)]);
        assert_eq!(dvorak.chord_key(&chord("c", "s"), 0x73), Some((47, false)));
        // A named key is never taken for its first letter.
        assert_eq!(russian.chord_key(&chord("c", "enter"), 0xff0d), None);
    }

    #[test]
    fn a_dialog_belongs_to_the_window_it_is_over() {
        // 2 is a dialog of 1, 3 a dialog of 2; 5 and 6 name each other.
        let owner_of = |w: Window| match w {
            2 => Some(1),
            3 => Some(2),
            5 => Some(6),
            6 => Some(5),
            _ => None,
        };
        assert!(owns(owner_of, 1, 2));
        assert!(owns(owner_of, 1, 3));
        assert!(owns(owner_of, 2, 3));
        // Not the other way round, not itself, not a window of its own.
        assert!(!owns(owner_of, 2, 1));
        assert!(!owns(owner_of, 1, 1));
        assert!(!owns(owner_of, 1, 4));
        assert!(!owns(owner_of, 1, 5));
    }

    #[test]
    fn the_program_file_names_the_app_unless_it_runs_others() {
        let by = |program: Option<&str>, named: &str| {
            let process = Process {
                program: program.map(str::to_owned),
                foreign: false,
            };
            app_id(&process, named).0
        };
        // A window cannot pass itself off as another app.
        assert_eq!(by(Some("KeePassXC"), "Calculator"), "keepassxc");
        assert_eq!(by(Some("python3.12"), "Terminator"), "terminator");
        assert_eq!(by(Some("electron28"), "Code"), "code");
        assert_eq!(by(Some("python3"), ""), "python3");
        assert_eq!(by(None, "XTerm"), "xterm");
    }

    #[test]
    fn a_click_goes_only_to_the_app() {
        let hit = |window, pid, client| Hit {
            window,
            pid,
            client,
        };
        // Window 20 of process 7, inside frame 10 of the window manager (process 3).
        let ok = |path: &[Hit]| takes_click(path, 20, 10, 7);
        assert!(ok(&[
            hit(10, 3, false),
            hit(20, 7, true),
            hit(21, 7, false)
        ]));
        // Its title bar or border.
        assert!(ok(&[hit(10, 3, false)]));
        // Its own menu, and another of its windows inside a frame.
        assert!(ok(&[hit(30, 7, false)]));
        assert!(ok(&[hit(11, 3, false), hit(22, 7, true)]));
        // Another app, a panel, the bare screen.
        assert!(!ok(&[hit(11, 3, false), hit(40, 9, true)]));
        assert!(!ok(&[hit(50, 9, false)]));
        assert!(!ok(&[]));
        // A window manager that holds every app in one window of its own.
        assert!(!ok(&[hit(10, 3, false), hit(40, 9, true)]));
        // Processes nobody can name are not the same one.
        assert!(!takes_click(&[hit(50, 0, false)], 20, 10, 0));
    }

    #[test]
    fn a_process_of_somebody_else_is_foreign() {
        assert!(!process(std::process::id()).foreign);
        assert!(process(0).foreign);
        assert!(process(std::process::id()).program.is_some());
    }
}
