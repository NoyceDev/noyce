//! What the person's own key press or click means while an agent has the screen: nothing,
//! something the agent should pause for, or stop; and whether it is held back from the apps.
//! One rule for every system, with no system call, so its tests run anywhere. Each backend
//! turns its system's events into [`Event`] and says which of them are Noyce's own.

use noyce_core::desktop::Rect;

/// One thing the mouse or keyboard did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Event {
    /// A key went down. Only "is it Esc" is kept.
    KeyDown { esc: bool },
    /// A mouse button went down, or the wheel turned, at this point of the screen.
    Press { x: i32, y: i32 },
    /// The pointer moved, or a key or button was let go.
    Other,
}

/// What an event means for a running agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Noyce's own input.
    None,
    /// The person did something.
    User,
    /// The person pressed Esc or clicked the Stop bar.
    Stop,
}

/// Sorts an event: what it means, and whether it is held back from the apps. `own` says the
/// event is one Noyce sent itself.
///
/// While locked, only presses are held back. Letting go of a key or button always goes
/// through, so nothing the person was holding when the lock began stays stuck, and the
/// pointer stays free so Stop can be reached.
pub(super) fn classify(
    locked: bool,
    stop_area: Option<Rect>,
    own: bool,
    event: Event,
) -> (Effect, bool) {
    if own {
        return (Effect::None, false);
    }
    match event {
        Event::KeyDown { esc: true } => (Effect::Stop, locked),
        Event::KeyDown { esc: false } => (Effect::User, locked),
        // A click on the Stop bar stops here, whatever becomes of the click in the bar itself.
        Event::Press { x, y } if locked && stop_area.is_some_and(|a| a.contains(x, y)) => {
            (Effect::Stop, false)
        }
        Event::Press { .. } => (Effect::User, locked),
        Event::Other => (Effect::User, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Event = Event::KeyDown { esc: false };
    const ESC: Event = Event::KeyDown { esc: true };
    const CLICK: Event = Event::Press { x: 50, y: 50 };
    const AREA: Option<Rect> = Some(Rect {
        x: 40,
        y: 40,
        w: 20,
        h: 20,
    });

    #[test]
    fn own_input_is_never_the_persons_and_never_held() {
        for locked in [false, true] {
            for event in [KEY, ESC, CLICK, Event::Other] {
                assert_eq!(classify(locked, AREA, true, event), (Effect::None, false));
            }
        }
    }

    #[test]
    fn watching_lets_everything_through() {
        assert_eq!(classify(false, AREA, false, KEY), (Effect::User, false));
        assert_eq!(classify(false, AREA, false, CLICK), (Effect::User, false));
        assert_eq!(classify(false, AREA, false, ESC), (Effect::Stop, false));
    }

    #[test]
    fn the_lock_holds_presses_but_not_stop_releases_or_the_pointer() {
        assert_eq!(classify(true, AREA, false, KEY), (Effect::User, true));
        // Esc is held back from the app and stops the run.
        assert_eq!(classify(true, AREA, false, ESC), (Effect::Stop, true));
        // A click on Stop goes through; one beside it does not.
        assert_eq!(classify(true, AREA, false, CLICK), (Effect::Stop, false));
        let beside = Event::Press { x: 61, y: 50 };
        assert_eq!(classify(true, AREA, false, beside), (Effect::User, true));
        assert_eq!(classify(true, None, false, CLICK), (Effect::User, true));
        // Moving, and letting go of what was held, always goes through.
        assert_eq!(
            classify(true, AREA, false, Event::Other),
            (Effect::User, false)
        );
    }
}
