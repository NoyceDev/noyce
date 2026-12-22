//! What the computer runs on, whether somebody is using it, and how much memory is free. A
//! reading the system does not give is `None`, never a guess.

/// Battery state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Power {
    /// Running on battery.
    pub on_battery: Option<bool>,
    /// Has a battery of its own, as laptops do.
    pub has_battery: bool,
}

/// Reads the battery state.
#[must_use]
pub fn power() -> Power {
    os::power()
}

/// Seconds since the last key press or mouse move in this desktop session. Always `None` on
/// Linux, which has no common way to ask.
#[must_use]
pub fn idle_secs() -> Option<u64> {
    os::idle_secs()
}

/// Memory programs can still use, in bytes.
#[must_use]
pub fn available_memory_bytes() -> Option<u64> {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    Some(system.available_memory()).filter(|bytes| *bytes > 0)
}

#[cfg(target_os = "windows")]
mod os {
    #![allow(unsafe_code)]
    use super::Power;

    /// `SYSTEM_POWER_STATUS`.
    #[repr(C)]
    #[derive(Default)]
    struct PowerStatus {
        ac_line: u8,
        battery_flag: u8,
        battery_percent: u8,
        system_flag: u8,
        life_time: u32,
        full_life_time: u32,
    }

    /// `LASTINPUTINFO`.
    #[repr(C)]
    struct LastInput {
        size: u32,
        tick: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemPowerStatus(status: *mut PowerStatus) -> i32;
        fn GetTickCount() -> u32;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(info: *mut LastInput) -> i32;
    }

    const NO_BATTERY: u8 = 128;
    const UNKNOWN: u8 = 255;

    pub(super) fn power() -> Power {
        let mut status = PowerStatus::default();
        // SAFETY: `status` has the layout of SYSTEM_POWER_STATUS and outlives the call.
        if unsafe { GetSystemPowerStatus(&raw mut status) } == 0 {
            return Power::default();
        }
        let flag = status.battery_flag;
        Power {
            on_battery: match status.ac_line {
                0 => Some(true),
                1 => Some(false),
                _ => None,
            },
            has_battery: flag != UNKNOWN && flag & NO_BATTERY == 0,
        }
    }

    pub(super) fn idle_secs() -> Option<u64> {
        let mut info = LastInput {
            size: u32::try_from(size_of::<LastInput>()).ok()?,
            tick: 0,
        };
        // SAFETY: `info` has the layout of LASTINPUTINFO, says its size, and outlives the call.
        if unsafe { GetLastInputInfo(&raw mut info) } == 0 {
            return None;
        }
        // SAFETY: GetTickCount takes nothing and always succeeds.
        let now = unsafe { GetTickCount() };
        // Both wrap around after 49.7 days.
        Some(u64::from(now.wrapping_sub(info.tick)) / 1000)
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::Power;
    use std::process::Command;

    fn run(program: &str, args: &[&str]) -> Option<String> {
        let output = Command::new(program).args(args).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub(super) fn power() -> Power {
        run("/usr/bin/pmset", &["-g", "batt"])
            .map_or_else(Power::default, |text| super::parse_pmset(&text))
    }

    pub(super) fn idle_secs() -> Option<u64> {
        super::parse_ioreg_idle(&run("/usr/sbin/ioreg", &["-c", "IOHIDSystem"])?)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod os {
    use super::Power;

    pub(super) fn power() -> Power {
        super::read_power_supply(std::path::Path::new("/sys/class/power_supply"))
    }

    pub(super) fn idle_secs() -> Option<u64> {
        None
    }
}

/// Reads `pmset -g batt`.
#[cfg(any(target_os = "macos", test))]
fn parse_pmset(text: &str) -> Power {
    let source = text.lines().next().unwrap_or_default();
    Power {
        on_battery: if source.contains("'Battery Power'") {
            Some(true)
        } else if source.contains("'AC Power'") {
            Some(false)
        } else {
            None
        },
        has_battery: text.contains("InternalBattery"),
    }
}

/// Reads the idle time, in nanoseconds, from `ioreg -c IOHIDSystem`.
#[cfg(any(target_os = "macos", test))]
fn parse_ioreg_idle(text: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.contains("\"HIDIdleTime\""))?;
    let nanos: u64 = line.split_once('=')?.1.trim().parse().ok()?;
    Some(nanos / 1_000_000_000)
}

/// Reads Linux's power supply folders. Batteries of a mouse or headset do not count.
#[cfg(any(not(any(target_os = "windows", target_os = "macos")), test))]
fn read_power_supply(root: &std::path::Path) -> Power {
    let Ok(supplies) = std::fs::read_dir(root) else {
        return Power::default();
    };
    let (mut plugged, mut has_battery) = (false, false);
    // `None` once a battery does not say, unless another one is discharging.
    let mut discharging = Some(false);
    for supply in supplies.flatten() {
        let read = |name: &str| {
            let text = std::fs::read_to_string(supply.path().join(name)).unwrap_or_default();
            text.trim().to_owned()
        };
        if read("scope") == "Device" {
            continue;
        }
        if read("type") == "Battery" {
            has_battery = true;
            match read("status").as_str() {
                "Discharging" => discharging = Some(true),
                "Unknown" | "" if discharging == Some(false) => discharging = None,
                _ => {}
            }
        } else {
            plugged |= read("online") == "1";
        }
    }
    Power {
        on_battery: if plugged { Some(false) } else { discharging },
        has_battery,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAPTOP: &str = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1234567)\t82%; discharging; 4:10 remaining present: true\n";

    #[test]
    fn reads_pmset() {
        let on = |on_battery, has_battery| Power {
            on_battery,
            has_battery,
        };
        assert_eq!(parse_pmset(LAPTOP), on(Some(true), true));
        assert_eq!(
            parse_pmset(&LAPTOP.replace("Battery Power", "AC Power")),
            on(Some(false), true)
        );
        assert_eq!(
            parse_pmset("Now drawing from 'AC Power'\n"),
            on(Some(false), false)
        );
        assert_eq!(parse_pmset(""), Power::default());
    }

    #[test]
    fn reads_the_idle_time() {
        let text = "  | {\n  |   \"HIDIdleTime\" = 125000000000\n  |   \"Other\" = 1\n";
        assert_eq!(parse_ioreg_idle(text), Some(125));
        assert_eq!(parse_ioreg_idle("\"HIDIdleTime\" = soon"), None);
        assert_eq!(parse_ioreg_idle(""), None);
    }

    #[test]
    fn reads_linux_power_supplies() {
        let root = tempfile::tempdir().unwrap();
        let put = |supply: &str, files: &[(&str, &str)]| {
            let folder = root.path().join(supply);
            std::fs::create_dir_all(&folder).unwrap();
            for (name, text) in files {
                std::fs::write(folder.join(name), format!("{text}\n")).unwrap();
            }
        };
        let read = || read_power_supply(root.path());
        put(
            "mouse",
            &[
                ("type", "Battery"),
                ("scope", "Device"),
                ("status", "Discharging"),
            ],
        );
        assert_eq!(
            read(),
            Power {
                on_battery: Some(false),
                has_battery: false
            }
        );
        put("BAT0", &[("type", "Battery"), ("status", "Discharging")]);
        put("AC", &[("type", "Mains"), ("online", "0")]);
        assert_eq!(
            read(),
            Power {
                on_battery: Some(true),
                has_battery: true
            }
        );
        put("AC", &[("online", "1")]);
        assert_eq!(
            read(),
            Power {
                on_battery: Some(false),
                has_battery: true
            }
        );
        put("AC", &[("online", "")]);
        put("BAT0", &[("status", "Unknown")]);
        assert_eq!(
            read(),
            Power {
                on_battery: None,
                has_battery: true
            }
        );
        put("BAT0", &[("status", "Full")]);
        assert_eq!(
            read(),
            Power {
                on_battery: Some(false),
                has_battery: true
            }
        );
        assert_eq!(
            read_power_supply(&root.path().join("missing")),
            Power::default()
        );
    }

    #[test]
    fn this_computer_answers() {
        assert!(available_memory_bytes().is_some());
        let _ = (power(), idle_secs());
    }
}
