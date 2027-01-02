//! A small real window with ordinary controls, for the desktop backend tests on Windows.
//! It runs in a process of its own (this test program, started again), because UI Automation
//! does not serve a client its own process's windows reliably, and Noyce never drives itself.
#![allow(unsafe_code, clippy::zombie_processes)] // the host is reaped in `Drop`

use std::process::{Child, Command};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

pub(crate) const TITLE: &str = "Noyce Desktop Fixture";
const SAVE: i32 = 101;
const PROXY: i32 = 102;
const PASSWORD: i32 = 103;
const CHECK: i32 = 104;
const MODE: i32 = 105;
const LIST: i32 = 106;
const COUNT: i32 = 107;
const PROFILES: i32 = 108;
/// Set in the process that shows the window: `small` or `big`.
pub(crate) const HOST_ENV: &str = "NOYCE_DESKTOP_FIXTURE";

static CLICKS: AtomicU32 = AtomicU32::new(0);

pub(crate) struct Fixture {
    hwnd: isize,
    host: Child,
}

impl Fixture {
    pub(crate) fn window(&self) -> noyce_core::desktop::WindowRef {
        noyce_core::desktop::WindowRef(self.hwnd as u64)
    }

    /// The process that shows the window.
    pub(crate) fn pid(&self) -> u32 {
        self.host.id()
    }

    fn hwnd(&self) -> HWND {
        HWND(self.hwnd as *mut core::ffi::c_void)
    }

    fn child(&self, id: i32) -> HWND {
        // SAFETY: plain call on the fixture's window.
        unsafe { GetDlgItem(Some(self.hwnd()), id) }.expect("fixture control")
    }

    fn text(&self, id: i32) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: WM_GETTEXT copies at most `buf.len()` units into `buf`, across processes.
        let len = unsafe {
            SendMessageW(
                self.child(id),
                WM_GETTEXT,
                Some(WPARAM(buf.len())),
                Some(LPARAM(buf.as_mut_ptr() as isize)),
            )
        };
        String::from_utf16_lossy(&buf[..len.0.max(0) as usize])
    }

    /// How often Save was pressed.
    pub(crate) fn clicks(&self) -> u32 {
        let text = self.text(COUNT);
        text.split(' ')
            .nth(1)
            .and_then(|n| n.parse().ok())
            .expect("count")
    }

    /// Ticks or clears the checkbox, as the app itself would.
    pub(crate) fn set_check(&self, on: bool) {
        // SAFETY: sends a message to a control of the fixture.
        unsafe {
            SendMessageW(
                self.child(CHECK),
                BM_SETCHECK,
                Some(WPARAM(usize::from(on))),
                None,
            )
        };
    }

    /// The text in the proxy address field.
    pub(crate) fn proxy_text(&self) -> String {
        self.text(PROXY)
    }

    /// Gives the proxy address field the keyboard focus.
    pub(crate) fn focus_proxy(&self) {
        // SAFETY: posts to the fixture's window; its own thread sets the focus.
        unsafe { PostMessageW(Some(self.hwnd()), WM_APP, WPARAM(0), LPARAM(0)) }.expect("post");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // SAFETY: asks the fixture's window to close; its process then ends.
        let _ = unsafe { PostMessageW(Some(self.hwnd()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let until = Instant::now() + Duration::from_secs(3);
        while matches!(self.host.try_wait(), Ok(None)) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.host.kill();
        let _ = self.host.wait();
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: a window procedure: every call is on the window's own thread with the
    // arguments the system passed.
    unsafe {
        match msg {
            WM_COMMAND
                if (wparam.0 & 0xffff) as i32 == SAVE && (wparam.0 >> 16) as u32 == BN_CLICKED =>
            {
                let n = CLICKS.fetch_add(1, Ordering::SeqCst) + 1;
                let text: Vec<u16> = format!("Saved {n} times\0").encode_utf16().collect();
                if let Ok(count) = GetDlgItem(Some(hwnd), COUNT) {
                    let _ = SetWindowTextW(count, PCWSTR(text.as_ptr()));
                }
                LRESULT(0)
            }
            WM_APP => {
                if let Ok(edit) = GetDlgItem(Some(hwnd), PROXY) {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(edit));
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn control(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    style: u32,
    rect: (i32, i32, i32, i32),
    id: i32,
) -> HWND {
    // SAFETY: creates a child of a window this thread owns; the strings are static.
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            text,
            WINDOW_STYLE(style) | WS_CHILD | WS_VISIBLE,
            rect.0,
            rect.1,
            rect.2,
            rect.3,
            Some(parent),
            Some(HMENU(id as isize as *mut core::ffi::c_void)),
            None,
            None,
        )
    }
    .expect("fixture control")
}

fn build(big: bool) -> HWND {
    // SAFETY: registers a class and creates windows on this thread; all strings are static.
    unsafe {
        let instance = GetModuleHandleW(None).expect("module");
        let class = w!("NoyceDesktopFixture");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: class,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(16 as *mut core::ffi::c_void),
            ..WNDCLASSW::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!("Noyce Desktop Fixture"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            120,
            120,
            520,
            if big { 600 } else { 360 },
            None,
            None,
            Some(instance.into()),
            None,
        )
        .expect("fixture window");
        let tab = WS_TABSTOP.0;
        control(
            hwnd,
            w!("BUTTON"),
            w!("Save"),
            tab | BS_PUSHBUTTON as u32,
            (20, 20, 120, 32),
            SAVE,
        );
        control(
            hwnd,
            w!("STATIC"),
            w!("Saved 0 times"),
            0,
            (160, 26, 200, 20),
            COUNT,
        );
        control(
            hwnd,
            w!("STATIC"),
            w!("Proxy address"),
            0,
            (20, 70, 120, 20),
            0,
        );
        control(
            hwnd,
            w!("EDIT"),
            w!(""),
            tab | WS_BORDER.0 | ES_AUTOHSCROLL as u32,
            (150, 66, 300, 26),
            PROXY,
        );
        control(hwnd, w!("STATIC"), w!("Password"), 0, (20, 110, 120, 20), 0);
        control(
            hwnd,
            w!("EDIT"),
            w!("hunter2"),
            tab | WS_BORDER.0 | ES_PASSWORD as u32,
            (150, 106, 300, 26),
            PASSWORD,
        );
        control(
            hwnd,
            w!("BUTTON"),
            w!("Use a proxy server"),
            tab | BS_AUTOCHECKBOX as u32,
            (20, 150, 240, 24),
            CHECK,
        );
        control(hwnd, w!("STATIC"), w!("Mode"), 0, (20, 194, 120, 20), 0);
        let mode = control(
            hwnd,
            w!("COMBOBOX"),
            w!(""),
            tab | CBS_DROPDOWNLIST as u32 | WS_VSCROLL.0,
            (150, 190, 200, 200),
            MODE,
        );
        for item in [w!("Auto"), w!("Manual")] {
            SendMessageW(
                mode,
                CB_ADDSTRING,
                None,
                Some(LPARAM(item.as_ptr() as isize)),
            );
        }
        SendMessageW(mode, CB_SETCURSEL, Some(WPARAM(0)), None);
        let profiles = control(
            hwnd,
            w!("LISTBOX"),
            w!(""),
            tab | WS_BORDER.0 | LBS_NOTIFY as u32,
            (20, 226, 200, 60),
            PROFILES,
        );
        for item in [w!("Home"), w!("Work"), w!("Travel")] {
            SendMessageW(
                profiles,
                LB_ADDSTRING,
                None,
                Some(LPARAM(item.as_ptr() as isize)),
            );
        }
        if big {
            let list = control(
                hwnd,
                w!("LISTBOX"),
                w!(""),
                tab | WS_BORDER.0 | WS_VSCROLL.0,
                (20, 300, 440, 200),
                LIST,
            );
            for i in 0..3_000 {
                let text: Vec<u16> = format!("Row {i}\0").encode_utf16().collect();
                SendMessageW(
                    list,
                    LB_ADDSTRING,
                    None,
                    Some(LPARAM(text.as_ptr() as isize)),
                );
            }
        }
        hwnd
    }
}

/// Shows the window and serves it until it is closed. Runs in the host process.
pub(crate) fn host(big: bool) {
    let hwnd = build(big);
    let mut msg = MSG::default();
    // SAFETY: the message loop of the window this thread just made.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Tab and the like, as in a dialog.
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

/// Opens the fixture window in a process of its own. `big` adds a list of 3,000 rows.
pub(crate) fn spawn(big: bool) -> Fixture {
    let host = Command::new(std::env::current_exe().expect("test program"))
        .args(["--exact", "fixture_host", "--ignored", "--nocapture"])
        .env(HOST_ENV, if big { "big" } else { "small" })
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("start the fixture");
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let mut found = None;
        let mut after = None;
        // SAFETY: plain window lookups; `pid` is a writable local.
        unsafe {
            while let Ok(hwnd) = FindWindowExW(None, after, w!("NoyceDesktopFixture"), None) {
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if pid == host.id() && IsWindowVisible(hwnd).as_bool() {
                    found = Some(hwnd);
                    break;
                }
                after = Some(hwnd);
            }
        }
        if let Some(hwnd) = found {
            return Fixture {
                hwnd: hwnd.0 as isize,
                host,
            };
        }
        assert!(Instant::now() < until, "the fixture window did not open");
        std::thread::sleep(Duration::from_millis(20));
    }
}
