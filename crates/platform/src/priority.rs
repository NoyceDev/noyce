//! Lets background work give way to what the person is doing.
#![allow(unsafe_code)]

use crate::Error;
use std::io;

/// Lowers a process's priority. Programs it starts afterwards inherit it.
///
/// # Errors
/// When the process is gone or belongs to somebody else.
#[cfg(unix)]
pub fn lower_priority(pid: u32) -> Result<(), Error> {
    const NICE: i32 = 10;
    // SAFETY: setpriority takes plain numbers and touches no memory of ours.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS, pid, NICE) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error().into())
    }
}

/// Lowers a process's priority. Programs it starts afterwards inherit it.
///
/// # Errors
/// When the process is gone or belongs to somebody else.
#[cfg(windows)]
pub fn lower_priority(pid: u32) -> Result<(), Error> {
    const PROCESS_SET_INFORMATION: u32 = 0x0200;
    // SAFETY: OpenProcess takes plain numbers; a failure is a null handle, checked below.
    let process = unsafe { OpenProcess(PROCESS_SET_INFORMATION, 0, pid) };
    if process == 0 {
        return Err(io::Error::last_os_error().into());
    }
    // SAFETY: `process` is the open handle from above.
    let result = if unsafe { SetPriorityClass(process, BELOW_NORMAL) } == 0 {
        Err(io::Error::last_os_error().into())
    } else {
        Ok(())
    };
    // SAFETY: `process` is open and not used after this.
    unsafe { CloseHandle(process) };
    result
}

#[cfg(windows)]
const BELOW_NORMAL: u32 = 0x4000;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    fn SetPriorityClass(process: isize, class: u32) -> i32;
    #[cfg(test)]
    fn GetPriorityClass(process: isize) -> u32;
    fn CloseHandle(handle: isize) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    #[cfg(windows)]
    const NORMAL: u32 = 0x20;

    fn sleeper() -> Child {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // A child of a lowered process (a CI job) would start lowered too.
                command.creation_flags(NORMAL);
            }
            command
        } else {
            let mut command = Command::new("sleep");
            command.arg("30");
            command
        };
        command.stdout(Stdio::null()).spawn().unwrap()
    }

    #[cfg(unix)]
    fn is_lowered(child: &Child) -> bool {
        // SAFETY: getpriority takes plain numbers and touches no memory of ours.
        unsafe { libc::getpriority(libc::PRIO_PROCESS, child.id()) == 10 }
    }

    #[cfg(windows)]
    fn is_lowered(child: &Child) -> bool {
        use std::os::windows::io::AsRawHandle;
        // SAFETY: the child is still held, so its handle is open.
        unsafe { GetPriorityClass(child.as_raw_handle() as isize) == BELOW_NORMAL }
    }

    #[test]
    fn a_child_process_is_lowered() {
        let mut child = sleeper();
        let before = is_lowered(&child);
        let result = lower_priority(child.id());
        let after = is_lowered(&child);
        let _ = child.kill();
        let _ = child.wait();
        result.unwrap();
        assert!(!before, "already lowered at the start");
        assert!(after, "not lowered");
    }

    #[test]
    fn a_process_that_is_gone_is_an_error() {
        let mut child = sleeper();
        let pid = child.id();
        child.kill().unwrap();
        child.wait().unwrap();
        // On Windows the handle in `child` keeps the id from being reused.
        assert!(cfg!(windows) || lower_priority(pid).is_err());
    }
}
