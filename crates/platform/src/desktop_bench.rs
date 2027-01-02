//! What the desktop benchmark (`noyce evals desktop`) needs from the system: starting an app by
//! its id, the registry values a case sets and checks, and what a process uses.

use std::process::Command;

use sysinfo::{CpuRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::Error;

/// The command that opens the app with this id, as in a benchmark case. Windows starts some apps
/// through another program, so the app itself is not always a child of the command.
#[must_use]
pub fn app_command(app: &str, args: &[String]) -> Command {
    #[cfg(target_os = "windows")]
    let (program, first) = match app {
        "systemsettings.exe" => ("explorer.exe", Some("ms-settings:")),
        "time.exe" => ("explorer.exe", Some("ms-clock:")),
        "calculatorapp.exe" => ("calc.exe", None),
        other => (other, None),
    };
    #[cfg(target_os = "macos")]
    let (program, first) = ("open", Some(app));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let (program, first) = (app, None::<&str>);
    // No console window for the starter; the app's own window is not a console.
    let mut command = crate::executables::background_command(program);
    #[cfg(target_os = "macos")]
    command.arg("-b");
    command.args(first).args(args);
    command
}

/// Asks a window to close, as its close button would. Where the system has no such request for
/// another program's window, nothing happens.
pub fn close_window(window: noyce_core::desktop::WindowRef) {
    registry::close(window.0);
}

/// A `REG_DWORD` of the person's own registry (`HKCU\...`); `None` when there is none.
///
/// # Errors
/// Fails for another root, a value of another type, or when the system refuses. Never answers
/// `None` for a value it could not read: the caller would delete it when putting it back.
pub fn registry_dword(key: &str, name: &str) -> Result<Option<u32>, Error> {
    registry::read(own_key(key)?, name)
}

/// Sets a `REG_DWORD` of the person's own registry (`HKCU\...`); `None` removes it.
///
/// # Errors
/// Fails for another root, or when the system refuses.
pub fn set_registry_dword(key: &str, name: &str, value: Option<u32>) -> Result<(), Error> {
    registry::write(own_key(key)?, name, value)
}

fn own_key(key: &str) -> Result<&str, Error> {
    key.strip_prefix(r"HKCU\").ok_or_else(|| {
        std::io::Error::other(format!("only HKCU registry keys are used, not {key}")).into()
    })
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
mod registry {
    /// Posts the close request to a window; a window that is gone ignores it.
    pub(super) fn close(window: u64) {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        let hwnd = HWND(window as isize as *mut core::ffi::c_void);
        // SAFETY: a message to any handle value; a stale one is refused by the system.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
    use windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RegDeleteKeyValueW, RegGetValueW,
        RegSetKeyValueW,
    };
    use windows::core::HSTRING;

    use crate::Error;

    fn done(code: WIN32_ERROR) -> Result<(), Error> {
        if code == ERROR_SUCCESS {
            return Ok(());
        }
        let code = i32::try_from(code.0).unwrap_or(i32::MAX);
        Err(std::io::Error::from_raw_os_error(code).into())
    }

    pub(super) fn read(key: &str, name: &str) -> Result<Option<u32>, Error> {
        let mut value = 0_u32;
        let mut size = 4_u32;
        // SAFETY: `value` and `size` outlive the call and `size` is the size of `value`.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut value).cast()),
                Some(&raw mut size),
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        done(code).map(|()| Some(value))
    }

    pub(super) fn write(key: &str, name: &str, value: Option<u32>) -> Result<(), Error> {
        let (key, name) = (HSTRING::from(key), HSTRING::from(name));
        let Some(value) = value else {
            // SAFETY: both strings outlive the call.
            let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &key, &name) };
            return if code == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                done(code)
            };
        };
        // SAFETY: the strings and `value` outlive the call, and the size given is that of `value`.
        done(unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                REG_DWORD.0,
                Some((&raw const value).cast()),
                4,
            )
        })
    }
}

#[cfg(not(target_os = "windows"))]
mod registry {
    pub(super) fn close(_window: u64) {}

    use crate::Error;

    pub(super) fn read(_key: &str, _name: &str) -> Result<Option<u32>, Error> {
        Err(std::io::Error::other("only Windows has a registry").into())
    }

    pub(super) fn write(_key: &str, _name: &str, _value: Option<u32>) -> Result<(), Error> {
        Err(std::io::Error::other("only Windows has a registry").into())
    }
}

/// Watches what one process uses.
pub struct ProcessMeter {
    system: System,
    pid: Pid,
}

impl ProcessMeter {
    /// A meter of the process with this id.
    #[must_use]
    pub fn new(pid: u32) -> Self {
        let mut system = System::new();
        // Without the list of processors the use of a process always reads as 0.
        system.refresh_cpu_list(CpuRefreshKind::nothing());
        let mut meter = Self {
            system,
            pid: Pid::from_u32(pid),
        };
        // Use is counted between two reads, so the first one here only starts the count.
        let _ = meter.read();
        meter
    }

    /// Processor use since the last read, in percent of one core, and the memory in bytes. `None`
    /// when the process is gone. Reads less than a fifth of a second apart repeat the last use.
    pub fn read(&mut self) -> Option<(f32, u64)> {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[self.pid]),
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        self.system
            .process(self.pid)
            .map(|process| (process.cpu_usage(), process.memory()))
    }
}
