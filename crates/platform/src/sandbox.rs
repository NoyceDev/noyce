//! Whether Antigravity's command sandbox (`agy --sandbox`) can run on this computer. Where it
//! cannot, Antigravity asks before every command even at Trust fully; Noyce only says so.
#![allow(unsafe_code)]

use std::sync::OnceLock;

/// `false` on Windows before 11 24H2 (build 26100) and on Linux that blocks unprivileged user
/// namespaces; `true` elsewhere and when it cannot be told. Read once.
#[must_use]
pub fn agy_sandbox_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(check)
}

#[cfg(windows)]
fn check() -> bool {
    windows_build().is_none_or(noyce_core::agent_cli::windows_has_agy_sandbox)
}

#[cfg(target_os = "linux")]
fn check() -> bool {
    let read = |file: &str| std::fs::read_to_string(file).unwrap_or_default();
    !noyce_core::agent_cli::userns_blocked(&format!(
        "{},{},{}",
        read("/proc/sys/kernel/unprivileged_userns_clone").trim(),
        read("/proc/sys/user/max_user_namespaces").trim(),
        read("/proc/sys/kernel/apparmor_restrict_unprivileged_userns").trim(),
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn check() -> bool {
    true
}

/// The Windows build number, as the kernel reports it (no compatibility shims).
#[cfg(windows)]
fn windows_build() -> Option<u32> {
    #[repr(C)]
    struct OsVersionInfo {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfo) -> i32;
    }
    let mut info = OsVersionInfo {
        size: u32::try_from(std::mem::size_of::<OsVersionInfo>()).ok()?,
        major: 0,
        minor: 0,
        build: 0,
        platform: 0,
        service_pack: [0; 128],
    };
    // SAFETY: `info` is an OSVERSIONINFOW with its size field set; RtlGetVersion only writes into
    // it and returns STATUS_SUCCESS (0) when it did.
    (unsafe { RtlGetVersion(&raw mut info) } == 0).then_some(info.build)
}

#[cfg(test)]
mod tests {
    /// This computer's answer follows the same rule the scans of WSL distros and SSH machines use.
    #[test]
    fn this_computer_is_checked_like_every_other_place() {
        #[cfg(windows)]
        {
            let build = super::windows_build().expect("build");
            assert!(build > 0);
            assert_eq!(
                super::agy_sandbox_available(),
                noyce_core::agent_cli::windows_has_agy_sandbox(build)
            );
        }
        #[cfg(not(windows))]
        assert_eq!(super::agy_sandbox_available(), super::check());
    }
}
