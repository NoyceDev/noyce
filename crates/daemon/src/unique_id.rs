//! Clock-based numbers for new IDs, never the same one twice in this process.

use std::sync::Mutex;

static LAST: Mutex<i64> = Mutex::new(0);

/// The time in nanoseconds, or one more than the last answer when the clock has not moved on
/// (macOS counts in microseconds) or went back. Two chats started together must not share an ID.
pub(crate) fn unique_nanos() -> i64 {
    after(
        &LAST,
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
    )
}

fn after(last: &Mutex<i64>, now: i64) -> i64 {
    let mut last = last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *last = now.max(last.saturating_add(1));
    *last
}

/// `prefix` and six digits, for an ID that people see and that branches are named by. `taken` says
/// which ones there are already: six digits alone are not enough to never meet one of them.
pub(crate) fn short_id(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
    // Microseconds, which every clock counts.
    free_id(prefix, unique_nanos() / 1_000, taken)
}

fn free_id(prefix: &str, from: i64, taken: impl Fn(&str) -> bool) -> String {
    let mut number = from.rem_euclid(1_000_000);
    loop {
        let id = format!("{prefix}-{number:06}");
        if !taken(&id) {
            return id;
        }
        number = (number + 1) % 1_000_000;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clock_that_stands_still_or_goes_back_never_gives_a_number_twice() {
        let last = Mutex::new(0);
        assert_eq!(after(&last, 5_000), 5_000);
        assert_eq!(after(&last, 5_000), 5_001);
        assert_eq!(after(&last, 3_000), 5_002);
        assert_eq!(after(&last, 9_000), 9_000);
    }

    #[test]
    fn a_short_id_is_never_one_that_is_there_already() {
        assert_eq!(free_id("plan", 7_000_005, |_| false), "plan-000005");
        let there = ["plan-999999", "plan-000000"];
        assert_eq!(
            free_id("plan", 999_999, |id| there.contains(&id)),
            "plan-000001"
        );
    }
}
