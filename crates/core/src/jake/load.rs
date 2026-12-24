//! Whether the computer has room for another step.

use super::{JakeSettings, WaitReason};

/// The computer's state before a step. A reading the system does not give is `None` and holds
/// nothing back.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadSnapshot {
    /// Memory that can be used, in bytes.
    pub available_memory: Option<u64>,
    /// Free disk where worktrees go, in bytes.
    pub free_disk: Option<u64>,
    /// On battery.
    pub on_battery: Option<bool>,
    /// Seconds since the last key press or mouse move.
    pub idle_secs: Option<u64>,
    /// Has a battery.
    pub is_laptop: bool,
    /// Steps running now.
    pub running_steps: u8,
    /// Worktrees Jake has.
    pub jake_worktrees: u32,
}

/// Whether a step may start now, or what it waits for. `urgent` skips waiting for the person.
///
/// # Errors
/// The first thing the step has to wait for.
pub fn may_start_step(
    load: &LoadSnapshot,
    settings: &JakeSettings,
    urgent: bool,
) -> Result<(), WaitReason> {
    let short = |reading: Option<u64>, needed| reading.is_some_and(|left| left < needed);
    if short(load.available_memory, settings.min_free_memory_bytes) {
        return Err(WaitReason::Memory);
    }
    if short(load.free_disk, settings.min_free_disk_bytes) {
        return Err(WaitReason::Disk);
    }
    if load.jake_worktrees >= settings.max_worktrees {
        return Err(WaitReason::Answers);
    }
    if load.running_steps >= settings.concurrency {
        return Err(WaitReason::Concurrency);
    }
    let in_use = short(load.idle_secs, settings.user_active_secs);
    if load.is_laptop && load.on_battery == Some(true) && in_use && !urgent {
        return Err(WaitReason::UserActive);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn roomy() -> LoadSnapshot {
        LoadSnapshot {
            available_memory: Some(8 * GIB),
            free_disk: Some(100 * GIB),
            on_battery: Some(false),
            idle_secs: Some(1),
            is_laptop: true,
            running_steps: 0,
            jake_worktrees: 0,
        }
    }

    fn check(load: LoadSnapshot) -> Result<(), WaitReason> {
        may_start_step(&load, &JakeSettings::default(), false)
    }

    #[test]
    fn a_step_waits_for_what_is_short() {
        assert_eq!(check(roomy()), Ok(()));
        for (load, reason) in [
            (
                LoadSnapshot {
                    available_memory: Some(2 * GIB - 1),
                    ..roomy()
                },
                WaitReason::Memory,
            ),
            (
                LoadSnapshot {
                    free_disk: Some(5 * GIB - 1),
                    ..roomy()
                },
                WaitReason::Disk,
            ),
            (
                LoadSnapshot {
                    jake_worktrees: 5,
                    ..roomy()
                },
                WaitReason::Answers,
            ),
            (
                LoadSnapshot {
                    running_steps: 1,
                    ..roomy()
                },
                WaitReason::Concurrency,
            ),
        ] {
            assert_eq!(check(load), Err(reason));
        }
        let exact = LoadSnapshot {
            available_memory: Some(2 * GIB),
            free_disk: Some(5 * GIB),
            ..roomy()
        };
        assert_eq!(check(exact), Ok(()));
    }

    #[test]
    fn a_laptop_on_battery_waits_while_it_is_used() {
        let used = LoadSnapshot {
            on_battery: Some(true),
            ..roomy()
        };
        assert_eq!(check(used), Err(WaitReason::UserActive));
        assert_eq!(
            may_start_step(&used, &JakeSettings::default(), true),
            Ok(())
        );
        assert_eq!(
            check(LoadSnapshot {
                idle_secs: Some(120),
                ..used
            }),
            Ok(())
        );
        assert_eq!(
            check(LoadSnapshot {
                is_laptop: false,
                ..used
            }),
            Ok(()),
            "a server never waits"
        );
    }

    #[test]
    fn unknown_readings_hold_nothing_back() {
        assert_eq!(
            check(LoadSnapshot {
                is_laptop: true,
                ..LoadSnapshot::default()
            }),
            Ok(())
        );
        let battery = LoadSnapshot {
            on_battery: Some(true),
            idle_secs: None,
            ..roomy()
        };
        assert_eq!(check(battery), Ok(()));
    }
}
