//! The person's own mouse and keyboard while an agent has the screen: noticed, or held back.
//!
//! On X11 every real device is a part ("slave") of the one pointer and the one keyboard apps
//! see, and so is the device Noyce's own input comes from (XTest). To hold the person back,
//! Noyce takes the real devices for itself and leaves its own alone: apps then hear only from
//! Noyce, whatever they or the window manager do. The display server gives the devices back by
//! itself when this process ends. Nothing is looked at but "was it the person", "was it Esc"
//! and "where was the click"; no key is recorded.
//!
//! Wayland lets no program do this. GNOME says when the person was last active, which is enough
//! to pause; other desktops say nothing.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use noyce_core::desktop::Rect;
use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xinput::{self, ConnectionExt as _, DeviceType, GrabOwner, XIEventMask};
use x11rb::protocol::xproto::{ConnectionExt as _, GrabMode, GrabStatus};
use x11rb::protocol::xtest;

use super::session::Display;
use super::x11::{X, failed, keysym};
use crate::Error;
use crate::desktop::{INPUT_LOCK_SECS, InputSeq, InputWatch};

static USER: AtomicU64 = AtomicU64::new(0);
static STOP: AtomicU64 = AtomicU64::new(0);

/// One event Noyce makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fake {
    KeyDown(u8),
    KeyUp(u8),
    ButtonDown(u8),
    ButtonUp(u8),
    Move,
}

impl Fake {
    /// The event number and detail of the X protocol.
    pub(super) fn wire(self) -> (u8, u8) {
        match self {
            Self::KeyDown(key) => (2, key),
            Self::KeyUp(key) => (3, key),
            Self::ButtonDown(button) => (4, button),
            Self::ButtonUp(button) => (5, button),
            Self::Move => (6, 0),
        }
    }
}

/// What Noyce sent and has not seen come back. Other programs use XTest too (a remote desktop
/// passes a person's input on with it), so only what is on this list is Noyce's.
struct Sent(VecDeque<(Fake, Instant)>);

/// The display reports an event within moments, or never (a move to where the pointer is).
const SENT_FOR: Duration = Duration::from_secs(2);

impl Sent {
    fn add(&mut self, what: Fake, now: Instant) {
        // Letting go is not watched for, and moves come back as one.
        if matches!(what, Fake::KeyUp(_) | Fake::ButtonUp(_)) {
            return;
        }
        self.forget_old(now);
        self.0.push_back((what, now));
    }

    fn take(&mut self, what: Fake, now: Instant) -> bool {
        self.forget_old(now);
        match self.0.iter().position(|(sent, _)| *sent == what) {
            Some(at) => {
                self.0.remove(at);
                true
            }
            None => false,
        }
    }

    fn forget_old(&mut self, now: Instant) {
        while self
            .0
            .front()
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) > SENT_FOR)
        {
            self.0.pop_front();
        }
    }
}

static SENT: Mutex<Sent> = Mutex::new(Sent(VecDeque::new()));

/// Notes an event Noyce is about to send. Without a watcher nobody would take it off again.
pub(super) fn own(what: Fake) {
    if watching() {
        SENT.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .add(what, Instant::now());
    }
}

fn is_own(what: Fake) -> bool {
    SENT.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take(what, Instant::now())
}

/// How many of Noyce's own clicks are under way.
static POINTER: AtomicU32 = AtomicU32::new(0);

/// While this lives, the person's pointer does not move Noyce's away from what it clicks.
pub(super) struct PointerInUse;

pub(super) fn pointer_in_use() -> PointerInUse {
    POINTER.fetch_add(1, Ordering::SeqCst);
    PointerInUse
}

impl Drop for PointerInUse {
    fn drop(&mut self) {
        POINTER.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One thing the person's mouse or keyboard did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    /// A key went down. Only "is it Esc" is kept.
    KeyDown { esc: bool },
    /// A mouse button went down, or the wheel turned, at this point of the screen.
    Press { x: i32, y: i32 },
    /// The pointer moved.
    Move,
}

/// What an event means for a running agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// The person did something.
    User,
    /// The person pressed Esc or clicked the Stop bar.
    Stop,
}

/// Sorts an event of the person: what it means, and whether apps may still have it while the
/// lock is on.
fn classify(stop_area: Option<Rect>, event: Event) -> (Effect, bool) {
    match event {
        Event::KeyDown { esc: true } => (Effect::Stop, false),
        Event::KeyDown { esc: false } => (Effect::User, false),
        // A click on the Stop bar stops here, whatever becomes of the click in the bar itself.
        Event::Press { x, y } if stop_area.is_some_and(|a| a.contains(x, y)) => {
            (Effect::Stop, true)
        }
        Event::Press { .. } => (Effect::User, false),
        Event::Move => (Effect::User, true),
    }
}

fn count(effect: Effect) {
    USER.fetch_add(1, Ordering::Relaxed);
    if effect == Effect::Stop {
        STOP.fetch_add(1, Ordering::Relaxed);
    }
}

type Ask = (InputWatch, mpsc::Sender<bool>);

struct Watcher {
    asks: mpsc::Sender<Ask>,
    /// Wakes an X11 watcher, which sleeps on the display's socket.
    bell: Option<UnixStream>,
    thread: JoinHandle<()>,
}

static WATCHER: Mutex<Option<Watcher>> = Mutex::new(None);
static WATCHING: AtomicU32 = AtomicU32::new(0);

fn watching() -> bool {
    WATCHING.load(Ordering::SeqCst) != 0
}

/// Starts, changes or stops the watch, and says whether the person is now held back. Asking
/// for the lock again keeps it for another [`INPUT_LOCK_SECS`].
pub(super) fn watch(display: Display, mode: InputWatch) -> Result<bool, Error> {
    let mut watcher = WATCHER.lock().unwrap_or_else(PoisonError::into_inner);
    if mode == InputWatch::Off {
        stop(&mut watcher);
        return Ok(false);
    }
    // A watcher whose display went away has ended.
    if watcher.as_ref().is_some_and(|w| w.thread.is_finished()) {
        stop(&mut watcher);
    }
    if watcher.is_none() {
        let started = match display {
            Display::X11 => start_x11()?,
            Display::Wayland => idle::start()?,
        };
        WATCHING.store(1, Ordering::SeqCst);
        *watcher = Some(started);
    }
    let Some(running) = watcher.as_mut() else {
        return Ok(false);
    };
    let (reply, answer) = mpsc::channel();
    let asked = running.asks.send((mode, reply)).is_ok();
    if let Some(bell) = &mut running.bell {
        let _ = bell.write_all(&[1]);
    }
    match answer.recv_timeout(Duration::from_secs(2)) {
        Ok(held) if asked => Ok(held),
        _ => {
            stop(&mut watcher);
            Err(failed("XInput2"))
        }
    }
}

fn stop(watcher: &mut Option<Watcher>) {
    WATCHING.store(0, Ordering::SeqCst);
    if let Some(Watcher { asks, bell, thread }) = watcher.take() {
        // The watcher ends when nobody can ask it anything more.
        drop(asks);
        if let Some(mut bell) = bell {
            let _ = bell.write_all(&[0]);
        }
        let _ = thread.join();
    }
    SENT.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .0
        .clear();
}

pub(super) fn seq() -> InputSeq {
    InputSeq {
        user: USER.load(Ordering::Relaxed),
        stop: STOP.load(Ordering::Relaxed),
    }
}

fn start_x11() -> Result<Watcher, Error> {
    let (bell, rings) = UnixStream::pair().map_err(Error::Io)?;
    rings.set_nonblocking(true).map_err(Error::Io)?;
    let mut devices = Devices::open()?;
    let (asks, inbox) = mpsc::channel::<Ask>();
    let thread = std::thread::Builder::new()
        .name("noyce-desktop-input".into())
        .spawn(move || devices.run(&inbox, rings))
        .map_err(Error::Io)?;
    Ok(Watcher {
        asks,
        bell: Some(bell),
        thread,
    })
}

struct Lock {
    until: Instant,
    stop_area: Option<Rect>,
    /// The devices taken from the person.
    held: Vec<u16>,
    /// Where the person's pointer was when it last counted as moved.
    rest: Option<(i32, i32)>,
}

/// Whether the person moved the pointer away from where it rested. Taking a mouse over
/// can make the display report a move too, to the same spot or a pixel beside it.
fn moved(rest: Option<(i32, i32)>, x: i32, y: i32) -> bool {
    rest.is_none_or(|(rx, ry)| (x - rx).abs().max((y - ry).abs()) > 2)
}

/// The display's input devices, on a connection of their own.
struct Devices {
    x: X,
    /// Number of the first event of the input extension, for sending as a given device.
    first_event: u8,
    escape: Vec<u32>,
    /// Devices that pass on what programs send.
    synthetic: Vec<u16>,
    lock: Option<Lock>,
    /// Buttons of the person passed on inside the stop area, to be let go of too.
    passed: Vec<u8>,
}

/// Waiting on two sockets at once.
#[allow(unsafe_code)]
mod wait {
    use std::time::Duration;

    /// Sleeps until the display says something, the bell rings, or the time is up.
    pub(super) fn sleep_on(display: i32, bell: i32, longest: Option<Duration>) {
        let entry = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut both = [entry(display), entry(bell)];
        let longest = longest.map_or(-1, |d| i32::try_from(d.as_millis() + 1).unwrap_or(i32::MAX));
        // SAFETY: `both` is a writable array of two entries for the whole call, and both sockets are
        // owned by the caller, which outlives it. A failed or interrupted wait only ends it early.
        unsafe { libc::poll(both.as_mut_ptr(), 2, longest) };
    }
}

fn is_synthetic(name: &[u8]) -> bool {
    String::from_utf8_lossy(name).contains("XTEST")
}

fn whole(fixed: i32) -> i32 {
    fixed >> 16
}

impl Devices {
    fn open() -> Result<Self, Error> {
        let x = X::open()?;
        let no_input = || failed("XInput2");
        let first_event = x
            .conn
            .extension_information(xinput::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .ok_or_else(no_input)?
            .first_event;
        x.conn
            .xinput_xi_query_version(2, 2)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .filter(|version| (version.major_version, version.minor_version) >= (2, 1))
            .ok_or_else(no_input)?;
        let setup = x.conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = x
            .conn
            .get_keyboard_mapping(first, last - first + 1)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .ok_or_else(no_input)?;
        let escape = (u32::from(first)..)
            .zip(map.keysyms.chunks(map.keysyms_per_keycode.max(1).into()))
            .filter(|(_, syms)| syms.contains(&keysym::ESCAPE))
            .map(|(key, _)| key)
            .collect();
        // Raw events come whoever has the focus, and also while an app holds the pointer.
        let raw = XIEventMask::RAW_KEY_PRESS
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_MOTION
            | XIEventMask::RAW_TOUCH_BEGIN;
        const ALL: u16 = 0;
        const ALL_MASTERS: u16 = 1;
        x.conn
            .xinput_xi_select_events(
                x.root,
                &[
                    xinput::EventMask {
                        deviceid: ALL_MASTERS,
                        mask: vec![raw],
                    },
                    xinput::EventMask {
                        deviceid: ALL,
                        mask: vec![XIEventMask::HIERARCHY],
                    },
                ],
            )
            .map_err(|_| no_input())?
            .check()
            .map_err(|_| no_input())?;
        let mut devices = Self {
            x,
            first_event,
            escape,
            synthetic: Vec::new(),
            lock: None,
            passed: Vec::new(),
        };
        devices.real();
        Ok(devices)
    }

    /// The devices a person's hands are on. Also learns which ones programs send through.
    fn real(&mut self) -> Vec<(u16, bool)> {
        let Some(all) = self
            .x
            .conn
            .xinput_xi_query_device(0u16)
            .ok()
            .and_then(|asked| asked.reply().ok())
        else {
            return Vec::new();
        };
        let (synthetic, real): (Vec<_>, Vec<_>) = all
            .infos
            .into_iter()
            .filter(|d| {
                d.type_ == DeviceType::SLAVE_POINTER || d.type_ == DeviceType::SLAVE_KEYBOARD
            })
            .partition(|d| is_synthetic(&d.name));
        self.synthetic = synthetic.iter().map(|d| d.deviceid).collect();
        real.iter()
            .map(|d| (d.deviceid, d.type_ == DeviceType::SLAVE_POINTER))
            .collect()
    }

    fn run(&mut self, inbox: &mpsc::Receiver<Ask>, mut rings: UnixStream) {
        let display = self.x.conn.stream().as_raw_fd();
        loop {
            loop {
                match self.x.conn.poll_for_event() {
                    Ok(Some(event)) => self.handle(event),
                    Ok(None) => break,
                    // The display is gone, and what was held with it.
                    Err(_) => return,
                }
            }
            loop {
                match inbox.try_recv() {
                    Ok((mode, reply)) => {
                        let _ = reply.send(self.change(mode));
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.let_go();
                        return;
                    }
                }
            }
            let left = self
                .lock
                .as_ref()
                .map(|lock| lock.until.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                self.let_go();
                continue;
            }
            // Something may have arrived with the answer to a request made above.
            match self.x.conn.poll_for_event() {
                Ok(Some(event)) => {
                    self.handle(event);
                    continue;
                }
                Ok(None) => {}
                Err(_) => return,
            }
            wait::sleep_on(display, rings.as_raw_fd(), left);
            let mut heard = [0u8; 64];
            while rings.read(&mut heard).is_ok_and(|n| n > 0) {}
        }
    }

    fn change(&mut self, mode: InputWatch) -> bool {
        let InputWatch::Lock { stop_area } = mode else {
            self.let_go();
            return false;
        };
        let until = Instant::now() + Duration::from_secs(INPUT_LOCK_SECS);
        match &mut self.lock {
            Some(lock) => {
                lock.until = until;
                lock.stop_area = stop_area;
            }
            None => {
                self.lock = Some(Lock {
                    until,
                    stop_area,
                    held: Vec::new(),
                    rest: None,
                });
                if !self.hold() {
                    // Half a lock would be worse than none: say so, and only watch.
                    self.let_go();
                }
            }
        }
        self.lock.is_some()
    }

    /// Takes every real device that is not taken yet. False when one could not be, or when
    /// there is none.
    fn hold(&mut self) -> bool {
        let real = self.real();
        let pointer = self
            .x
            .conn
            .query_pointer(self.x.root)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map(|reply| (reply.root_x, reply.root_y));
        let Some(lock) = &mut self.lock else {
            return false;
        };
        if lock.rest.is_none() {
            lock.rest = pointer.map(|(x, y)| (x.into(), y.into()));
        }
        let conn = &self.x.conn;
        let mask = XIEventMask::KEY_PRESS
            | XIEventMask::BUTTON_PRESS
            | XIEventMask::BUTTON_RELEASE
            | XIEventMask::MOTION;
        for (device, is_pointer) in real {
            if lock.held.contains(&device) {
                continue;
            }
            release_pressed(&self.x, self.first_event, device);
            if is_pointer && let Ok(id) = u8::try_from(device) {
                // A mouse that was not the last to move the pointer (an agent's click was) has
                // its own old place, and would click there. Whatever it sends while it is a part
                // of the pointer sets that right; letting go of a button that is not down does
                // nothing else. Warping it instead misplaces tablets, which do not count in
                // pixels.
                let up = self.first_event + xinput::DEVICE_BUTTON_RELEASE_EVENT;
                let _ = xtest::fake_input(conn, up, 1, 0, self.x.root, 0, 0, id);
            }
            let taken = conn
                .xinput_xi_grab_device(
                    self.x.root,
                    x11rb::CURRENT_TIME,
                    x11rb::NONE,
                    device,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                    GrabOwner::NO_OWNER,
                    &[mask.into()],
                )
                .ok()
                .and_then(|asked| asked.reply().ok())
                .is_some_and(|reply| reply.status == GrabStatus::SUCCESS);
            if !taken {
                return false;
            }
            lock.held.push(device);
        }
        let _ = conn.flush();
        !lock.held.is_empty()
    }

    /// Gives every device back.
    fn let_go(&mut self) {
        for button in std::mem::take(&mut self.passed) {
            self.pass(Fake::ButtonUp(button), 0, 0);
        }
        if let Some(lock) = self.lock.take() {
            for device in lock.held {
                let _ = self
                    .x
                    .conn
                    .xinput_xi_ungrab_device(x11rb::CURRENT_TIME, device);
            }
            // Wait until it is done: the person's next key must land.
            let _ = self.x.alive();
        }
    }

    /// Hands an event of the person on to the apps.
    fn pass(&self, what: Fake, x: i32, y: i32) {
        own(what);
        let (kind, detail) = what.wire();
        let at = |v: i32| i16::try_from(v).unwrap_or(0);
        let _ = xtest::fake_input(&self.x.conn, kind, detail, 0, self.x.root, at(x), at(y), 0);
        let _ = self.x.conn.flush();
    }

    fn handle(&mut self, event: XEvent) {
        match event {
            XEvent::XinputRawKeyPress(e) => self.seen(
                e.sourceid,
                u8::try_from(e.detail).ok().map(Fake::KeyDown),
                Event::KeyDown {
                    esc: self.escape.contains(&e.detail),
                },
            ),
            XEvent::XinputRawButtonPress(e) => self.seen(
                e.sourceid,
                u8::try_from(e.detail).ok().map(Fake::ButtonDown),
                Event::Press { x: -1, y: -1 },
            ),
            XEvent::XinputRawMotion(e) => self.seen(e.sourceid, Some(Fake::Move), Event::Move),
            XEvent::XinputRawTouchBegin(e) => {
                self.seen(e.sourceid, None, Event::Press { x: -1, y: -1 });
            }
            XEvent::XinputKeyPress(e) => {
                let esc = self.escape.contains(&e.detail);
                self.held_back(Event::KeyDown { esc }, None);
            }
            XEvent::XinputButtonPress(e) => {
                let (x, y) = (whole(e.root_x), whole(e.root_y));
                self.held_back(Event::Press { x, y }, u8::try_from(e.detail).ok());
            }
            XEvent::XinputButtonRelease(e) => {
                let let_go = self.passed.iter().position(|b| u32::from(*b) == e.detail);
                if let Some(at) = let_go {
                    let button = self.passed.remove(at);
                    self.pass(Fake::ButtonUp(button), 0, 0);
                }
            }
            XEvent::XinputMotion(e) => {
                let Some(lock) = &mut self.lock else { return };
                let (x, y) = (whole(e.root_x), whole(e.root_y));
                if !moved(lock.rest, x, y) {
                    return;
                }
                lock.rest = Some((x, y));
                count(classify(None, Event::Move).0);
                if POINTER.load(Ordering::SeqCst) == 0 {
                    self.pass(Fake::Move, x, y);
                }
            }
            // A keyboard was plugged in, or a laptop woke its devices: hold them too.
            XEvent::XinputHierarchy(_) => {
                if self.lock.is_some() {
                    self.hold();
                } else {
                    self.real();
                }
            }
            _ => {}
        }
    }

    /// An event that apps got too.
    fn seen(&self, source: u16, sent: Option<Fake>, event: Event) {
        if self.synthetic.contains(&source) && sent.is_some_and(is_own) {
            return;
        }
        count(classify(None, event).0);
    }

    /// An event of a device that is held.
    fn held_back(&mut self, event: Event, button: Option<u8>) {
        let Some(lock) = &self.lock else { return };
        let (effect, pass) = classify(lock.stop_area, event);
        if effect == Effect::Stop {
            // The person has the keyboard and mouse back before anything else hears of it.
            self.let_go();
        }
        count(effect);
        if let (true, Some(button), Event::Press { x, y }) = (pass, button, event) {
            self.pass(Fake::Move, x, y);
            self.pass(Fake::ButtonDown(button), 0, 0);
            self.passed.push(button);
        }
    }
}

/// Lets go, as the device itself would, of whatever is down on it. Apps would otherwise wait
/// for a release that only Noyce gets to see, and a Shift held when the lock began would stay on.
fn release_pressed(x: &X, first_event: u8, device: u16) {
    let Ok(id) = u8::try_from(device) else { return };
    let Some(state) = x
        .conn
        .xinput_query_device_state(id)
        .ok()
        .and_then(|asked| asked.reply().ok())
    else {
        return;
    };
    let down = |bits: &[u8]| -> Vec<u8> {
        (0..=u8::MAX)
            .filter(|n| {
                bits.get(usize::from(n / 8))
                    .is_some_and(|b| b >> (n % 8) & 1 == 1)
            })
            .collect()
    };
    for class in &state.classes {
        let (kind, pressed) = match &class.data {
            xinput::InputStateData::Key(keys) => {
                (xinput::DEVICE_KEY_RELEASE_EVENT, down(&keys.keys))
            }
            xinput::InputStateData::Button(buttons) => {
                (xinput::DEVICE_BUTTON_RELEASE_EVENT, down(&buttons.buttons))
            }
            _ => continue,
        };
        for detail in pressed {
            let _ = xtest::fake_input(&x.conn, first_event + kind, detail, 0, x.root, 0, 0, id);
        }
    }
}

/// GNOME on Wayland: how long ago the person last did anything.
mod idle {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::{Duration, Instant};

    use zbus::Connection;
    use zbus::connection::Builder;

    use super::{Ask, Effect, Watcher, count};
    use crate::Error;

    /// How often it is asked, only while an agent has the screen.
    const EVERY: Duration = Duration::from_millis(200);

    async fn idle_ms(conn: &Connection) -> Option<u64> {
        let reply = conn
            .call_method(
                Some("org.gnome.Mutter.IdleMonitor"),
                "/org/gnome/Mutter/IdleMonitor/Core",
                Some("org.gnome.Mutter.IdleMonitor"),
                "GetIdletime",
                &(),
            )
            .await
            .ok()?;
        reply.body().deserialize().ok()
    }

    /// Whether the person did something in the last `since`. What they did before the last
    /// question was counted then.
    pub(super) fn active(idle_ms: u64, since: Duration) -> bool {
        u128::from(idle_ms) < since.as_millis()
    }

    pub(super) fn start() -> Result<Watcher, Error> {
        const CANNOT: Error = Error::DesktopPermission(
            "This Wayland desktop does not say when you use the mouse or keyboard, so Noyce cannot pause for you. Use Stop in Noyce, or sign in to an X11 session.",
        );
        let conn = zbus::block_on(async {
            let conn = Builder::session()
                .method_timeout(Duration::from_secs(1))
                .build()
                .await
                .ok()?;
            idle_ms(&conn).await?;
            Some(conn)
        })
        .ok_or(CANNOT)?;
        let (asks, inbox) = mpsc::channel::<Ask>();
        let thread = std::thread::Builder::new()
            .name("noyce-desktop-input".into())
            .spawn(move || {
                let mut last = Instant::now();
                loop {
                    match inbox.recv_timeout(EVERY) {
                        // Nothing can be held back here, whatever was asked.
                        Ok((_, reply)) => {
                            let _ = reply.send(false);
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    let since = last.elapsed();
                    last = Instant::now();
                    if zbus::block_on(idle_ms(&conn)).is_some_and(|idle| active(idle, since)) {
                        count(Effect::User);
                    }
                }
            })
            .map_err(Error::Io)?;
        Ok(Watcher {
            asks,
            bell: None,
            thread,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Option<Rect> = Some(Rect {
        x: 40,
        y: 40,
        w: 20,
        h: 20,
    });

    #[test]
    fn the_lock_holds_presses_but_not_stop_or_the_pointer() {
        let key = Event::KeyDown { esc: false };
        let click = |x| Event::Press { x, y: 50 };
        assert_eq!(classify(AREA, key), (Effect::User, false));
        // Esc is held back from the app and stops the run.
        assert_eq!(
            classify(AREA, Event::KeyDown { esc: true }),
            (Effect::Stop, false)
        );
        // A click on Stop goes through; one beside it does not.
        assert_eq!(classify(AREA, click(50)), (Effect::Stop, true));
        assert_eq!(classify(AREA, click(61)), (Effect::User, false));
        assert_eq!(classify(None, click(50)), (Effect::User, false));
        assert_eq!(classify(AREA, Event::Move), (Effect::User, true));
    }

    #[test]
    fn only_what_was_sent_is_noyces_own() {
        let mut sent = Sent(VecDeque::new());
        let now = Instant::now();
        sent.add(Fake::KeyDown(38), now);
        sent.add(Fake::KeyUp(38), now);
        assert!(!sent.take(Fake::KeyDown(39), now), "somebody else's key");
        assert!(!sent.take(Fake::ButtonDown(38), now));
        assert!(sent.take(Fake::KeyDown(38), now));
        // The same key once more is not Noyce's.
        assert!(!sent.take(Fake::KeyDown(38), now));
        // A move that never came back does not excuse a later one.
        sent.add(Fake::Move, now);
        assert!(!sent.take(Fake::Move, now + Duration::from_secs(3)));
    }

    #[test]
    fn a_pixel_is_not_a_move() {
        assert!(!moved(Some((100, 100)), 99, 101));
        assert!(moved(Some((100, 100)), 103, 100));
        assert!(moved(None, 0, 0));
    }

    #[test]
    fn devices_of_programs_are_told_from_real_ones() {
        assert!(is_synthetic(b"Virtual core XTEST keyboard"));
        assert!(!is_synthetic(b"AT Translated Set 2 keyboard"));
    }

    #[test]
    fn gnome_idle_time_tells_recent_activity() {
        let poll = Duration::from_millis(200);
        assert!(idle::active(40, poll));
        assert!(!idle::active(200, poll));
        assert!(!idle::active(60_000, poll));
    }
}
