//! The Linux desktop backend against a real GTK window. These open a small window on the
//! screen and need a desktop session with an accessibility bus; without one they say so and
//! pass, or fail with `NOYCE_DESKTOP_MUST_RUN=1`, which CI sets. The tests that send real mouse
//! and keyboard input run only with `NOYCE_DESKTOP_INPUT_TESTS=1`, because they take the pointer
//! and the focus for a moment.
//!
//! The display decides what is covered: `XDG_SESSION_TYPE=x11` (and no `WAYLAND_DISPLAY`) for
//! X11, a session with `WAYLAND_DISPLAY` for Wayland. Under `dbus-run-session` nothing of the
//! person's own session is touched.
#![cfg(target_os = "linux")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr
)]

mod desktop_linux_fixture;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use desktop_linux_fixture::{Fixture, TITLE, spawn};
use noyce_core::desktop::{
    Action, ActionKind, DesktopNode, IdBook, MAX_NODES, Rect, Role, ScrollDir, WindowInfo,
    is_navigation_key, parse_key, render,
};
use noyce_platform::Error;
use noyce_platform::desktop::{
    DesktopBackend, DesktopSession, InputWatch, desktop_backend, desktop_session,
};

/// One window at a time: they share the screen, the focus and the input counters.
static SCREEN: Mutex<()> = Mutex::new(());

/// The screen, when there is one these tests can use.
fn screen() -> Option<MutexGuard<'static, ()>> {
    let guard = SCREEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let missing = if desktop_session() != DesktopSession::Available {
        "no desktop session"
    } else if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
        "no session bus (run under dbus-run-session)"
    } else if !gtk() {
        "no Python with the GTK 3 library"
    } else {
        return Some(guard);
    };
    // Where these have to run, as in CI, a screen that cannot be used is a failure.
    assert!(
        !std::env::var("NOYCE_DESKTOP_MUST_RUN").is_ok_and(|v| v == "1"),
        "these tests have to run here and cannot: {missing}"
    );
    eprintln!("skipped: {missing}");
    None
}

fn gtk() -> bool {
    std::process::Command::new("python3")
        .args(["-c", "import ctypes; ctypes.CDLL('libgtk-3.so.0')"])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn wayland() -> bool {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    set("WAYLAND_DISPLAY") && std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("x11")
}

fn backend() -> Arc<dyn DesktopBackend> {
    desktop_backend().expect("backend")
}

fn real_input() -> bool {
    let on = std::env::var("NOYCE_DESKTOP_INPUT_TESTS").is_ok_and(|v| v == "1");
    if wayland() {
        eprintln!("skipped: real input is for X11 only");
        return false;
    }
    if !on {
        eprintln!("skipped: set NOYCE_DESKTOP_INPUT_TESTS=1 to send real input");
    }
    on
}

fn find<'a>(root: &'a DesktopNode, role: Role, name: &str) -> &'a DesktopNode {
    root.find(&|n| n.role == role && n.name == name)
        .unwrap_or_else(|| panic!("no {} named {name:?} in {root:#?}", role.as_str()))
}

fn listed(b: &dyn DesktopBackend, fx: &Fixture) -> WindowInfo {
    b.windows()
        .expect("windows")
        .into_iter()
        .find(|w| w.window == fx.window())
        .expect("fixture listed")
}

/// Reads until `ready` holds: the app applies a change in its own time.
fn read(b: &dyn DesktopBackend, fx: &Fixture, ready: impl Fn(&DesktopNode) -> bool) -> DesktopNode {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let tree = b.snapshot(fx.window()).expect("snapshot");
        if ready(&tree.root) || Instant::now() > until {
            return tree.root;
        }
        let _ = b.wait_change(fx.window(), tree.seq, Duration::from_millis(200));
    }
}

fn has(role: Role, name: &'static str) -> impl Fn(&DesktopNode) -> bool {
    move |root| root.find(&|n| n.role == role && n.name == name).is_some()
}

fn open() -> (Arc<dyn DesktopBackend>, Fixture, DesktopNode) {
    let b = backend();
    let fx = spawn(&*b, wayland(), &[]);
    let root = read(&*b, &fx, has(Role::ComboBox, "Mode"));
    (b, fx, root)
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[test]
fn window_list_has_real_windows() {
    let Some(_screen) = screen() else { return };
    let (b, fx, _) = open();
    let ours = listed(&*b, &fx);
    assert_eq!(ours.title, TITLE);
    assert_eq!(ours.pid, fx.pid());
    // Python only runs the app, so the app's own name counts.
    assert_eq!(ours.app.0, "desktop-fixture");
    assert!(!ours.elevated);
    assert!(ours.process_started > 0);
    if !wayland() {
        assert!(
            ours.bounds.w > 100 && ours.bounds.h > 100,
            "{:?}",
            ours.bounds
        );
    }
    assert!(b.windows().unwrap().iter().all(|w| !w.title.is_empty()));
    b.release(fx.window());
}

#[test]
fn fixture_tree_has_controls() {
    let Some(_screen) = screen() else { return };
    let (b, fx, root) = open();
    assert_eq!(root.role, Role::Window);
    assert_eq!(root.name, TITLE);
    let save = find(&root, Role::Button, "Save");
    assert!(save.actions.contains(&ActionKind::Invoke), "{save:?}");
    assert!(save.states.enabled && !save.states.offscreen);
    let proxy = find(&root, Role::Edit, "Proxy address");
    assert!(proxy.actions.contains(&ActionKind::SetValue), "{proxy:?}");
    assert_eq!(proxy.value.as_deref(), Some(""));
    let check = find(&root, Role::CheckBox, "Use a proxy server");
    assert_eq!(check.states.checked, Some(false));
    assert!(check.actions.contains(&ActionKind::Toggle));
    let mode = find(&root, Role::ComboBox, "Mode");
    assert!(
        mode.actions.contains(&ActionKind::ExpandCollapse),
        "{mode:?}"
    );
    assert_eq!(mode.value.as_deref(), Some("Auto"));
    let volume = find(&root, Role::Slider, "Volume");
    assert_eq!(volume.value.as_deref(), Some("0"));
    find(&root, Role::ListItem, "Work");
    // Positions are screen pixels inside the window on X11, and nothing on Wayland.
    if wayland() {
        assert!(root.find(&|n| n.bounds.is_some()).is_none());
    } else {
        let window = listed(&*b, &fx).bounds;
        let (x, y) = save.bounds.expect("bounds").center();
        assert!(window.contains(x, y), "{x},{y} in {window:?}");
    }
    b.release(fx.window());
}

#[test]
fn fixture_password_value_not_requested() {
    let Some(_screen) = screen() else { return };
    let (b, mut fx, mut root) = open();
    let password = find(&root, Role::Edit, "Password");
    assert!(password.states.password, "{password:?}");
    assert_eq!(password.value, None);
    assert!(!password.actions.contains(&ActionKind::SetValue));
    assert!(!format!("{root:?}").contains("hunter2"));
    IdBook::new().assign(&mut root);
    let text = render(&listed(&*b, &fx), &root).text();
    assert!(text.contains("\"Password\" value=[hidden]"), "{text}");
    assert!(text.contains("button \"Save\""), "{text}");
    // Writing into it is refused below the daemon's own check.
    let handle = find(&root, Role::Edit, "Password").handle;
    let refused = b.act(fx.window(), handle, &Action::SetValue("x".into()));
    assert!(
        matches!(refused, Err(Error::DesktopNoPattern)),
        "{refused:?}"
    );
    assert_eq!(fx.inside().password, "hunter2");
    b.release(fx.window());
}

#[test]
fn snapshots_are_fast_cold_and_warm() {
    let Some(_screen) = screen() else { return };
    let (b, fx, _) = open();
    let mut cold = Vec::new();
    for _ in 0..5 {
        b.release(fx.window());
        let start = Instant::now();
        b.snapshot(fx.window()).expect("cold snapshot");
        cold.push(start.elapsed());
    }
    eprintln!("cold {cold:?}");
    assert!(
        median(cold.clone()) < Duration::from_millis(300),
        "cold {cold:?}"
    );
    // Let the events of opening settle, then nothing changes.
    std::thread::sleep(Duration::from_millis(300));
    b.snapshot(fx.window()).expect("snapshot");
    let mut warm = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        b.snapshot(fx.window()).expect("warm snapshot");
        warm.push(start.elapsed());
    }
    warm.sort();
    eprintln!("warm median {:?}, p95 {:?}", warm[10], warm[18]);
    assert!(warm[10] < Duration::from_millis(20), "warm {warm:?}");
    assert!(warm[18] < Duration::from_millis(60), "warm {warm:?}");
    b.release(fx.window());
}

#[test]
fn tree_respects_caps() {
    let Some(_screen) = screen() else { return };
    let b = backend();
    let fx = spawn(&*b, wayland(), &["--big"]);
    // The app answers nobody while it builds its thousands of rows.
    let until = Instant::now() + Duration::from_secs(10);
    while b.snapshot(fx.window()).is_err() && Instant::now() < until {}
    b.release(fx.window());
    let start = Instant::now();
    let tree = b.snapshot(fx.window()).expect("snapshot");
    eprintln!("{MAX_NODES} controls in {:?}", start.elapsed());
    assert!(tree.truncated);
    assert_eq!(tree.root.count(), MAX_NODES);
    // The controls near the top survive the cap.
    find(&tree.root, Role::Button, "Save");
    b.release(fx.window());
}

#[test]
fn a_change_in_the_app_wakes_the_waiter() {
    let Some(_screen) = screen() else { return };
    let (b, mut fx, root) = open();
    std::thread::sleep(Duration::from_millis(300));
    let seq = b.snapshot(fx.window()).unwrap().seq;
    // Nothing happens: the wait ends by itself, on time.
    let start = Instant::now();
    let quiet = b.wait_change(fx.window(), seq, Duration::from_millis(200));
    assert!(matches!(quiet, Err(Error::DesktopTimeout)), "{quiet:?}");
    assert!(
        start.elapsed() >= Duration::from_millis(190) && start.elapsed() < Duration::from_secs(1)
    );

    // The app changes by itself.
    assert!(fx.tell("check 1").checked);
    let woke = b
        .wait_change(fx.window(), seq, Duration::from_secs(3))
        .expect("change seen");
    assert!(woke > seq);
    let now = b.snapshot(fx.window()).unwrap();
    let check = find(&now.root, Role::CheckBox, "Use a proxy server");
    assert_eq!(check.states.checked, Some(true));

    // What Noyce does itself always counts as a change, also when it fails.
    let seq = b.snapshot(fx.window()).unwrap().seq;
    let save = find(&root, Role::Button, "Save").handle;
    let _ = b.act(fx.window(), save, &Action::SetValue("x".into()));
    b.wait_change(fx.window(), seq, Duration::from_millis(50))
        .expect("own act counts");

    // Released: the window is forgotten and changes no longer count.
    b.release(fx.window());
    fx.tell("check 0");
    let after = b.wait_change(fx.window(), 0, Duration::from_millis(300));
    assert!(matches!(after, Err(Error::DesktopTimeout)), "{after:?}");
}

#[test]
fn controls_act_without_the_pointer() {
    let Some(_screen) = screen() else { return };
    let (b, mut fx, root) = open();
    let window = fx.window();

    let save = find(&root, Role::Button, "Save").handle;
    b.act(window, save, &Action::Invoke).expect("invoke");
    assert_eq!(fx.until(|i| i.clicks == 1).clicks, 1);

    let proxy = find(&root, Role::Edit, "Proxy address").handle;
    b.act(window, proxy, &Action::SetValue("10.0.0.1 Grüße".into()))
        .expect("set value");
    assert_eq!(fx.inside().proxy, "10.0.0.1 Grüße");

    let check = find(&root, Role::CheckBox, "Use a proxy server").handle;
    b.act(window, check, &Action::Toggle).expect("toggle");
    assert!(fx.until(|i| i.checked).checked);

    let mode = find(&root, Role::ComboBox, "Mode").handle;
    b.act(window, mode, &Action::SetValue("Manual".into()))
        .expect("choose");
    let volume = find(&root, Role::Slider, "Volume").handle;
    b.act(window, volume, &Action::SetValue("40".into()))
        .expect("slide");
    let work = find(&root, Role::ListItem, "Work").handle;
    b.act(window, work, &Action::Select).expect("select");
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.name == "Work" && n.states.selected).is_some()
            && r.find(&|n| n.value.as_deref() == Some("Manual")).is_some()
    });
    assert_eq!(
        find(&root, Role::ComboBox, "Mode").value.as_deref(),
        Some("Manual")
    );
    assert_eq!(
        find(&root, Role::Slider, "Volume").value.as_deref(),
        Some("40")
    );
    assert_eq!(
        find(&root, Role::Edit, "Proxy address").value.as_deref(),
        Some("10.0.0.1 Grüße")
    );
    assert!(!find(&root, Role::ListItem, "Home").states.selected);

    // The log scrolls by its own scroll bar.
    let log = root
        .find(&|n| {
            n.actions.contains(&ActionKind::Scroll) && n.find(&|c| c.name == "Row 3").is_some()
        })
        .expect("log scrolls");
    b.act(window, log.handle, &Action::Scroll(ScrollDir::Down))
        .expect("scroll");
    assert!(fx.until(|i| i.scrolled > 0).scrolled > 0);

    let focus = find(&root, Role::Edit, "Proxy address").handle;
    b.act(window, focus, &Action::Focus).expect("focus");
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.name == "Proxy address" && n.states.focused)
            .is_some()
    });
    assert!(find(&root, Role::Edit, "Proxy address").states.focused);

    // A handle from nowhere is refused, not guessed.
    let gone = b.act(window, 99_999, &Action::Invoke);
    assert!(matches!(gone, Err(Error::DesktopElementGone)), "{gone:?}");
    b.release(window);
}

#[test]
fn an_app_that_hangs_holds_nobody_up() {
    let Some(_screen) = screen() else { return };
    let (b, mut hung, _) = open();
    let other = spawn(&*b, wayland(), &[]);
    hung.send("hang 4");
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    let read = b.snapshot(hung.window());
    assert!(
        matches!(read, Err(Error::DesktopTimeout | Error::DesktopWindowGone)),
        "{read:?}"
    );
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    let start = Instant::now();
    let root = b.snapshot(other.window()).expect("the other window").root;
    find(&root, Role::Button, "Save");
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    b.release(other.window());
}

#[test]
fn a_closed_window_is_gone() {
    let Some(_screen) = screen() else { return };
    let (b, fx, _) = open();
    let window = fx.window();
    drop(fx);
    std::thread::sleep(Duration::from_millis(200));
    for result in [
        b.snapshot(window).map(|_| ()),
        b.act(window, 0, &Action::Invoke),
        b.capture(window, None).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(Error::DesktopWindowGone)),
            "{result:?}"
        );
    }
}

#[test]
fn capture_shows_the_window() {
    let Some(_screen) = screen() else { return };
    let (b, fx, root) = open();
    if wayland() {
        for refused in [
            b.capture(fx.window(), None).map(|_| ()),
            b.ocr(fx.window(), None).map(|_| ()),
        ] {
            assert!(
                matches!(refused, Err(Error::DesktopPermission(_))),
                "{refused:?}"
            );
        }
        return;
    }
    std::thread::sleep(Duration::from_millis(300));
    let whole = b.capture(fx.window(), None).expect("capture");
    let window = listed(&*b, &fx).bounds;
    assert_eq!(
        (whole.width, whole.height),
        (window.w as u32, window.h as u32)
    );
    assert_eq!(whole.rgba.len(), (whole.width * whole.height * 4) as usize);
    let first = &whole.rgba[..4];
    assert!(
        whole.rgba.chunks(4).any(|px| px != first),
        "the picture is one flat color"
    );
    assert!(whole.rgba.chunks(4).all(|px| px[3] == 255));
    if let Some(path) = std::env::var_os("NOYCE_DESKTOP_TEST_PICTURE") {
        let mut ppm = format!("P6\n{} {}\n255\n", whole.width, whole.height).into_bytes();
        ppm.extend(whole.rgba.chunks(4).flat_map(|px| &px[..3]));
        std::fs::write(path, ppm).expect("picture written");
    }

    // A part is the same pixels.
    let save = find(&root, Role::Button, "Save").bounds.expect("bounds");
    let region = Rect {
        x: save.x - window.x,
        y: save.y - window.y,
        w: 100,
        h: 20,
    };
    let part = b.capture(fx.window(), Some(region)).expect("part");
    assert_eq!((part.width, part.height), (100, 20));
    let at = ((region.y as u32 * whole.width + region.x as u32) * 4) as usize;
    assert_eq!(part.rgba[..400], whole.rgba[at..at + 400]);

    match b.ocr(fx.window(), None) {
        Ok(lines) => {
            let line = lines.iter().find(|l| l.text.contains("Save"));
            let line = line.unwrap_or_else(|| panic!("no Save in {lines:?}"));
            assert!((line.bounds.y - region.y).abs() < save.h, "{line:?}");
        }
        Err(Error::DesktopPermission(why)) => {
            assert!(why.contains("Tesseract"), "{why}");
            eprintln!("skipped text recognition: {why}");
        }
        Err(e) => panic!("ocr: {e}"),
    }
    b.release(fx.window());
}

#[test]
fn wayland_says_what_it_cannot_do() {
    let Some(_screen) = screen() else { return };
    if !wayland() {
        eprintln!("skipped: not a Wayland session");
        return;
    }
    let (b, mut fx, _) = open();
    let window = fx.window();
    for action in [
        Action::TypeText("x".into()),
        Action::Key(parse_key("enter").unwrap()),
        Action::ClickAt { x: 10, y: 10 },
    ] {
        let refused = b.act(window, 0, &action);
        assert!(
            matches!(refused, Err(Error::DesktopPermission(_))),
            "{refused:?}"
        );
    }
    assert!(matches!(
        b.bring_to_front(window),
        Err(Error::DesktopPermission(_))
    ));
    assert_eq!(fx.inside().proxy, "");
    b.release(window);

    // This desktop says nothing about the person; one that does is next.
    let blind = b.watch_input(InputWatch::Watch);
    assert!(
        matches!(blind, Err(Error::DesktopPermission(_))),
        "{blind:?}"
    );
    let _gnome = gnome::start();
    let lock = InputWatch::Lock { stop_area: None };
    assert!(!b.watch_input(lock).expect("watches instead"));
    std::thread::sleep(Duration::from_millis(500));
    let before = b.input();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(b.input(), before, "nobody did anything");
    gnome::person_acts();
    std::thread::sleep(Duration::from_millis(500));
    let after = b.input();
    assert!(after.user > before.user);
    assert_eq!(after.stop, before.stop);
    assert!(!b.watch_input(InputWatch::Off).expect("off"));
}

/// The part of GNOME that says when the person was last active, for a session without GNOME.
mod gnome {
    use std::sync::Mutex;
    use std::time::Instant;

    static LAST: Mutex<Option<Instant>> = Mutex::new(None);

    pub(crate) fn person_acts() {
        *LAST.lock().unwrap() = Some(Instant::now());
    }

    struct Idle;

    #[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
    impl Idle {
        fn get_idletime(&self) -> u64 {
            LAST.lock()
                .unwrap()
                .map_or(3_600_000, |at| at.elapsed().as_millis() as u64)
        }
    }

    pub(crate) fn start() -> zbus::Connection {
        zbus::block_on(
            zbus::connection::Builder::session()
                .name("org.gnome.Mutter.IdleMonitor")
                .serve_at("/org/gnome/Mutter/IdleMonitor/Core", Idle)
                .build(),
        )
        .expect("stand-in for GNOME")
    }
}

/// Input as a person's hands would make it: it comes from a real device, not from XTest's.
mod person {
    use std::time::Duration;

    use x11rb::connection::{Connection as _, RequestConnection as _};
    use x11rb::protocol::xinput::{self, ConnectionExt as _, DeviceType};
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::protocol::xtest;
    use x11rb::rust_connection::RustConnection;

    pub(crate) struct Person {
        conn: RustConnection,
        root: u32,
        first_event: u8,
        keyboard: u8,
        mouse: u8,
        /// Xwayland without a screen of its own: clicks made by programs reach no window.
        pub(crate) rootless: bool,
    }

    impl Person {
        pub(crate) fn new() -> Self {
            let (conn, screen) = x11rb::connect(None).expect("display");
            let root = conn.setup().roots[screen].root;
            conn.xinput_xi_query_version(2, 2).unwrap().reply().unwrap();
            let first_event = conn
                .extension_information(xinput::X11_EXTENSION_NAME)
                .unwrap()
                .unwrap()
                .first_event;
            let devices = conn.xinput_xi_query_device(0u16).unwrap().reply().unwrap();
            let name = |d: &xinput::XIDeviceInfo| String::from_utf8_lossy(&d.name).into_owned();
            let real = |kind| {
                devices
                    .infos
                    .iter()
                    .find(|d| d.type_ == kind && !name(d).contains("XTEST"))
                    .map(|d| d.deviceid as u8)
                    .expect("a real device")
            };
            Self {
                root,
                first_event,
                keyboard: real(DeviceType::SLAVE_KEYBOARD),
                mouse: real(DeviceType::SLAVE_POINTER),
                rootless: devices.infos.iter().any(|d| name(d).contains("xwayland")),
                conn,
            }
        }

        fn send(&self, device: u8, kind: u8, detail: u8) {
            let first = self.first_event;
            xtest::fake_input(&self.conn, first + kind, detail, 0, self.root, 0, 0, device)
                .unwrap()
                .check()
                .unwrap();
        }

        fn key(&self, keysym: u32) -> u8 {
            let setup = self.conn.setup();
            let (first, last) = (setup.min_keycode, setup.max_keycode);
            let map = self
                .conn
                .get_keyboard_mapping(first, last - first + 1)
                .unwrap()
                .reply()
                .unwrap();
            let at = map
                .keysyms
                .chunks(map.keysyms_per_keycode.into())
                .position(|k| k[0] == keysym)
                .expect("a key");
            first + at as u8
        }

        pub(crate) fn holds(&self, keysym: u32) {
            self.send(self.keyboard, 1, self.key(keysym));
            std::thread::sleep(Duration::from_millis(50));
        }

        pub(crate) fn lets_go(&self, keysym: u32) {
            self.send(self.keyboard, 2, self.key(keysym));
            std::thread::sleep(Duration::from_millis(150));
        }

        pub(crate) fn types(&self, keysym: u32) {
            self.holds(keysym);
            self.lets_go(keysym);
        }

        /// Presses the left button where the pointer is.
        pub(crate) fn clicks(&self) {
            self.send(self.mouse, 3, 1);
            self.send(self.mouse, 4, 1);
            std::thread::sleep(Duration::from_millis(150));
        }

        /// Moves the pointer as Noyce does, without the person's mouse.
        pub(crate) fn points_at(&self, x: i32, y: i32) {
            xtest::fake_input(&self.conn, 6, 0, 0, self.root, x as i16, y as i16, 0)
                .unwrap()
                .check()
                .unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }

        pub(crate) fn pointer(&self) -> (i32, i32) {
            let at = self.conn.query_pointer(self.root).unwrap().reply().unwrap();
            (at.root_x.into(), at.root_y.into())
        }
    }
}

const ESC: u32 = 0xff1b;
const SHIFT: u32 = 0xffe1;

#[test]
fn real_input_types_clicks_and_is_not_taken_for_the_person() {
    if !real_input() {
        return;
    }
    let Some(_screen) = screen() else { return };
    let (b, mut fx, root) = open();
    let window = fx.window();
    b.bring_to_front(window).expect("front");
    fx.tell("focus proxy");
    assert!(!b.watch_input(InputWatch::Watch).expect("watch"));
    std::thread::sleep(Duration::from_millis(200));
    let before = b.input();

    b.act(
        window,
        0,
        &Action::TypeText("Grüße 1, ÄB€ я\u{4e2d}!".into()),
    )
    .expect("type");
    let typed = fx.until(|i| i.proxy.ends_with('!')).proxy;
    assert_eq!(typed, "Grüße 1, ÄB€ я\u{4e2d}!");
    // A chord.
    b.act(window, 0, &Action::Key(parse_key("ctrl+a").unwrap()))
        .expect("select all");
    b.act(window, 0, &Action::TypeText("B".into()))
        .expect("type");
    assert_eq!(fx.until(|i| i.proxy == "B").proxy, "B");

    let tab = parse_key("tab").unwrap();
    assert!(is_navigation_key(&tab));
    b.act(window, 0, &Action::Key(tab)).expect("tab");
    std::thread::sleep(Duration::from_millis(150));
    // The focus is in the password field now: typing there is refused, and so is pasting.
    for action in [
        Action::TypeText("x".into()),
        Action::Key(parse_key("ctrl+v").unwrap()),
    ] {
        let refused = b.act(window, 0, &action);
        assert!(
            matches!(refused, Err(Error::DesktopSecureFocus)),
            "{refused:?}"
        );
    }
    assert_eq!(fx.inside().password, "hunter2");

    let (x, y) = find(&root, Role::Button, "Save")
        .bounds
        .expect("bounds")
        .center();
    b.act(window, 0, &Action::ClickAt { x, y }).expect("click");
    let person = person::Person::new();
    assert_eq!(person.pointer(), (x, y));
    if person.rootless {
        eprintln!("not covered: on this Xwayland a click made by a program reaches no window");
    } else {
        assert_eq!(fx.until(|i| i.clicks == 1).clicks, 1);
    }

    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(b.input(), before, "own input was taken for the person's");
    // And the person is noticed.
    person.types(SHIFT);
    assert!(b.input().user > before.user);
    assert_eq!(b.input().stop, before.stop);
    person.types(ESC);
    assert_eq!(b.input().stop, before.stop + 1);
    b.watch_input(InputWatch::Off).expect("unwatch");
    b.release(window);
}

#[test]
fn the_lock_holds_the_person_back_until_esc() {
    if !real_input() {
        return;
    }
    let Some(_screen) = screen() else { return };
    let (b, mut fx, root) = open();
    let window = fx.window();
    let person = person::Person::new();
    b.bring_to_front(window).expect("front");
    fx.tell("focus proxy");
    // A line of text, which takes no focus when clicked. The pointer rests there when the lock
    // begins: a held mouse keeps the place it had, and an earlier test may have left it on Save.
    let (x, y) = root
        .find(&|n| n.name == "Row 3")
        .and_then(|row| row.bounds)
        .expect("a row")
        .center();
    person.points_at(x, y);
    // Shift is down when the lock begins.
    person.holds(SHIFT);
    let save = find(&root, Role::Button, "Save").bounds.expect("bounds");
    let lock = InputWatch::Lock {
        stop_area: Some(save),
    };
    assert!(b.watch_input(lock).expect("lock"));
    let before = b.input();

    // The person's keys go nowhere, and letting go of Shift now is not missed.
    person.types('a' as u32);
    person.lets_go(SHIFT);
    assert_eq!(fx.inside().proxy, "");
    assert!(b.input().user > before.user);
    assert_eq!(b.input().stop, before.stop);

    // Noyce's own typing goes through the lock, without the person's Shift.
    b.act(window, 0, &Action::TypeText("ok".into()))
        .expect("type");
    assert_eq!(fx.until(|i| i.proxy == "ok").proxy, "ok");

    // Noyce's own click goes through the lock; the person's, outside the stop area, does not.
    // On the line of text: the mouse acts in the app's own window only.
    let clicks = clicks::watch();
    b.act(window, 0, &Action::ClickAt { x, y })
        .expect("pointer away");
    assert_eq!(clicks.seen(), 1);
    person.clicks();
    assert_eq!(
        clicks.seen(),
        1,
        "a click outside the stop area was let through"
    );
    assert!(b.watch_input(lock).expect("still locked"));

    // Esc: counted as stop, kept from the app, and the keyboard is the person's again at once.
    person.types(ESC);
    assert_eq!(b.input().stop, before.stop + 1);
    person.types('b' as u32);
    assert_eq!(fx.until(|i| i.proxy == "okb").proxy, "okb");
    person.clicks();
    assert_eq!(clicks.seen(), 2, "the mouse is the person's again too");

    b.watch_input(InputWatch::Off).expect("unlock");
    b.release(window);
}

/// Counts presses of mouse buttons that reach the screen, whoever made them.
mod clicks {
    use std::cell::Cell;

    use x11rb::connection::Connection as _;
    use x11rb::protocol::Event;
    use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;

    pub(crate) struct Clicks(RustConnection, Cell<u32>);

    pub(crate) fn watch() -> Clicks {
        let (conn, screen) = x11rb::connect(None).expect("display");
        let root = conn.setup().roots[screen].root;
        conn.xinput_xi_query_version(2, 2).unwrap().reply().unwrap();
        let mask = xinput::EventMask {
            deviceid: 1,
            mask: vec![XIEventMask::RAW_BUTTON_PRESS],
        };
        conn.xinput_xi_select_events(root, &[mask])
            .unwrap()
            .check()
            .unwrap();
        Clicks(conn, Cell::new(0))
    }

    impl Clicks {
        pub(crate) fn seen(&self) -> u32 {
            self.0.get_input_focus().unwrap().reply().unwrap();
            while let Some(event) = self.0.poll_for_event().unwrap() {
                if matches!(event, Event::XinputRawButtonPress(_)) {
                    self.1.set(self.1.get() + 1);
                }
            }
            self.1.get()
        }
    }
}

/// Turns the accessibility setting of the desktop on or off, as its settings app does.
fn set_accessibility(on: bool) {
    let done = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--dest=org.a11y.Bus",
            "/org/a11y/bus",
            "org.freedesktop.DBus.Properties.Set",
            "string:org.a11y.Status",
            "string:IsEnabled",
        ])
        .arg(format!("variant:boolean:{on}"))
        .stdout(std::process::Stdio::null())
        .status()
        .expect("dbus-send");
    assert!(done.success());
}

#[test]
fn the_accessibility_setting_of_the_desktop_is_read() {
    let Some(_screen) = screen() else { return };
    // Only on a bus of its own: the person's own setting is never changed by a test.
    if std::env::var("NOYCE_DESKTOP_MUST_RUN").as_deref() != Ok("1") {
        eprintln!("skipped: set NOYCE_DESKTOP_MUST_RUN=1 under dbus-run-session");
        return;
    }
    set_accessibility(false);
    assert!(noyce_platform::desktop::accessibility_setting_off());
    set_accessibility(true);
    assert!(!noyce_platform::desktop::accessibility_setting_off());
}

#[test]
fn clicks_in_the_stop_area_pass_the_lock() {
    if !real_input() {
        return;
    }
    let Some(_screen) = screen() else { return };
    let (b, fx, _) = open();
    let person = person::Person::new();
    let clicks = clicks::watch();
    // Noyce moved the pointer last, as after any click of an agent. The person goes on from
    // where the pointer is shown, not from where their mouse last left it.
    let corner = listed(&*b, &fx).bounds;
    person.points_at(corner.x + 200, corner.y + 200);
    let (x, y) = person.pointer();
    let around = Rect {
        x: x - 5,
        y: y - 5,
        w: 10,
        h: 10,
    };
    let lock = |stop_area| InputWatch::Lock { stop_area };
    assert!(b.watch_input(lock(Some(around))).expect("lock"));
    let before = b.input();
    person.clicks();
    assert_eq!(clicks.seen(), 1, "Stop could not be clicked");
    // A click on Stop is a stop, and the keyboard and mouse are the person's again.
    assert_eq!(b.input().stop, before.stop + 1);
    // The same lock asked for again with another stop area.
    let elsewhere = Rect {
        x: x + 50,
        ..around
    };
    assert!(b.watch_input(lock(Some(elsewhere))).expect("lock again"));
    person.clicks();
    assert_eq!(clicks.seen(), 1, "a click beside Stop was let through");
    assert!(b.input().user > before.user);
    b.watch_input(InputWatch::Off).expect("unlock");
    person.clicks();
    assert_eq!(clicks.seen(), 2);
    b.release(fx.window());
}

#[test]
fn a_forgotten_lock_ends_by_itself() {
    if !real_input() {
        return;
    }
    let Some(_screen) = screen() else { return };
    let b = backend();
    let person = person::Person::new();
    let clicks = clicks::watch();
    let lock = InputWatch::Lock { stop_area: None };
    assert!(b.watch_input(lock).expect("lock"));
    let start = Instant::now();
    let longest = Duration::from_secs(noyce_platform::desktop::INPUT_LOCK_SECS);
    std::thread::sleep(longest - Duration::from_secs(1));
    person.clicks();
    assert_eq!(clicks.seen(), 0, "the lock ended early");
    std::thread::sleep((longest + Duration::from_millis(300)).saturating_sub(start.elapsed()));
    person.clicks();
    assert_eq!(clicks.seen(), 1, "the lock did not end");
    b.watch_input(InputWatch::Off).expect("off");
}

#[test]
fn watch_toggles_cleanly() {
    let Some(_screen) = screen() else { return };
    if wayland() {
        return;
    }
    let b = backend();
    let lock = InputWatch::Lock { stop_area: None };
    for mode in [
        InputWatch::Watch,
        InputWatch::Watch,
        InputWatch::Off,
        InputWatch::Off,
        InputWatch::Watch,
    ] {
        assert!(!b.watch_input(mode).expect("watch"));
    }
    // The lock takes the mouse and keyboard away for a moment.
    if real_input() {
        assert!(b.watch_input(lock).expect("lock"));
        assert!(!b.watch_input(InputWatch::Watch).expect("watch"));
    }
    assert!(!b.watch_input(InputWatch::Off).expect("off"));
}
