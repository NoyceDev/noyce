//! The Windows desktop backend against a real window. These open a small window on the
//! screen. The tests that send real mouse and keyboard input run only with
//! `NOYCE_DESKTOP_INPUT_TESTS=1`, because they take the cursor and the focus for a moment.
#![cfg(target_os = "windows")]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr
)]

mod desktop_fixture;

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use desktop_fixture::{Fixture, TITLE, spawn};
use noyce_core::desktop::{
    Action, ActionKind, DesktopNode, IdBook, Rect, Role, is_navigation_key, parse_key, render,
};
use noyce_platform::Error;
use noyce_platform::desktop::{
    DesktopBackend, DesktopSession, InputWatch, desktop_backend, desktop_session,
};

/// One window at a time: they share the screen, the focus and the click counter.
static SCREEN: Mutex<()> = Mutex::new(());

fn screen() -> MutexGuard<'static, ()> {
    SCREEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn backend() -> Arc<dyn DesktopBackend> {
    desktop_backend().expect("UI Automation")
}

fn real_input() -> bool {
    let on = std::env::var("NOYCE_DESKTOP_INPUT_TESTS").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set NOYCE_DESKTOP_INPUT_TESTS=1 to send real input");
    }
    on
}

fn find<'a>(root: &'a DesktopNode, role: Role, name: &str) -> &'a DesktopNode {
    root.find(&|n| n.role == role && n.name == name)
        .unwrap_or_else(|| panic!("no {} named {name:?} in {root:#?}", role.as_str()))
}

/// Reads until `ready` holds: a window just opened may not have all its controls yet.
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

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

/// Not a test: the fixture window's process (see `desktop_fixture::spawn`).
#[test]
#[ignore = "started by the other tests"]
fn fixture_host() {
    if let Ok(kind) = std::env::var(desktop_fixture::HOST_ENV) {
        desktop_fixture::host(kind == "big");
    }
}

#[test]
fn session_is_available_on_a_desktop() {
    assert_eq!(desktop_session(), DesktopSession::Available);
}

#[test]
fn window_list_has_real_windows() {
    let _screen = screen();
    let fx = spawn(false);
    let windows = backend().windows().expect("windows");
    let ours = windows
        .iter()
        .find(|w| w.window == fx.window())
        .expect("fixture listed");
    assert_eq!(ours.title, TITLE);
    assert_eq!(ours.pid, fx.pid());
    let exe = std::env::current_exe().unwrap();
    assert_eq!(
        ours.app.0,
        exe.file_name().unwrap().to_string_lossy().to_lowercase()
    );
    assert!(!ours.elevated);
    assert!(ours.process_started > 0);
    assert!(
        ours.bounds.w > 100 && ours.bounds.h > 100,
        "{:?}",
        ours.bounds
    );
    assert!(windows.iter().all(|w| !w.title.is_empty()));
}

#[test]
fn one_window_is_told_without_reading_its_controls() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let tree = b.snapshot(fx.window()).expect("snapshot");
    // A step that reads no controls is judged by the same facts a snapshot gives.
    let now = b.window(fx.window()).expect("window");
    assert_eq!(
        (&now.app, &now.title, now.pid, now.process_started),
        (
            &tree.window.app,
            &tree.window.title,
            tree.window.pid,
            tree.window.process_started
        )
    );
    assert_eq!((now.bounds, now.elevated), (tree.window.bounds, false));
    // It is asked before every such step, so it must cost next to nothing.
    let mut times = Vec::new();
    for _ in 0..20 {
        let start = Instant::now();
        b.window(fx.window()).expect("window");
        times.push(start.elapsed());
    }
    assert!(
        median(times.clone()) < Duration::from_millis(10),
        "{times:?}"
    );
    // No window has this number.
    let gone = b.window(noyce_core::desktop::WindowRef(3));
    assert!(matches!(gone, Err(Error::DesktopWindowGone)), "{gone:?}");
    b.release(fx.window());
}

#[test]
fn fixture_tree_has_controls() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let root = read(&*b, &fx, has(Role::ComboBox, "Mode"));
    assert_eq!(root.role, Role::Window);
    let save = find(&root, Role::Button, "Save");
    assert!(save.actions.contains(&ActionKind::Invoke), "{save:?}");
    assert!(save.states.enabled && save.bounds.is_some());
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
    b.release(fx.window());
}

#[test]
fn fixture_password_value_not_requested() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let mut root = read(&*b, &fx, has(Role::Edit, "Password"));
    let password = find(&root, Role::Edit, "Password");
    assert!(password.states.password, "{password:?}");
    assert_eq!(password.value, None);
    assert!(!format!("{root:?}").contains("hunter2"));
    IdBook::new().assign(&mut root);
    let info = b
        .windows()
        .unwrap()
        .into_iter()
        .find(|w| w.window == fx.window())
        .unwrap();
    let text = render(&info, &root).text();
    assert!(text.contains("\"Password\" value=[hidden]"), "{text}");
    assert!(text.contains("button \"Save\""), "{text}");
    // Writing into it is refused below the daemon's own check.
    let handle = find(&root, Role::Edit, "Password").handle;
    let refused = b.act(fx.window(), handle, &Action::SetValue("x".into()));
    assert!(
        matches!(refused, Err(Error::DesktopNoPattern)),
        "{refused:?}"
    );
    b.release(fx.window());
}

#[test]
fn snapshots_are_fast_cold_and_warm() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    read(&*b, &fx, has(Role::ComboBox, "Mode"));
    let mut cold = Vec::new();
    for _ in 0..5 {
        b.release(fx.window());
        let start = Instant::now();
        b.snapshot(fx.window()).expect("cold snapshot");
        cold.push(start.elapsed());
    }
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
    assert!(warm[10] < Duration::from_millis(20), "warm {warm:?}");
    assert!(warm[18] < Duration::from_millis(60), "warm {warm:?}");
    b.release(fx.window());
}

#[test]
fn tree_respects_caps() {
    let _screen = screen();
    let fx = spawn(true);
    let b = backend();
    let tree = b.snapshot(fx.window()).expect("snapshot");
    assert!(tree.truncated);
    assert_eq!(tree.root.count(), noyce_core::desktop::MAX_NODES);
    // The controls near the top survive the cap.
    find(&tree.root, Role::Button, "Save");
    b.release(fx.window());
}

#[test]
fn a_change_in_the_app_wakes_the_waiter() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let root = read(&*b, &fx, has(Role::CheckBox, "Use a proxy server"));
    std::thread::sleep(Duration::from_millis(300));
    let seq = b.snapshot(fx.window()).unwrap().seq;
    // Nothing happens: the wait ends by itself, on time.
    let start = Instant::now();
    let quiet = b.wait_change(fx.window(), seq, Duration::from_millis(200));
    assert!(matches!(quiet, Err(Error::DesktopTimeout)), "{quiet:?}");
    assert!(
        start.elapsed() >= Duration::from_millis(190) && start.elapsed() < Duration::from_secs(1)
    );

    // What Noyce does itself always counts as a change.
    let check = find(&root, Role::CheckBox, "Use a proxy server").handle;
    b.act(fx.window(), check, &Action::Toggle).expect("toggle");
    let woke = b
        .wait_change(fx.window(), seq, Duration::from_secs(3))
        .expect("change seen");
    assert!(woke > seq);
    // (The app applies the toggle in its own time; wait for it.)
    read(&*b, &fx, |r| {
        r.find(&|n| n.role == Role::CheckBox && n.states.checked == Some(true))
            .is_some()
    });
    // A change the app does not announce (this one is silent) still shows up: a cached tree
    // is trusted only for a moment.
    fx.set_check(false);
    std::thread::sleep(Duration::from_millis(300));
    let root = b.snapshot(fx.window()).expect("snapshot").root;
    assert_eq!(
        find(&root, Role::CheckBox, "Use a proxy server")
            .states
            .checked,
        Some(false)
    );

    // Released: the window is forgotten and changes no longer count.
    b.release(fx.window());
    fx.set_check(false);
    let after = b.wait_change(fx.window(), 0, Duration::from_millis(300));
    assert!(matches!(after, Err(Error::DesktopTimeout)), "{after:?}");
}

#[test]
fn patterns_act_without_the_cursor() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let root = read(&*b, &fx, has(Role::ComboBox, "Mode"));
    let cursor = cursor_pos();

    b.act(
        fx.window(),
        find(&root, Role::Button, "Save").handle,
        &Action::Invoke,
    )
    .expect("invoke");
    wait_for(|| fx.clicks() == 1);
    assert_eq!(fx.clicks(), 1);

    let proxy = find(&root, Role::Edit, "Proxy address").handle;
    b.act(fx.window(), proxy, &Action::SetValue("10.0.0.1".into()))
        .expect("set value");
    assert_eq!(fx.proxy_text(), "10.0.0.1");
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.value.as_deref() == Some("10.0.0.1"))
            .is_some()
    });
    assert_eq!(
        find(&root, Role::Edit, "Proxy address").value.as_deref(),
        Some("10.0.0.1")
    );

    b.act(
        fx.window(),
        find(&root, Role::CheckBox, "Use a proxy server").handle,
        &Action::Toggle,
    )
    .expect("toggle");
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.role == Role::CheckBox && n.states.checked == Some(true))
            .is_some()
    });
    assert_eq!(
        find(&root, Role::CheckBox, "Use a proxy server")
            .states
            .checked,
        Some(true)
    );

    // A classic dropdown is chosen from by its value: quicker than opening it, and Windows
    // stops answering reads of a window while such a dropdown is open.
    b.act(
        fx.window(),
        find(&root, Role::ComboBox, "Mode").handle,
        &Action::SetValue("Manual".into()),
    )
    .expect("choose");
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.role == Role::ComboBox && n.value.as_deref() == Some("Manual"))
            .is_some()
    });
    assert_eq!(
        find(&root, Role::ComboBox, "Mode").value.as_deref(),
        Some("Manual")
    );

    b.act(
        fx.window(),
        find(&root, Role::ListItem, "Work").handle,
        &Action::Select,
    )
    .expect("select");
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.name == "Work" && n.states.selected).is_some()
    });
    assert!(find(&root, Role::ListItem, "Work").states.selected);
    assert!(!find(&root, Role::ListItem, "Home").states.selected);

    // Acting through the controls themselves never brings the pointer to them. (Not "the
    // pointer did not move": a person may be using the mouse while this runs.)
    let window = b
        .windows()
        .unwrap()
        .into_iter()
        .find(|w| w.window == fx.window())
        .unwrap();
    let (x, y) = cursor_pos();
    assert!(
        window.bounds.contains(cursor.0, cursor.1) || !window.bounds.contains(x, y),
        "the pointer was moved into the window"
    );
    // A handle from nowhere is refused, not guessed.
    let gone = b.act(fx.window(), 99_999, &Action::Invoke);
    assert!(matches!(gone, Err(Error::DesktopElementGone)), "{gone:?}");
    b.release(fx.window());
}

#[test]
fn real_input_types_clicks_and_is_not_taken_for_the_person() {
    if !real_input() {
        return;
    }
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let root = read(&*b, &fx, has(Role::ComboBox, "Mode"));
    b.watch_input(InputWatch::Watch).expect("watch");
    let before = b.input();

    b.bring_to_front(fx.window()).expect("front");
    fx.focus_proxy();
    std::thread::sleep(Duration::from_millis(150));
    b.act(fx.window(), 0, &Action::TypeText("Grüße 1".into()))
        .expect("type");
    wait_for(|| fx.proxy_text() == "Grüße 1");
    assert_eq!(fx.proxy_text(), "Grüße 1");

    let tab = parse_key("tab").unwrap();
    assert!(is_navigation_key(&tab));
    b.act(fx.window(), 0, &Action::Key(tab)).expect("tab");
    std::thread::sleep(Duration::from_millis(150));
    // The focus is in the password field now: typing there is refused.
    let refused = b.act(fx.window(), 0, &Action::TypeText("x".into()));
    assert!(
        matches!(refused, Err(Error::DesktopSecureFocus)),
        "{refused:?}"
    );

    let save = find(&root, Role::Button, "Save").bounds.expect("bounds");
    let (x, y) = save.center();
    b.act(fx.window(), 0, &Action::ClickAt { x, y })
        .expect("click");
    wait_for(|| fx.clicks() == 1);
    assert_eq!(fx.clicks(), 1);

    std::thread::sleep(Duration::from_millis(200));
    let after = b.input();
    b.watch_input(InputWatch::Off).expect("unwatch");
    // Everything above was Noyce's own input. (A person touching the mouse during this test
    // would raise the count, which is the point of it.)
    assert_eq!(after.stop, before.stop);
    assert_eq!(
        after.user, before.user,
        "own input was taken for the person's"
    );
    b.release(fx.window());
}

/// Input as a person's hands would make it: without Noyce's mark.
#[allow(unsafe_code)]
mod person {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    fn send(inputs: &[INPUT]) {
        // SAFETY: a valid slice of INPUT with its element size.
        unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    fn key(vk: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: unit,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub(crate) fn types(c: char) {
        let unit = c as u16;
        send(&[
            key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE),
            key(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
        ]);
    }

    pub(crate) fn presses_esc() {
        send(&[
            key(VK_ESCAPE, 0, KEYBD_EVENT_FLAGS(0)),
            key(VK_ESCAPE, 0, KEYEVENTF_KEYUP),
        ]);
    }

    pub(crate) fn clicks(x: i32, y: i32) {
        // SAFETY: plain calls. The point is in real pixels, so this thread must count in them.
        let (left, top, width, height) = unsafe {
            windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        let mouse = |flags: MOUSE_EVENT_FLAGS| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: (i64::from(x - left) * 65_535 / i64::from(width - 1)) as i32,
                    dy: (i64::from(y - top) * 65_535 / i64::from(height - 1)) as i32,
                    mouseData: 0,
                    dwFlags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        send(&[mouse(MOUSEEVENTF_MOVE)]);
        send(&[mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)]);
    }
}

#[test]
fn the_lock_holds_the_person_back_until_esc() {
    if !real_input() {
        return;
    }
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let root = read(&*b, &fx, has(Role::ComboBox, "Mode"));
    let save = find(&root, Role::Button, "Save").bounds.expect("bounds");
    let check = find(&root, Role::CheckBox, "Use a proxy server")
        .bounds
        .expect("bounds");
    // Locked first, so that a person typing while this runs cannot disturb it either.
    let lock = InputWatch::Lock {
        stop_area: Some(save),
    };
    assert!(b.watch_input(lock).expect("lock"));
    let before = b.input();
    b.bring_to_front(fx.window()).expect("front");
    fx.focus_proxy();
    std::thread::sleep(Duration::from_millis(150));

    // The person's keys and clicks go nowhere.
    person::types('a');
    assert_eq!(fx.proxy_text(), "");
    let (x, y) = check.center();
    person::clicks(x, y);
    let root = b.snapshot(fx.window()).expect("snapshot").root;
    assert_eq!(
        find(&root, Role::CheckBox, "Use a proxy server")
            .states
            .checked,
        Some(false)
    );
    assert!(b.input().user > before.user);
    assert_eq!(b.input().stop, before.stop);

    // Noyce's own typing goes through the lock.
    b.act(fx.window(), 0, &Action::TypeText("ok".into()))
        .expect("type");
    wait_for(|| fx.proxy_text() == "ok");
    assert_eq!(fx.proxy_text(), "ok");

    // The stop area stays clickable (here it is the Save button), and a click there is a stop.
    let (x, y) = save.center();
    person::clicks(x, y);
    wait_for(|| fx.clicks() == 1);
    assert_eq!(fx.clicks(), 1);
    assert_eq!(b.input().stop, before.stop + 1);

    // Locked again. Esc: counted as stop, kept from the app, and the keyboard is the person's
    // again at once.
    assert!(b.watch_input(lock).expect("lock again"));
    fx.focus_proxy();
    std::thread::sleep(Duration::from_millis(150));
    person::presses_esc();
    assert_eq!(b.input().stop, before.stop + 2);
    person::types('b');
    assert_eq!(fx.proxy_text(), "okb");
    // And the click that was held back before now lands.
    let (x, y) = check.center();
    person::clicks(x, y);
    let root = read(&*b, &fx, |r| {
        r.find(&|n| n.role == Role::CheckBox && n.states.checked == Some(true))
            .is_some()
    });
    assert_eq!(
        find(&root, Role::CheckBox, "Use a proxy server")
            .states
            .checked,
        Some(true)
    );

    b.watch_input(InputWatch::Off).expect("unlock");
    b.release(fx.window());
}

#[test]
fn watch_toggles_cleanly() {
    let _screen = screen();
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
    // Locked for a moment only: nothing is typed or clicked here, and it is lifted at once.
    assert!(b.watch_input(lock).expect("lock"));
    assert!(!b.watch_input(InputWatch::Off).expect("unlock"));
}

#[test]
fn capture_and_read_the_window() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let root = read(&*b, &fx, has(Role::Button, "Save"));
    std::thread::sleep(Duration::from_millis(300));
    let whole = b.capture(fx.window(), None).expect("capture");
    assert_eq!(whole.rgba.len(), (whole.width * whole.height * 4) as usize);
    assert!(
        whole.width > 300 && whole.height > 200,
        "{}x{}",
        whole.width,
        whole.height
    );
    let first = &whole.rgba[..4];
    assert!(
        whole.rgba.chunks(4).any(|px| px != first),
        "the picture is one flat color"
    );

    let part = b
        .capture(
            fx.window(),
            Some(Rect {
                x: 10,
                y: 10,
                w: 100,
                h: 50,
            }),
        )
        .expect("capture region");
    assert_eq!((part.width, part.height), (100, 50));

    match b.ocr(fx.window(), None) {
        Ok(lines) => {
            let text: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
            assert!(text.iter().any(|t| t.contains("Save")), "{text:?}");
            let save = find(&root, Role::Button, "Save").bounds.unwrap();
            let line = lines.iter().find(|l| l.text.contains("Save")).unwrap();
            // Roughly where the button is, measured from the window's corner.
            let window = b
                .windows()
                .unwrap()
                .into_iter()
                .find(|w| w.window == fx.window())
                .unwrap();
            let (x, y) = (save.x - window.bounds.x, save.y - window.bounds.y);
            assert!(
                (line.bounds.x - x).abs() < save.w && (line.bounds.y - y).abs() < save.h,
                "{line:?} vs {x},{y}"
            );
        }
        Err(Error::DesktopPermission(why)) => eprintln!("skipped text recognition: {why}"),
        Err(e) => panic!("ocr: {e}"),
    }
    b.release(fx.window());
}

#[test]
fn a_closed_window_is_gone() {
    let _screen = screen();
    let fx = spawn(false);
    let b = backend();
    let window = fx.window();
    b.snapshot(window).expect("snapshot");
    drop(fx);
    assert!(matches!(b.snapshot(window), Err(Error::DesktopWindowGone)));
    assert!(matches!(
        b.act(window, 0, &Action::Invoke),
        Err(Error::DesktopWindowGone)
    ));
    assert!(matches!(
        b.capture(window, None),
        Err(Error::DesktopWindowGone)
    ));
}

fn wait_for(done: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(3);
    while !done() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[allow(unsafe_code)]
fn cursor_pos() -> (i32, i32) {
    let mut point = windows::Win32::Foundation::POINT::default();
    // SAFETY: `point` is a writable local.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
    (point.x, point.y)
}
