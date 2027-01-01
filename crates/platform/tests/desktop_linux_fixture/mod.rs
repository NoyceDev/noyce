//! A small GTK 3 window in a process of its own, for the Linux desktop tests. It needs what a
//! GTK desktop has anyway: Python, the GTK library and the accessibility service.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use noyce_core::desktop::{WindowInfo, WindowRef};
use noyce_platform::desktop::DesktopBackend;

/// The window title.
pub(crate) const TITLE: &str = "Noyce Desktop Fixture";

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

/// Starts the fixture and waits until the backend lists its window.
pub(crate) fn spawn(backend: &dyn DesktopBackend, wayland: bool, args: &[&str]) -> Fixture {
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/desktop_linux_fixture/fixture.py"
    );
    let mut child = Command::new("python3")
        .arg(script)
        .args(args)
        .env("AT_SPI_BUS_ADDRESS", accessibility_bus())
        .env("GDK_BACKEND", if wayland { "wayland" } else { "x11" })
        .env("GDK_SCALE", "1")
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
        let ours = |w: &&WindowInfo| w.pid == fixture.pid() && w.title == TITLE;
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
