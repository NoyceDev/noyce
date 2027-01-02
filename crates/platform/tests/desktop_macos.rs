//! The macOS desktop backend against a real window, for a person with a Mac:
//!
//! `NOYCE_DESKTOP_E2E=1 cargo test -p noyce-platform --test desktop_macos`
//!
//! The terminal it runs in needs Accessibility and Screen Recording (System Settings >
//! Privacy & Security). Without the variable every test here is skipped, because CI cannot
//! grant those. The tests that send real mouse and keyboard input also need
//! `NOYCE_DESKTOP_INPUT_TESTS=1`, because they take the cursor and the focus for a moment.
#![cfg(target_os = "macos")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr
)]

use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use noyce_core::desktop::{
    Action, ActionKind, DesktopNode, IdBook, MAX_NODES, Rect, Role, WindowRef, parse_key, render,
};
use noyce_platform::Error;
use noyce_platform::desktop::{
    DesktopBackend, DesktopSession, InputWatch, desktop_backend, desktop_session, macos_diagnostics,
};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};

const TITLE: &str = "Noyce Desktop Fixture";

/// One window at a time: they share the screen and the focus.
static SCREEN: Mutex<()> = Mutex::new(());

/// The fixture window, and the screen for as long as it is open.
struct Fixture {
    window: WindowRef,
    app: Child,
    backend: Arc<dyn DesktopBackend>,
    _screen: MutexGuard<'static, ()>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.backend.watch_input(InputWatch::Off);
        self.backend.release(self.window);
        let _ = self.app.kill();
        let _ = self.app.wait();
    }
}

fn asked(variable: &str) -> bool {
    let on = std::env::var(variable).is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set {variable}=1 to run this on a Mac");
    }
    on
}

fn backend() -> Option<Arc<dyn DesktopBackend>> {
    if !asked("NOYCE_DESKTOP_E2E") {
        return None;
    }
    assert_eq!(desktop_session(), DesktopSession::Available);
    Some(desktop_backend().expect("backend"))
}

fn open(kind: &str) -> Option<Fixture> {
    let backend = backend()?;
    let screen = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/desktop/macos-fixture.js"
    );
    let mut app = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", script, kind])
        .stdin(Stdio::null())
        .spawn()
        .expect("osascript");
    let until = Instant::now() + Duration::from_secs(20);
    let window = loop {
        let windows = backend.windows().expect("windows");
        if let Some(w) = windows.iter().find(|w| w.pid == app.id()) {
            break w.window;
        }
        if Instant::now() > until {
            let _ = app.kill();
            panic!("the fixture window did not show up in {windows:#?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    Some(Fixture {
        window,
        app,
        backend,
        _screen: screen,
    })
}

fn open_for_input() -> Option<Fixture> {
    asked("NOYCE_DESKTOP_INPUT_TESTS").then(|| open("small"))?
}

fn find<'a>(root: &'a DesktopNode, role: Role, name: &str) -> &'a DesktopNode {
    root.find(&|n| n.role == role && n.name == name)
        .unwrap_or_else(|| panic!("no {} named {name:?} in {root:#?}", role.as_str()))
}

impl Fixture {
    /// Reads until `ready` holds, or for five seconds.
    fn read(&self, ready: impl Fn(&DesktopNode) -> bool) -> DesktopNode {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let tree = self.backend.snapshot(self.window).expect("snapshot");
            if ready(&tree.root) || Instant::now() > until {
                return tree.root;
            }
            let wait = Duration::from_millis(300);
            let _ = self.backend.wait_change(self.window, tree.seq, wait);
        }
    }

    fn now(&self) -> DesktopNode {
        self.read(|_| true)
    }

    fn act(&self, node: &DesktopNode, action: &Action) -> Result<(), Error> {
        self.backend.act(self.window, node.handle, action)
    }

    fn proxy(&self, wanted: &str) -> String {
        let root = self.read(|r| value(r).as_deref() == Some(wanted));
        value(&root).unwrap_or_default()
    }

    fn focus_proxy(&self) {
        let root = self.now();
        self.act(find(&root, Role::Edit, "Proxy address"), &Action::Focus)
            .expect("focus");
        std::thread::sleep(Duration::from_millis(150));
    }

    fn saved(&self, times: u32) {
        let wanted = format!("Saved {times} times");
        let root = self.read(|r| has(r, &wanted));
        assert!(has(&root, &wanted), "not {wanted:?} in {root:#?}");
    }
}

fn value(root: &DesktopNode) -> Option<String> {
    find(root, Role::Edit, "Proxy address").value.clone()
}

fn has(root: &DesktopNode, name: &str) -> bool {
    root.find(&|n| n.name == name).is_some()
}

fn ticked(root: &DesktopNode) -> Option<bool> {
    find(root, Role::CheckBox, "Use a proxy server")
        .states
        .checked
}

fn pointer() -> (i32, i32) {
    let event = CGEvent::new(None).expect("event");
    let at = CGEvent::location(Some(&event));
    (at.x as i32, at.y as i32)
}

#[test]
fn window_list_has_real_windows() {
    let Some(fx) = open("small") else { return };
    let windows = fx.backend.windows().expect("windows");
    let ours = windows.iter().find(|w| w.window == fx.window).unwrap();
    assert_eq!(ours.title, TITLE);
    assert!(ours.process_started > 0 && !ours.elevated);
    assert!(
        ours.bounds.w >= 480 && ours.bounds.h >= 400,
        "{:?}",
        ours.bounds
    );
    assert!(windows.iter().all(|w| !w.title.is_empty()), "{windows:#?}");
}

#[test]
fn fixture_tree_has_controls() {
    let Some(fx) = open("small") else { return };
    let root = fx.now();
    assert_eq!(root.role, Role::Window);
    let save = find(&root, Role::Button, "Save");
    assert!(save.actions.contains(&ActionKind::Invoke), "{save:?}");
    assert!(save.states.enabled && save.bounds.is_some() && !save.states.offscreen);
    let proxy = find(&root, Role::Edit, "Proxy address");
    assert!(proxy.actions.contains(&ActionKind::SetValue), "{proxy:?}");
    assert!(proxy.actions.contains(&ActionKind::Focus), "{proxy:?}");
    let check = find(&root, Role::CheckBox, "Use a proxy server");
    assert!(check.actions.contains(&ActionKind::Toggle), "{check:?}");
    assert_eq!(check.states.checked, Some(false));
    let mode = find(&root, Role::ComboBox, "Mode");
    assert_eq!(mode.value.as_deref(), Some("Auto"));
    assert!(
        mode.actions.contains(&ActionKind::ExpandCollapse),
        "{mode:?}"
    );
    // The Apple menu acts on the computer, not the app, and is left out.
    assert!(!has(&root, "Apple"));
}

#[test]
fn fixture_password_value_not_requested() {
    let Some(fx) = open("small") else { return };
    let mut root = fx.now();
    let password = find(&root, Role::Edit, "Password");
    assert!(password.states.password, "{password:?}");
    assert_eq!(password.value, None);
    assert!(!password.actions.contains(&ActionKind::SetValue));
    assert!(!format!("{root:?}").contains("hunter2"));
    let refused = fx.act(password, &Action::SetValue("x".into()));
    assert!(
        matches!(refused, Err(Error::DesktopNoPattern)),
        "{refused:?}"
    );
    IdBook::new().assign(&mut root);
    let windows = fx.backend.windows().unwrap();
    let info = windows.iter().find(|w| w.window == fx.window).unwrap();
    let text = render(info, &root).text();
    assert!(text.contains("\"Password\" value=[hidden]"), "{text}");
}

#[test]
fn snapshots_are_fast_cold_and_warm() {
    let Some(fx) = open("small") else { return };
    let time = |release: bool| {
        let mut times: Vec<_> = (0..20)
            .map(|_| {
                if release {
                    fx.backend.release(fx.window);
                }
                let start = Instant::now();
                fx.backend.snapshot(fx.window).expect("snapshot");
                start.elapsed()
            })
            .collect();
        times.sort();
        times
    };
    fx.now();
    let (cold, warm) = (time(true), time(false));
    eprintln!("cold {:?}, warm {:?}", cold[10], warm[10]);
    assert!(cold[10] < Duration::from_secs(2), "cold {cold:?}");
    assert!(warm[18] < Duration::from_millis(60), "warm {warm:?}");
}

#[test]
fn tree_respects_caps() {
    let Some(fx) = open("big") else { return };
    let tree = fx.backend.snapshot(fx.window).expect("snapshot");
    assert!(tree.truncated);
    assert!(tree.root.count() <= MAX_NODES);
    find(&tree.root, Role::Button, "Save");
}

#[test]
fn a_change_in_the_app_wakes_the_waiter() {
    let Some(fx) = open("small") else { return };
    fx.now();
    std::thread::sleep(Duration::from_millis(500));
    let seq = fx.backend.snapshot(fx.window).unwrap().seq;
    let start = Instant::now();
    let wait = Duration::from_millis(200);
    let quiet = fx.backend.wait_change(fx.window, seq, wait);
    assert!(matches!(quiet, Err(Error::DesktopTimeout)), "{quiet:?}");
    assert!(start.elapsed() >= Duration::from_millis(190));

    // What Noyce does itself always counts as a change.
    let root = fx.now();
    fx.act(find(&root, Role::Button, "Tick later"), &Action::Invoke)
        .expect("press");
    let wait = Duration::from_secs(3);
    let woke = fx
        .backend
        .wait_change(fx.window, seq, wait)
        .expect("change");
    assert!(woke > seq);
    // What the app does by itself is seen, whether it says so or not.
    let root = fx.read(|r| ticked(r) == Some(true));
    assert_eq!(ticked(&root), Some(true));

    fx.backend.release(fx.window);
    let wait = Duration::from_millis(300);
    let after = fx.backend.wait_change(fx.window, 0, wait);
    assert!(matches!(after, Err(Error::DesktopTimeout)), "{after:?}");
}

#[test]
fn own_actions_work_without_the_pointer() {
    let Some(fx) = open("small") else { return };
    let root = fx.now();
    let before = pointer();
    fx.act(find(&root, Role::Button, "Save"), &Action::Invoke)
        .expect("invoke");
    fx.saved(1);
    let proxy = find(&root, Role::Edit, "Proxy address");
    fx.act(proxy, &Action::SetValue("10.0.0.1".into()))
        .expect("set value");
    assert_eq!(fx.proxy("10.0.0.1"), "10.0.0.1");

    let root = fx.now();
    let check = find(&root, Role::CheckBox, "Use a proxy server");
    fx.act(check, &Action::Toggle).expect("toggle");
    let root = fx.read(|r| ticked(r) == Some(true));
    assert_eq!(ticked(&root), Some(true));

    let work = find(&root, Role::RadioButton, "Work");
    fx.act(work, &Action::Select).expect("select");
    let root = fx.read(|r| find(r, Role::RadioButton, "Work").states.selected);
    assert!(find(&root, Role::RadioButton, "Work").states.selected);
    assert!(!find(&root, Role::RadioButton, "Home").states.selected);

    // A pop-up button: open it, choose from its menu.
    let mode = find(&root, Role::ComboBox, "Mode");
    fx.act(mode, &Action::Expand(true)).expect("expand");
    let root = fx.read(|r| has(r, "Manual"));
    fx.act(find(&root, Role::MenuItem, "Manual"), &Action::Invoke)
        .expect("choose");
    let chosen =
        |r: &DesktopNode| find(r, Role::ComboBox, "Mode").value.as_deref() == Some("Manual");
    assert!(chosen(&fx.read(chosen)));

    // (A person moving the mouse while this runs makes this fail.)
    assert_eq!(pointer(), before, "the pointer moved");
    let gone = fx.backend.act(fx.window, 99_999, &Action::Invoke);
    assert!(matches!(gone, Err(Error::DesktopElementGone)), "{gone:?}");
}

#[test]
fn an_app_that_hangs_does_not_hold_noyce() {
    let Some(fx) = open("small") else { return };
    let root = fx.now();
    fx.act(find(&root, Role::Button, "Hang"), &Action::Invoke)
        .expect("the press itself goes through");
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    let hung = fx.backend.snapshot(fx.window);
    assert!(matches!(hung, Err(Error::DesktopTimeout)), "{hung:?}");
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
}

/// Input as a person's hands would make it: without Noyce's mark.
mod person {
    use super::*;

    fn post(event: Option<&CGEvent>) {
        CGEvent::post(CGEventTapLocation::HIDEventTap, event);
        std::thread::sleep(Duration::from_millis(100));
    }

    pub(crate) fn presses(code: u16) {
        for down in [true, false] {
            post(CGEvent::new_keyboard_event(None, code, down).as_deref());
        }
    }

    pub(crate) fn clicks((x, y): (i32, i32)) {
        let at = CGPoint {
            x: f64::from(x),
            y: f64::from(y),
        };
        for kind in [
            CGEventType::MouseMoved,
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
        ] {
            post(CGEvent::new_mouse_event(None, kind, at, CGMouseButton::Left).as_deref());
        }
    }
}

/// Places on the keyboard: a letter on every layout, and Esc.
const LETTER: u16 = 0;
const ESC: u16 = 53;

#[test]
fn real_input_types_clicks_and_is_not_taken_for_the_person() {
    let Some(fx) = open_for_input() else { return };
    let b = &fx.backend;
    b.watch_input(InputWatch::Watch).expect("watch");
    b.bring_to_front(fx.window).expect("front");
    let before = b.input();
    fx.focus_proxy();
    let on_window = |action: &Action| b.act(fx.window, 0, action);
    on_window(&Action::TypeText("Grüße 1".into())).expect("type");
    assert_eq!(fx.proxy("Grüße 1"), "Grüße 1");

    // A chord finds its key on the current keyboard layout: to the start, then a letter.
    // (Shown with `--show-output`: how the key was found on this Mac.)
    eprintln!("{}", macos_diagnostics());
    let pressed = on_window(&Action::Key(parse_key("ctrl+a").unwrap()));
    assert!(
        pressed.is_ok(),
        "ctrl+a: {pressed:?}; {}",
        macos_diagnostics()
    );
    on_window(&Action::TypeText("x".into())).expect("type");
    assert_eq!(
        fx.proxy("xGrüße 1"),
        "xGrüße 1",
        "ctrl+a did not go to the start: {}",
        macos_diagnostics()
    );

    // The password field has the focus now: typing there is refused.
    on_window(&Action::Key(parse_key("tab").unwrap())).expect("tab");
    std::thread::sleep(Duration::from_millis(150));
    let refused = on_window(&Action::TypeText("x".into()));
    assert!(
        matches!(refused, Err(Error::DesktopSecureFocus)),
        "{refused:?}"
    );

    let root = fx.now();
    let save = find(&root, Role::Button, "Save").bounds.expect("bounds");
    let (x, y) = save.center();
    on_window(&Action::ClickAt { x, y }).expect("click");
    fx.saved(1);
    std::thread::sleep(Duration::from_millis(200));
    // (A person touching the mouse during this test would raise the count, as it should.)
    assert_eq!(b.input(), before, "own input was taken for the person's");
}

#[test]
fn the_lock_holds_the_person_back_until_esc() {
    let Some(fx) = open_for_input() else { return };
    let b = &fx.backend;
    let root = fx.now();
    let save = find(&root, Role::Button, "Save").bounds.expect("bounds");
    let check = find(&root, Role::CheckBox, "Use a proxy server")
        .bounds
        .expect("bounds");
    // On the box itself, where a person clicks: the row is wider than its words.
    let on_box = (check.x + 10, check.y + check.h / 2);
    // What a failure has to say: the box, the pointer, and the watch as Noyce has it.
    let state = |root: &DesktopNode| {
        let windows = b.windows().unwrap_or_default();
        let front = windows.iter().find(|w| w.window == fx.window);
        format!(
            "ticked {:?}, box {check:?}, clicked at {on_box:?}, pointer at {:?}, window in front {:?}; {}",
            ticked(root),
            pointer(),
            front.map(|w| w.focused),
            macos_diagnostics()
        )
    };
    b.bring_to_front(fx.window).expect("front");
    fx.focus_proxy();

    // Not held, a person's click there ticks the box, and the next one clears it. Without
    // this, "the click went nowhere" below would also hold for a click that never works.
    assert!(!b.watch_input(InputWatch::Watch).expect("watch"));
    for wanted in [true, false] {
        person::clicks(on_box);
        let root = fx.read(|r| ticked(r) == Some(wanted));
        assert_eq!(
            ticked(&root),
            Some(wanted),
            "a click while nothing is held: {}",
            state(&root)
        );
    }

    let lock = InputWatch::Lock {
        stop_area: Some(save),
    };
    let held = b.watch_input(lock).expect("lock");
    assert!(held, "not held: {}", state(&fx.now()));
    let before = b.input();

    // The person's keys and clicks go nowhere.
    person::presses(LETTER);
    person::clicks(on_box);
    std::thread::sleep(Duration::from_millis(200));
    let root = fx.now();
    assert_eq!(value(&root).unwrap_or_default(), "", "{}", state(&root));
    assert_eq!(ticked(&root), Some(false), "{}", state(&root));
    assert!(b.input().user > before.user, "{}", state(&root));
    assert_eq!(b.input().stop, before.stop, "{}", state(&root));

    // Noyce's own typing goes through, and so does a click on the stop area (here: Save).
    b.act(fx.window, 0, &Action::TypeText("ok".into()))
        .expect("type");
    assert_eq!(fx.proxy("ok"), "ok");
    person::clicks(save.center());
    fx.saved(1);
    // A click there is a stop.
    assert_eq!(b.input().stop, before.stop + 1, "{}", state(&fx.now()));

    // Locked again. Esc is counted as stop, and the keyboard and mouse are the person's again
    // at once.
    let held = b.watch_input(lock).expect("lock again");
    assert!(held, "not held again: {}", state(&fx.now()));
    fx.focus_proxy();
    person::presses(ESC);
    let stopped = b.input();
    assert_eq!(stopped.stop, before.stop + 2, "{}", state(&fx.now()));
    person::clicks(on_box);
    let root = fx.read(|r| ticked(r) == Some(true));
    if ticked(&root) != Some(true) {
        let first = state(&root);
        // Moving, pressing and letting go: three things of the person's.
        let seen = b.input().user - stopped.user;
        // Whether only the first click after the stop goes nowhere.
        person::clicks(on_box);
        let again = fx.read(|r| ticked(r) == Some(true));
        panic!(
            "the click after Esc did not tick the box; the watch saw {seen} of its 3 events: {first}. After a second click: {}",
            state(&again)
        );
    }
}

#[test]
fn a_password_field_with_the_keyboard_ends_the_hold() {
    let Some(fx) = open_for_input() else { return };
    let b = &fx.backend;
    let root = fx.now();
    let check = find(&root, Role::CheckBox, "Use a proxy server")
        .bounds
        .expect("bounds");
    let on_box = (check.x + 10, check.y + check.h / 2);
    let lock = InputWatch::Lock { stop_area: None };
    // Asks for the hold until the answer is as wanted, for three seconds: macOS turns secure
    // keyboard entry on and off a moment after the keyboard moves.
    let held = |wanted: bool| {
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let held = b.watch_input(lock).expect("lock");
            if held == wanted || Instant::now() > until {
                return held;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let focus = |name: &str| {
        let root = fx.now();
        fx.act(find(&root, Role::Edit, name), &Action::Focus)
            .expect("focus");
    };
    b.bring_to_front(fx.window).expect("front");
    fx.focus_proxy();
    assert!(held(true), "not held: {}", macos_diagnostics());

    // The keyboard goes to the password field while the hold is on. Within the second after
    // which the watch looks, nothing is held any more: a person's click goes through.
    focus("Password");
    let secure = || macos_diagnostics().contains("secure keyboard entry true");
    let until = Instant::now() + Duration::from_secs(3);
    while !secure() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(100));
    }
    // Without this the rest shows nothing about Noyce: it is the fixture, or this Mac, that
    // does not do what a password field does for a person.
    assert!(
        secure(),
        "the password field has the keyboard and secure keyboard entry is not on: {}",
        macos_diagnostics()
    );
    // The watch looks every second.
    std::thread::sleep(Duration::from_millis(1_500));
    person::clicks(on_box);
    let root = fx.read(|r| ticked(r) == Some(true));
    assert_eq!(
        ticked(&root),
        Some(true),
        "the mouse is still held while a password field has the keyboard: {}",
        macos_diagnostics()
    );
    // Asking again says so: Esc would not be seen now.
    assert!(
        !held(false),
        "said to be held while a password field has the keyboard: {}",
        macos_diagnostics()
    );

    // Back in an ordinary field, the hold can be had again.
    focus("Proxy address");
    assert!(held(true), "not held again: {}", macos_diagnostics());
}

#[test]
fn watch_toggles_cleanly() {
    let Some(b) = backend() else { return };
    let _screen = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
    for mode in [
        InputWatch::Watch,
        InputWatch::Watch,
        InputWatch::Off,
        InputWatch::Off,
        InputWatch::Watch,
    ] {
        assert!(!b.watch_input(mode).expect("watch"));
    }
    // Locked for a moment only: nothing is typed or clicked here, and it is lifted at once.
    let lock = InputWatch::Lock { stop_area: None };
    let held = b.watch_input(lock).expect("lock");
    assert!(!b.watch_input(InputWatch::Off).expect("unlock"));
    assert!(held, "not held: {}", macos_diagnostics());
}

#[test]
fn capture_and_read_the_window() {
    let Some(fx) = open("small") else { return };
    let root = fx.now();
    std::thread::sleep(Duration::from_millis(300));
    let window = root.bounds.expect("bounds");
    let whole = fx.backend.capture(fx.window, None).expect("capture");
    assert_eq!(whole.rgba.len(), (whole.width * whole.height * 4) as usize);
    // One pixel a point, on every screen.
    assert_eq!(
        (whole.width as i32, whole.height as i32),
        (window.w, window.h)
    );
    let first = &whole.rgba[..4];
    assert!(whole.rgba.chunks(4).any(|px| px != first), "one flat color");

    // The part is the same place as in the whole picture, the right way up.
    let save = find(&root, Role::Button, "Save").bounds.unwrap();
    let region = Rect {
        x: save.x - window.x,
        y: save.y - window.y,
        ..save
    };
    let part = fx.backend.capture(fx.window, Some(region)).expect("part");
    assert_eq!((part.width as i32, part.height as i32), (save.w, save.h));
    let row = |y: i32| {
        let start = ((region.y + y) * window.w + region.x) as usize * 4;
        &whole.rgba[start..start + save.w as usize * 4]
    };
    let far = part
        .rgba
        .chunks(save.w as usize * 4)
        .zip(0..)
        .flat_map(|(line, y)| line.iter().zip(row(y)))
        .filter(|(a, b)| a.abs_diff(**b) > 24)
        .count();
    assert!(far * 20 < part.rgba.len(), "{far} bytes differ");

    let lines = fx.backend.ocr(fx.window, None).expect("ocr");
    let line = lines.iter().find(|l| l.text.contains("Save"));
    let line = line.unwrap_or_else(|| panic!("no Save in {lines:?}"));
    assert!(
        (line.bounds.x - region.x).abs() < save.w && (line.bounds.y - region.y).abs() < save.h,
        "{line:?} vs {region:?}"
    );
}

#[test]
fn a_closed_window_is_gone() {
    let Some(mut fx) = open("small") else { return };
    fx.now();
    fx.app.kill().unwrap();
    fx.app.wait().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let (b, w) = (&fx.backend, fx.window);
    assert!(matches!(b.snapshot(w), Err(Error::DesktopWindowGone)));
    let act = b.act(w, 0, &Action::Invoke);
    assert!(matches!(act, Err(Error::DesktopWindowGone)), "{act:?}");
    assert!(b.capture(w, None).is_err());
}
