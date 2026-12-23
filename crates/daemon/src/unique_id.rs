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
}
