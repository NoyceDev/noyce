//! A small GTK 3 window in a process of its own, for the Linux desktop tests. It needs what a
//! GTK desktop has anyway: Python, the GTK library and the accessibility service. A second
//! window is made with Qt (PyQt5), which describes itself in its own way.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use noyce_core::desktop::{WindowInfo, WindowRef};
use noyce_platform::desktop::DesktopBackend;

/// The title of the GTK window.
pub(crate) const TITLE: &str = "Noyce Desktop Fixture";
/// The title of the Qt window.
pub(crate) const QT_TITLE: &str = "Noyce Qt Fixture";

/// What the window's controls hold, as the app itself sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Inside {
    pub(crate) clicks: u32,
    pub(crate) checked: bool,
    /// How far the log is scrolled down.
    pub(crate) scrolled: u32,
    pub(crate) password: String,
    pub(crate) proxy: String,
}

pub(crate) struct Fixture {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    window: WindowRef,
}

impl Fixture {
    pub(crate) fn window(&self) -> WindowRef {
        self.window
    }

    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Sends a command without waiting for it.
    pub(crate) fn send(&mut self, command: &str) {
        writeln!(self.stdin, "{command}").expect("fixture listens");
        self.stdin.flush().expect("fixture listens");
    }

    /// Sends a command and reads what the window holds after it.
    pub(crate) fn tell(&mut self, command: &str) -> Inside {
        self.send(command);
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.stdout.read_line(&mut line).expect("fixture answers");
            assert!(read > 0, "the fixture ended");
            let Some(rest) = line.trim_end_matches('\n').strip_prefix("state ") else {
                continue;
            };
            let parts: Vec<&str> = rest.splitn(5, '|').collect();
            let [clicks, checked, scrolled, password, proxy] = parts.as_slice() else {
                panic!("fixture said {line:?}");
            };
            return Inside {
                clicks: clicks.parse().expect("number"),
                checked: *checked == "1",
                scrolled: scrolled.parse().expect("number"),
                password: (*password).to_owned(),
                proxy: (*proxy).to_owned(),
            };
        }
    }

    pub(crate) fn inside(&mut self) -> Inside {
        self.tell("look")
    }

    /// Waits until the app itself sees `ready`, and gives what it then holds.
    pub(crate) fn until(&mut self, ready: impl Fn(&Inside) -> bool) -> Inside {
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            let now = self.inside();
            if ready(&now) || Instant::now() > until {
                return now;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The accessibility bus of this session. GTK looks at the display for it first, where an
/// earlier session may have left its own.
fn accessibility_bus() -> String {
    zbus::block_on(async {
        let reply = zbus::Connection::session()
            .await?
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some("org.a11y.Bus"),
                "GetAddress",
                &(),
            )
            .await?;
        reply.body().deserialize::<String>()
    })
    .expect("accessibility bus")
}

/// Starts the GTK window and waits until the backend lists it.
pub(crate) fn spawn(backend: &dyn DesktopBackend, wayland: bool, args: &[&str]) -> Fixture {
    let mut command = python("fixture.py");
    command
        .args(args)
        .env("AT_SPI_BUS_ADDRESS", accessibility_bus())
        .env("GDK_BACKEND", if wayland { "wayland" } else { "x11" })
        .env("GDK_SCALE", "1");
    start(backend, command, TITLE)
}

/// What a Qt app is told about describing its controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QtTold {
    /// What the desktop says: its accessibility setting, as the app starts. Qt 5.15.3 (Ubuntu
    /// 22.04) heeds it; Qt 5.15.13 (Ubuntu 24.04) describes itself whatever it says.
    ByTheDesktop,
    /// Qt's own variable, which makes it describe itself whatever the desktop says.
    AlwaysOn,
    /// Nothing: it cannot reach the session bus, and so not the accessibility bus either.
    CutOff,
}

/// Starts the Qt window, on X11, and waits until the backend lists it. Qt finds the
/// accessibility bus through the session bus.
pub(crate) fn spawn_qt(backend: &dyn DesktopBackend, told: QtTold) -> Fixture {
    const ALWAYS_ON: &str = "QT_LINUX_ACCESSIBILITY_ALWAYS_ON";
    let mut command = python("qt_fixture.py");
    command
        .env_remove("AT_SPI_BUS_ADDRESS")
        .env_remove(ALWAYS_ON)
        .env("QT_QPA_PLATFORM", "xcb")
        .env("QT_SCALE_FACTOR", "1");
    match told {
        QtTold::ByTheDesktop => {}
        QtTold::AlwaysOn => {
            command.env(ALWAYS_ON, "1");
        }
        QtTold::CutOff => {
            command.env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent");
        }
    }
    start(backend, command, QT_TITLE)
}

fn python(script: &str) -> Command {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/desktop_linux_fixture");
    let mut command = Command::new("python3");
    command.arg(std::path::Path::new(folder).join(script));
    command
}

fn start(backend: &dyn DesktopBackend, mut command: Command, title: &str) -> Fixture {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("python3");
    let stdin = child.stdin.take().expect("piped");
    let stdout = BufReader::new(child.stdout.take().expect("piped"));
    let mut fixture = Fixture {
        child,
        stdin,
        stdout,
        window: WindowRef(0),
    };
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        let listed = backend.windows().expect("windows");
        let ours = |w: &&WindowInfo| w.pid == fixture.pid() && w.title == title;
        if let Some(found) = listed.iter().find(ours) {
            fixture.window = found.window;
            return fixture;
        }
        assert!(
            Instant::now() < until,
            "the fixture window never showed up: {listed:#?}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}
