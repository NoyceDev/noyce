//! The real top-level windows, and whether this is a desktop a person can see.

use std::path::Path;

use noyce_core::desktop::{AppId, Rect, WindowInfo, WindowRef};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
    OpenInputDesktop, UOI_NAME,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GA_ROOT, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE, GetAncestor,
    GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
    IsWindowVisible, WS_EX_TOOLWINDOW, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

use crate::desktop::DesktopSession;

pub(super) fn hwnd(window: WindowRef) -> HWND {
    HWND(window.0 as isize as *mut core::ffi::c_void)
}

pub(super) fn window_ref(hwnd: HWND) -> WindowRef {
    WindowRef(hwnd.0 as isize as u64)
}

pub(super) fn session() -> DesktopSession {
    let mut id = 0u32;
    // SAFETY: plain calls; `id` is a writable local.
    let in_session = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut id) }.is_ok();
    if !in_session || id == 0 {
        return DesktopSession::Unavailable("Noyce runs as a service here, without a desktop.");
    }
    // SAFETY: the handle is checked before use and closed below.
    let Ok(desktop) =
        (unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) })
    else {
        // The lock screen and the security prompt run on a desktop this process cannot open.
        return DesktopSession::Locked;
    };
    let mut name = [0u16; 64];
    let mut needed = 0u32;
    // SAFETY: `name` is a writable buffer of the size given in bytes; `desktop` is open.
    let named = unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            (name.len() * 2) as u32,
            Some(&mut needed),
        )
    };
    // SAFETY: `desktop` was opened above and is not used again.
    let _ = unsafe { CloseDesktop(desktop) };
    let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
    if named.is_ok() && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default") {
        DesktopSession::Available
    } else {
        DesktopSession::Locked
    }
}

fn title(hwnd: HWND) -> String {
    // SAFETY: plain call on a window handle; an invalid one gives 0.
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    // SAFETY: `buf` is writable and its length is passed by the slice.
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..got.max(0) as usize])
}

/// The program file of a process and whether it runs elevated. No access reads as elevated.
fn process(pid: u32) -> (String, bool) {
    // SAFETY: the handle is checked before use and closed below.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return (String::new(), true);
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is writable and `len` holds its size in characters.
    let named = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    let path = if named.is_ok() {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    };
    let elevated = is_elevated(handle).unwrap_or(true);
    // SAFETY: `handle` was opened above and is not used again.
    let _ = unsafe { CloseHandle(handle) };
    (path, elevated)
}

fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is a writable local; the result is checked.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: the buffer is a writable TOKEN_ELEVATION of the size given.
    let got = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    // SAFETY: `token` was opened above and is not used again.
    let _ = unsafe { CloseHandle(token) };
    got.ok()?;
    Some(elevation.TokenIsElevated != 0)
}

pub(super) fn own_elevated() -> bool {
    // SAFETY: the pseudo handle of this process needs no closing.
    is_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false)
}

pub(super) fn bounds(hwnd: HWND) -> Rect {
    let mut r = RECT::default();
    // SAFETY: `r` is a writable local.
    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
    Rect {
        x: r.left,
        y: r.top,
        w: r.right - r.left,
        h: r.bottom - r.top,
    }
}

/// The system program whose windows show Store apps.
const FRAME_HOST: &str = "ApplicationFrameHost.exe";

/// The process of the app shown inside a Store app's frame window.
fn hosted_pid(frame: HWND) -> Option<u32> {
    // SAFETY: plain call that takes any value as a handle.
    let inner = unsafe {
        FindWindowExW(
            Some(frame),
            None,
            windows::core::w!("Windows.UI.Core.CoreWindow"),
            None,
        )
    }
    .ok()?;
    let mut pid = 0u32;
    // SAFETY: `pid` is a writable local.
    unsafe { GetWindowThreadProcessId(inner, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// Whether the topmost window at a screen point is `target` or another window of its program,
/// such as a menu it opened.
pub(super) fn point_in_app(target: HWND, x: i32, y: i32) -> bool {
    let pid_of = |hwnd: HWND| {
        let mut pid = 0u32;
        // SAFETY: `pid` is a writable local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    };
    // SAFETY: plain calls that take any value.
    let top = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    // Every Store app's frame belongs to one shared program: there only the window itself
    // counts, not its process.
    top == target
        || (pid_of(top) != 0
            && pid_of(top) == pid_of(target)
            && class_of(top) != "ApplicationFrameWindow")
}

/// What Noyce knows about a window, or none when it is gone.
pub(super) fn window_info(hwnd: HWND) -> Option<WindowInfo> {
    // SAFETY: plain calls that take any value as a handle.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is a writable local.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let (path, elevated) = process(pid);
    let name_of = |path: &str| {
        let file = Path::new(path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = Path::new(&file)
            .file_stem()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        (file, stem)
    };
    let (mut file, mut app_name) = name_of(&path);
    // Store apps all show in windows of one system program. The app is the program of the
    // window inside; while that is away (a minimized app), the title tells them apart, so that
    // a yes for Calculator is never a yes for Settings.
    if file.eq_ignore_ascii_case(FRAME_HOST) {
        let inner = hosted_pid(hwnd).filter(|inner| *inner != pid);
        let title = title(hwnd);
        (file, app_name) = match inner.map(|inner| name_of(&process(inner).0)) {
            Some((file, stem)) if !file.is_empty() => (file, stem),
            _ => (format!("{FRAME_HOST}:{title}"), title),
        };
    }
    Some(WindowInfo {
        window: window_ref(hwnd),
        app: AppId(file.to_lowercase()),
        app_name,
        title: title(hwnd),
        pid,
        process_started: crate::process_start_time(pid).unwrap_or(0),
        // SAFETY: plain call.
        focused: unsafe { GetForegroundWindow() } == hwnd,
        elevated: elevated && !own_elevated(),
        bounds: bounds(hwnd),
    })
}

fn listed(hwnd: HWND) -> bool {
    // SAFETY: plain calls on a handle EnumWindows just gave.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return false;
        }
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        // Windows of other virtual desktops and suspended store apps are "cloaked".
        let mut cloaked = 0u32;
        let asked = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        asked.is_err() || cloaked == 0
    }
}

extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the pointer to the Vec that `list_windows` passed and still owns; this
    // runs on the same thread, inside its EnumWindows call.
    let found = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    found.push(hwnd);
    true.into()
}

/// Whether `hwnd` belongs to `target`: owned by it, directly or through other windows it owns.
/// A menu or a drop-down list has no owner and belongs to the window in front.
fn belongs_to(hwnd: HWND, target: HWND) -> bool {
    // SAFETY: plain calls on handles EnumWindows just gave; a window that is gone gives null.
    unsafe {
        let owner = GetAncestor(hwnd, GA_ROOTOWNER);
        if owner == target {
            return true;
        }
        if owner != hwnd {
            return false;
        }
        matches!(class_of(hwnd).as_str(), "#32768" | "ComboLBox") && GetForegroundWindow() == target
    }
}

/// The window's class name, empty when it is gone.
fn class_of(hwnd: HWND) -> String {
    let mut class = [0u16; 32];
    // SAFETY: `class` is a writable buffer of the length passed.
    let len = unsafe { GetClassNameW(hwnd, &mut class) }.max(0) as usize;
    String::from_utf16_lossy(&class[..len])
}

/// The other windows a program shows on top of `target`: its dialogs, menus, lists and floating
/// panels, which are not windows to switch to. Another window's dialog is not one of them, nor
/// is a bar the program shows for the whole screen. Back to front.
pub(super) fn on_top_of(target: HWND) -> Vec<HWND> {
    let pid_of = |hwnd: HWND| {
        let mut pid = 0u32;
        // SAFETY: `pid` is a writable local.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    };
    let pid = pid_of(target);
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only uses the pointer during this call, while `found` is alive.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
    let mut over: Vec<HWND> = found
        .into_iter()
        // What is listed behind the target in this front-to-back order lies under it.
        .take_while(|h| *h != target)
        .filter(|h| {
            // SAFETY: plain calls on a handle EnumWindows just gave.
            let shown = unsafe { IsWindowVisible(*h).as_bool() && !IsIconic(*h).as_bool() };
            shown && pid != 0 && pid_of(*h) == pid && !listed(*h) && belongs_to(*h, target)
        })
        .collect();
    over.reverse();
    over
}

/// Every window a person can see and switch to, front to back.
pub(super) fn list_windows() -> Vec<WindowInfo> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `collect` only uses the pointer during this call, while `found` is alive.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut found) as isize)) };
    found
        .into_iter()
        .filter(|h| listed(*h))
        .filter_map(window_info)
        .collect()
}

pub(super) fn minimized(hwnd: HWND) -> bool {
    // SAFETY: plain call.
    unsafe { IsIconic(hwnd) }.as_bool()
}
