//! Computer use: the pure part. What a window's controls are, the short text an agent reads,
//! what changed between two reads, the steps an agent may ask for and who may do what.
//! Reading the screen and acting on it live in `noyce-platform` and the daemon.

mod access;
mod ids;
mod node;
mod plan;
mod render;
mod routine;
mod selector;
mod words;

pub use access::{
    Access, AppClass, AppGrant, CapReason, GrantScope, Grantee, Level, RefuseReason,
    SESSION_GRANT_MINUTES, cap, classify_app, decide, needed_level, pick_app,
};
pub use ids::{ID_BOOK_MAX, IdBook, fingerprint};
pub use node::{
    ActionKind, AppId, BadId, DesktopNode, DesktopTree, MAX_DEPTH, MAX_NODES, NodeId, NodeStates,
    Rect, Role, WindowInfo, WindowRef, cap_tree, hide_secure_values,
};
pub use plan::{
    Action, Expect, KEY_NAMES, KeyChord, MAX_STEPS, MAX_TEXT_CHARS, Mismatch, Mods, MouseButton,
    Op, PlanError, STEP_TIMEOUT_MS, ScrollDir, Spot, Step, Target, answers_consequence, check,
    clicks_consequence, clicks_inside, drops_on_consequence, is_consequential, is_navigation_key,
    judged_by_controls, key_words, leaves_the_app, opens_a_shell, parse_click, parse_key, resolve,
    status_text, target_words, to_actions, validate,
};
pub use render::{
    Line, NAME_MAX_CHARS, SPARSE_INTERACTIVE, Snapshot, SnapshotDiff, VALUE_MAX_CHARS, diff, render,
};
pub use routine::{
    MAX_ROUTINE_BYTES, MAX_ROUTINE_STEPS, MAX_ROUTINES, ROUTINE_VERSION, Routine, RoutineError,
    RoutineStep, RoutineValue, bind, routine_from, routine_name_ok,
};
pub use selector::{Selector, find, selector_for};
pub use words::{CONSEQUENTIAL_WORDS, names_consequence};
