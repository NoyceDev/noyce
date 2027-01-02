//! Which other windows of a program belong in a picture of one of its windows: the menu, list,
//! sheet or dialog it shows on top. The rule of the Windows backend (`windows/list.rs`), for the
//! systems where the list of windows has to be put together first.

use noyce_core::desktop::Rect;

/// A window on the screen, as much of it as the rule needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Stacked {
    /// The system's number for it.
    pub(super) id: u64,
    /// The process behind it, 0 when unknown.
    pub(super) pid: u32,
    /// Where it is on the screen.
    pub(super) bounds: Rect,
    /// Drawn now: not minimized, hidden or on another workspace.
    pub(super) shown: bool,
    /// The window it says it belongs to, as a dialog does. One that is not in the list (the
    /// screen, a hidden window that stands for the whole app) counts as none.
    pub(super) owner: Option<u64>,
    /// A window to switch to, not a menu, a list or a sheet.
    pub(super) listed: bool,
}

/// The windows drawn on top of `target` in a picture of it, back to front. `stack` is every
/// window, front to back.
///
/// They are of the same process, shown, in front of the target and over some part of it, and
/// they belong to it: owned by it, directly or through other windows it owns, or with no owner
/// at all (a menu, a drop-down list, a sheet) while the target is the window of its program in
/// front. Another window of the program is not one of them, nor is what belongs to that one.
pub(super) fn on_top_of(stack: &[Stacked], target: u64) -> Vec<Stacked> {
    let Some(at) = stack.iter().position(|w| w.id == target) else {
        return Vec::new();
    };
    let base = stack[at];
    let ours = |w: &Stacked| w.shown && base.pid != 0 && w.pid == base.pid;
    let meets = |w: &Stacked| {
        let (a, b) = (w.bounds, base.bounds);
        let within = |from: i32, size: i32, other: i32, other_size: i32| {
            size > 0 && from < other.saturating_add(other_size) && other < from.saturating_add(size)
        };
        within(a.x, a.w, b.x, b.w) && within(a.y, a.h, b.y, b.h)
    };
    let belongs = |from: usize| {
        let (mut root, mut steps) = (from, 0);
        let owner = |of: usize| {
            let owner = stack[of].owner?;
            stack.iter().position(|w| w.id == owner)
        };
        while let Some(next) = owner(root) {
            steps += 1;
            // Owners that go in a circle lead nowhere.
            if next == at || steps > stack.len() {
                return next == at;
            }
            root = next;
        }
        // No owner: it is of the program's window in front, which the target has to be.
        let between = stack.get(root + 1..at).unwrap_or_default();
        root < at && !stack[root].listed && !between.iter().any(|w| w.listed && ours(w))
    };
    let mut over: Vec<Stacked> = (0..at)
        .filter(|i| ours(&stack[*i]) && meets(&stack[*i]) && belongs(*i))
        .map(|i| stack[i])
        .collect();
    over.reverse();
    over
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: u64 = 1;

    /// A shown window of process 7 that covers the screen's top left corner.
    fn window(id: u64) -> Stacked {
        Stacked {
            id,
            pid: 7,
            bounds: Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            shown: true,
            owner: None,
            listed: true,
        }
    }

    /// A menu, a list or a sheet: nothing to switch to.
    fn popup(id: u64) -> Stacked {
        Stacked {
            listed: false,
            ..window(id)
        }
    }

    fn owned(id: u64, owner: u64) -> Stacked {
        Stacked {
            owner: Some(owner),
            ..window(id)
        }
    }

    fn ids(stack: &[Stacked]) -> Vec<u64> {
        on_top_of(stack, TARGET).iter().map(|w| w.id).collect()
    }

    #[test]
    fn what_the_window_owns_and_its_open_menu_are_drawn_back_to_front() {
        // A panel of the window, an open menu above it and that menu's second level.
        let panel = Stacked {
            listed: false,
            ..owned(2, TARGET)
        };
        let submenu = Stacked {
            owner: Some(3),
            ..popup(4)
        };
        let other_app = Stacked {
            pid: 8,
            ..window(9)
        };
        let stack = [
            submenu,
            popup(3),
            other_app,
            panel,
            window(TARGET),
            popup(5),
        ];
        assert_eq!(ids(&stack), [2, 3, 4]);
        // A dialog of a dialog of the window is the window's too.
        let stack = [owned(3, 2), owned(2, TARGET), window(TARGET)];
        assert_eq!(ids(&stack), [2, 3]);
        assert!(ids(&[popup(3)]).is_empty(), "the window is gone");
    }

    #[test]
    fn another_window_of_the_program_is_left_out_with_what_is_its() {
        // Another window in front, its dialog and its open menu: none is the target's.
        let stack = [popup(4), owned(3, 2), window(2), window(TARGET)];
        assert!(ids(&stack).is_empty());
        // The target's own dialog is, wherever it is; the menu open in it is the dialog's.
        let stack = [popup(4), owned(3, TARGET), window(2), window(TARGET)];
        assert_eq!(ids(&stack), [3]);
        // A window that is hidden, or of another program, is not in the way of a menu.
        let hidden = Stacked {
            shown: false,
            ..window(2)
        };
        let foreign = Stacked {
            pid: 8,
            ..window(3)
        };
        assert_eq!(ids(&[popup(4), hidden, foreign, window(TARGET)]), [4]);
        // What belongs to a window behind the target is not the target's.
        let stack = [owned(3, 2), window(TARGET), window(2)];
        assert!(ids(&stack).is_empty());
    }

    #[test]
    fn only_what_is_shown_over_the_window_by_its_own_process_counts() {
        let hidden = Stacked {
            shown: false,
            ..popup(2)
        };
        let foreign = Stacked { pid: 8, ..popup(3) };
        let beside = Stacked {
            bounds: Rect {
                x: 800,
                y: 0,
                w: 200,
                h: 200,
            },
            ..popup(4)
        };
        let empty = Stacked {
            bounds: Rect::default(),
            ..popup(5)
        };
        let corner = Stacked {
            bounds: Rect {
                x: 799,
                y: 599,
                w: 200,
                h: 200,
            },
            ..popup(6)
        };
        let stack = [hidden, foreign, beside, empty, corner, window(TARGET)];
        assert_eq!(ids(&stack), [6]);
        // A process nobody could name is not taken for the same one.
        let unknown = |w: Stacked| Stacked { pid: 0, ..w };
        assert!(ids(&[unknown(popup(2)), unknown(window(TARGET))]).is_empty());
    }

    #[test]
    fn an_owner_that_is_no_window_counts_as_none_and_a_circle_ends() {
        // A menu that names the screen or a hidden leader as its owner is a menu like any other;
        // a dialog that does is a window of its own.
        let stack = [
            owned(3, 99),
            Stacked {
                owner: Some(99),
                ..popup(2)
            },
            window(TARGET),
        ];
        assert_eq!(ids(&stack), [2]);
        let stack = [owned(2, 3), owned(3, 2), window(TARGET)];
        assert!(ids(&stack).is_empty());
        let stack = [owned(2, 2), window(TARGET)];
        assert!(ids(&stack).is_empty());
    }
}
