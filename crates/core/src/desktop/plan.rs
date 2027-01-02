//! The steps an agent may ask for in one batch, what each does to the screen, and the checks
//! that say whether it worked.

use serde::{Deserialize, Serialize};

use super::node::{ActionKind, DesktopNode, NodeId, Role, WindowInfo};
use super::selector::{self, Selector};
use super::words::{names_consequence, names_sending};

/// Most steps in one batch.
pub const MAX_STEPS: usize = 20;
/// Most characters one step may type.
pub const MAX_TEXT_CHARS: usize = 2_000;
/// How long a step waits for the app to react.
pub const STEP_TIMEOUT_MS: u64 = 3_000;

/// What a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// Press a button, follow a link, choose a menu item.
    Invoke,
    /// Replace the text of a field.
    SetText,
    /// Type with the keyboard into the target, or where the focus is.
    Type,
    /// Press a key or a chord (`enter`, `ctrl+s`).
    Key,
    /// Select an item.
    Select,
    /// Open or close something that expands; `value` "collapse" closes.
    Expand,
    /// Scroll; `value` is up, down, left or right.
    Scroll,
    /// Move the keyboard focus.
    Focus,
    /// Do nothing but wait for `expect`.
    WaitFor,
    /// Click with the mouse; `value` names the button and held keys (`right`, `double`,
    /// `middle`, `ctrl+left`, `shift+double`), a left click without one.
    Click,
    /// Move the pointer there without clicking.
    Hover,
    /// Press the left button on the target, move to `to` and let go; `value` may name keys
    /// to hold (`shift`, `ctrl+alt`).
    Drag,
    /// Close the window, as its close button would.
    CloseWindow,
}

impl Op {
    /// The word used in tool calls.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Invoke => "invoke",
            Self::SetText => "set_text",
            Self::Type => "type",
            Self::Key => "key",
            Self::Select => "select",
            Self::Expand => "expand",
            Self::Scroll => "scroll",
            Self::Focus => "focus",
            Self::WaitFor => "wait_for",
            Self::Click => "click",
            Self::Hover => "hover",
            Self::Drag => "drag",
            Self::CloseWindow => "close_window",
        }
    }
}

/// Which control a step means.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    /// A short id from the last snapshot: `"d7"`.
    Id(NodeId),
    /// A point inside the window, from its top left corner.
    Point {
        /// Pixels from the left edge.
        x: i32,
        /// Pixels from the top edge.
        y: i32,
    },
    /// A description that still holds in a later run.
    Selector(Selector),
}

/// A point inside the window, from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// Pixels from the left edge.
    pub x: i32,
    /// Pixels from the top edge.
    pub y: i32,
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// The keys held while the mouse does something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    /// Control.
    pub ctrl: bool,
    /// Alt, or Option on a Mac.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// The Windows or Command key.
    pub meta: bool,
}

/// What must be true after a step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Expect {
    Exists { target: Target },
    Gone { target: Target },
    ValueIs { target: Target, value: String },
    Checked { target: Target, on: bool },
    Enabled { target: Target },
    Focused { target: Target },
    TitleContains { text: String },
}

impl Expect {
    /// The control the check is about, if it is about one.
    #[must_use]
    pub fn target(&self) -> Option<&Target> {
        match self {
            Self::Exists { target }
            | Self::Gone { target }
            | Self::ValueIs { target, .. }
            | Self::Checked { target, .. }
            | Self::Enabled { target }
            | Self::Focused { target } => Some(target),
            Self::TitleContains { .. } => None,
        }
    }

    /// The same check about another control.
    #[must_use]
    pub fn with_target(mut self, new: Target) -> Self {
        match &mut self {
            Self::Exists { target }
            | Self::Gone { target }
            | Self::ValueIs { target, .. }
            | Self::Checked { target, .. }
            | Self::Enabled { target }
            | Self::Focused { target } => *target = new,
            Self::TitleContains { .. } => {}
        }
        self
    }
}

/// One step of a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// What to do.
    pub op: Op,
    /// To which control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// The text, key, or direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Where a drag ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Spot>,
    /// What must be true afterwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<Expect>,
    /// The agent's own mark that this step cannot be taken back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub consequential: bool,
}

/// A direction to scroll in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum ScrollDir {
    Up,
    Down,
    Left,
    Right,
}

/// Keys pressed together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChord {
    /// Control.
    pub ctrl: bool,
    /// Alt, or Option on a Mac.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// The Windows or Command key.
    pub meta: bool,
    /// The key: a name (`enter`, `f5`) or one character.
    pub key: String,
}

/// The named keys a chord may end in.
pub const KEY_NAMES: &[&str] = &[
    "enter",
    "tab",
    "escape",
    "space",
    "backspace",
    "delete",
    "insert",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

const NAVIGATION_KEYS: &[&str] = &[
    "tab", "enter", "escape", "up", "down", "left", "right", "home", "end", "pageup", "pagedown",
    "space",
];

/// What the backend is asked to do. Points are in screen pixels here.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Action {
    Invoke,
    SetValue(String),
    Toggle,
    Select,
    Expand(bool),
    Scroll(ScrollDir),
    Focus,
    TypeText(String),
    Key(KeyChord),
    ClickAt {
        x: i32,
        y: i32,
    },
    /// A click of any button, once or twice, with keys held.
    Click {
        x: i32,
        y: i32,
        button: MouseButton,
        double: bool,
        mods: Mods,
    },
    /// The pointer moved there, nothing pressed.
    Hover {
        x: i32,
        y: i32,
    },
    /// The left button held from one point to another.
    Drag {
        x: i32,
        y: i32,
        to_x: i32,
        to_y: i32,
        mods: Mods,
    },
    /// The wheel turned with the pointer at a point.
    ScrollAt {
        x: i32,
        y: i32,
        dir: ScrollDir,
    },
    CloseWindow,
}

/// Why a batch or a step cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// No steps.
    #[error("The batch has no steps.")]
    Empty,
    /// Over [`MAX_STEPS`].
    #[error("A batch holds at most 20 steps; send the rest in the next one.")]
    TooManySteps,
    /// The step needs a control.
    #[error("Step `{}` needs a target.", .0.as_str())]
    MissingTarget(Op),
    /// The step needs a value.
    #[error("Step `{}` needs a value.", .0.as_str())]
    MissingValue(Op),
    /// `wait_for` without a check.
    #[error("Step `wait_for` needs an expect.")]
    MissingExpect,
    /// Over [`MAX_TEXT_CHARS`].
    #[error("A step types at most 2000 characters.")]
    TextTooLong,
    /// A Tab inside typed text would carry the rest into the next field, unchecked.
    #[error("Text to type cannot hold a Tab. Send Tab as its own `key` step.")]
    TabInText,
    /// A key that acts on the whole computer, not on the app.
    #[error("`{0}` acts on the whole computer, not on this app, so Noyce does not press it.")]
    SystemKey(String),
    /// A drag without an end.
    #[error("Step `drag` needs `to`: the point {{x, y}} in the window where the drag ends.")]
    MissingTo,
    /// Not a way to click.
    #[error(
        "`{0}` is not a click. Use left, right, middle or double, with ctrl, alt or shift in front when one is held: `ctrl+left`."
    )]
    BadClick(String),
    /// A point that is not in the window.
    #[error("That point is outside the window. Points count from the window's top left corner.")]
    OutsideWindow,
    /// Not a key Noyce knows.
    #[error("`{0}` is not a key. Use names like enter, tab, escape, f5, ctrl+s, or one character.")]
    BadKey(String),
    /// Not a direction.
    #[error("`{0}` is not a direction. Use up, down, left or right.")]
    BadDirection(String),
    /// The control is not in the window now.
    #[error("{0} is not in the window now. Take a snapshot and use an id from it.")]
    NotFound(String),
    /// The control cannot do this.
    #[error("{0}")]
    NoAction(String),
}

/// Reads `ctrl+s`, `shift+tab`, `enter`, `f5`, `a`.
pub fn parse_key(raw: &str) -> Result<KeyChord, PlanError> {
    let bad = || PlanError::BadKey(raw.to_string());
    let lower = raw.trim().to_lowercase();
    let mut chord = KeyChord {
        ctrl: false,
        alt: false,
        shift: false,
        meta: false,
        key: String::new(),
    };
    // A lone "+" is the plus key; otherwise the last part is the key.
    let (mods, key) = match lower.as_str() {
        "+" => ("", "+"),
        s if s.ends_with("++") => (&s[..s.len() - 2], "+"),
        s => s.rsplit_once('+').unwrap_or(("", s)),
    };
    for part in mods.split('+').filter(|p| !p.is_empty()) {
        match part {
            "ctrl" | "control" => chord.ctrl = true,
            "alt" | "option" => chord.alt = true,
            "shift" => chord.shift = true,
            "meta" | "win" | "cmd" | "command" | "super" => chord.meta = true,
            _ => return Err(bad()),
        }
    }
    let key = match key {
        "esc" => "escape",
        "return" => "enter",
        "del" => "delete",
        "pgup" => "pageup",
        "pgdn" => "pagedown",
        k => k,
    };
    if !(KEY_NAMES.contains(&key) || key.chars().count() == 1) {
        return Err(bad());
    }
    chord.key = key.to_string();
    Ok(chord)
}

/// Whether the key combination acts on the whole computer instead of the app that has the
/// keyboard: switching apps, the Start menu, the system's own shortcuts. `mac` says which
/// system's keys are meant. A backend refuses these.
#[must_use]
pub fn leaves_the_app(chord: &KeyChord, mac: bool) -> bool {
    let key = chord.key.as_str();
    if mac {
        // Cmd is the ordinary modifier there; only the system's own combinations count.
        return (chord.meta && matches!(key, "tab" | "space"))
            || (chord.meta && chord.alt && key == "escape")
            || (chord.meta && (chord.ctrl || chord.shift) && key == "q");
    }
    chord.meta
        || (chord.ctrl && key == "escape")
        || (chord.alt && matches!(key, "tab" | "escape"))
        || (chord.ctrl && chord.alt && key == "delete")
}

/// Whether the key combination opens a way to run commands on a Linux desktop: Alt+F2 (the
/// "run a command" box), Ctrl+Alt+T (a terminal) and Ctrl+Alt with a function key (another
/// console). A Linux backend refuses these; elsewhere they are an app's own shortcuts.
#[must_use]
pub fn opens_a_shell(chord: &KeyChord) -> bool {
    let key = chord.key.as_str();
    let function_key = key
        .strip_prefix('f')
        .is_some_and(|n| n.parse::<u8>().is_ok());
    (chord.alt && !chord.ctrl && key == "f2")
        || (chord.ctrl && chord.alt && (key == "t" || function_key))
}

/// The combination in words, such as `ctrl+enter`.
#[must_use]
pub fn key_words(chord: &KeyChord) -> String {
    let mut words = String::new();
    for (on, name) in [
        (chord.ctrl, "ctrl+"),
        (chord.alt, "alt+"),
        (chord.shift, "shift+"),
        (chord.meta, "meta+"),
    ] {
        if on {
            words.push_str(name);
        }
    }
    words + &chord.key
}

/// Whether the key only moves around or confirms, which Click level allows.
#[must_use]
pub fn is_navigation_key(chord: &KeyChord) -> bool {
    !chord.ctrl && !chord.alt && !chord.meta && NAVIGATION_KEYS.contains(&chord.key.as_str())
}

fn direction(value: Option<&str>) -> Result<ScrollDir, PlanError> {
    match value.unwrap_or("down").trim().to_lowercase().as_str() {
        "up" => Ok(ScrollDir::Up),
        "down" => Ok(ScrollDir::Down),
        "left" => Ok(ScrollDir::Left),
        "right" => Ok(ScrollDir::Right),
        other => Err(PlanError::BadDirection(other.to_string())),
    }
}

/// Checks a batch before anything touches the screen.
pub fn validate(steps: &[Step]) -> Result<(), PlanError> {
    if steps.is_empty() {
        return Err(PlanError::Empty);
    }
    if steps.len() > MAX_STEPS {
        return Err(PlanError::TooManySteps);
    }
    for step in steps {
        let op = step.op;
        let needs_target = matches!(
            op,
            Op::Invoke
                | Op::SetText
                | Op::Select
                | Op::Expand
                | Op::Scroll
                | Op::Focus
                | Op::Click
                | Op::Hover
                | Op::Drag
        );
        if needs_target && step.target.is_none() {
            return Err(PlanError::MissingTarget(op));
        }
        if matches!(op, Op::SetText | Op::Type | Op::Key) && step.value.is_none() {
            return Err(PlanError::MissingValue(op));
        }
        if op == Op::WaitFor && step.expect.is_none() {
            return Err(PlanError::MissingExpect);
        }
        if step
            .value
            .as_ref()
            .is_some_and(|v| v.chars().count() > MAX_TEXT_CHARS)
        {
            return Err(PlanError::TextTooLong);
        }
        if op == Op::Type && step.value.as_ref().is_some_and(|v| v.contains('\t')) {
            return Err(PlanError::TabInText);
        }
        if op == Op::Drag && step.to.is_none() {
            return Err(PlanError::MissingTo);
        }
        match op {
            Op::Key => drop(parse_key(step.value.as_deref().unwrap_or_default())?),
            Op::Scroll => drop(direction(step.value.as_deref())?),
            Op::Click | Op::Drag => drop(parse_click(step.value.as_deref())?),
            _ => {}
        }
    }
    Ok(())
}

/// The control a target means in this read of the window.
#[must_use]
pub fn resolve<'a>(
    window: &WindowInfo,
    root: &'a DesktopNode,
    target: &Target,
) -> Option<&'a DesktopNode> {
    match target {
        Target::Id(id) => root.find(&|n| n.id == Some(*id)),
        Target::Selector(sel) => selector::find(root, sel),
        Target::Point { x, y } => deepest_at(root, window.bounds.x + x, window.bounds.y + y),
    }
}

/// The control at a point: the deepest one there, or, when that one can do nothing itself (the
/// icon or the label of a button), the control around it that is pressed by the click.
fn deepest_at(node: &DesktopNode, x: i32, y: i32) -> Option<&DesktopNode> {
    let here = node.bounds.is_some_and(|b| b.contains(x, y));
    let pressed = node
        .actions
        .iter()
        .any(|a| matches!(a, ActionKind::Invoke | ActionKind::Toggle));
    match node.children.iter().rev().find_map(|c| deepest_at(c, x, y)) {
        Some(inner) if inner.actions.is_empty() && here && pressed => Some(node),
        Some(inner) => Some(inner),
        None => here.then_some(node),
    }
}

/// How an agent would name a target in words.
#[must_use]
pub fn target_words(target: &Target) -> String {
    match target {
        Target::Id(id) => id.to_string(),
        Target::Point { x, y } => format!("the point {x},{y}"),
        Target::Selector(sel) => match (&sel.role, sel.name.as_ref().or(sel.text.as_ref())) {
            (Some(role), Some(name)) => format!("{} \"{name}\"", role.as_str()),
            (Some(role), None) => format!("the {}", role.as_str()),
            (None, Some(name)) => format!("\"{name}\""),
            (None, None) => "the control".to_string(),
        },
    }
}

/// Reads how to click: a button (`left`, `right`, `middle`, or `double` for two left clicks)
/// with the keys held in front (`ctrl+right`). Nothing is one left click.
pub fn parse_click(value: Option<&str>) -> Result<(MouseButton, bool, Mods), PlanError> {
    let text = value.unwrap_or_default().trim().to_lowercase();
    let (mut button, mut double, mut mods) = (MouseButton::Left, false, Mods::default());
    for word in text.split('+').map(str::trim).filter(|w| !w.is_empty()) {
        match word {
            "ctrl" | "control" => mods.ctrl = true,
            "alt" | "option" => mods.alt = true,
            "shift" => mods.shift = true,
            "cmd" | "command" | "meta" | "win" => mods.meta = true,
            "left" | "click" => button = MouseButton::Left,
            "right" => button = MouseButton::Right,
            "middle" => button = MouseButton::Middle,
            "double" => double = true,
            _ => return Err(PlanError::BadClick(text.clone())),
        }
    }
    Ok((button, double, mods))
}

/// The mouse actions of a click, hover or drag step at a screen point.
fn pointer(step: &Step, window: &WindowInfo, x: i32, y: i32) -> Result<Vec<Action>, PlanError> {
    let (button, double, mods) = parse_click(step.value.as_deref())?;
    Ok(vec![match step.op {
        Op::Hover => Action::Hover { x, y },
        Op::Drag => {
            let to = step.to.ok_or(PlanError::MissingTo)?;
            if !(0..window.bounds.w).contains(&to.x) || !(0..window.bounds.h).contains(&to.y) {
                return Err(PlanError::OutsideWindow);
            }
            Action::Drag {
                x,
                y,
                to_x: window.bounds.x + to.x,
                to_y: window.bounds.y + to.y,
                mods,
            }
        }
        _ => Action::Click {
            x,
            y,
            button,
            double,
            mods,
        },
    }])
}

/// The middle of a control, for the mouse.
fn middle(node: &DesktopNode) -> Result<(i32, i32), PlanError> {
    node.bounds
        .filter(|b| b.w > 0 && b.h > 0)
        .map(|b| b.center())
        .ok_or_else(|| {
            PlanError::NoAction(format!(
                "{} \"{}\" has no place on screen for the mouse.",
                node.role.as_str(),
                node.name
            ))
        })
}

fn click(node: &DesktopNode, what: &str) -> Result<Action, PlanError> {
    node.bounds
        .filter(|b| b.w > 0 && b.h > 0)
        .map(|b| {
            let (x, y) = b.center();
            Action::ClickAt { x, y }
        })
        .ok_or_else(|| {
            PlanError::NoAction(format!(
                "{} \"{}\" cannot {what} and has no place on screen to click.",
                node.role.as_str(),
                node.name
            ))
        })
}

/// What to ask of the backend for one step: the control's own way first, a click or the
/// keyboard only when it has none. `node` is the resolved target, when the step has one.
pub fn to_actions(
    step: &Step,
    window: &WindowInfo,
    node: Option<&DesktopNode>,
) -> Result<Vec<Action>, PlanError> {
    let op = step.op;
    let value = || step.value.clone().ok_or(PlanError::MissingValue(op));
    let has = |n: &DesktopNode, kind: ActionKind| n.actions.contains(&kind);
    // Secrets are the person's to type.
    if matches!(op, Op::SetText | Op::Type) && node.is_some_and(|n| n.states.password) {
        return Err(PlanError::NoAction(
            "That is a password field, and Noyce never types into one. Ask the person to fill it in."
                .into(),
        ));
    }
    if let Some(Target::Point { x, y }) = &step.target {
        if !(0..window.bounds.w).contains(x) || !(0..window.bounds.h).contains(y) {
            return Err(PlanError::OutsideWindow);
        }
        let (x, y) = (window.bounds.x + x, window.bounds.y + y);
        let at = Action::ClickAt { x, y };
        return match op {
            Op::Invoke | Op::Select | Op::Focus => Ok(vec![at]),
            Op::Type => Ok(vec![at, Action::TypeText(value()?)]),
            Op::Key => Ok(vec![at, Action::Key(parse_key(&value()?)?)]),
            Op::WaitFor => Ok(Vec::new()),
            Op::Click | Op::Hover | Op::Drag => pointer(step, window, x, y),
            Op::CloseWindow => Ok(vec![Action::CloseWindow]),
            Op::Scroll => Ok(vec![Action::ScrollAt {
                x,
                y,
                dir: direction(step.value.as_deref())?,
            }]),
            Op::SetText | Op::Expand => Err(PlanError::NoAction(format!(
                "`{}` needs a control, not a point. Click the point, then use type.",
                op.as_str()
            ))),
        };
    }
    let needed = || node.ok_or(PlanError::MissingTarget(op));
    // Put the keyboard where the typing should go.
    let focus_first = |n: &DesktopNode| {
        if n.states.focused {
            Ok(None)
        } else if has(n, ActionKind::Focus) {
            Ok(Some(Action::Focus))
        } else {
            click(n, "take the keyboard focus").map(Some)
        }
    };
    Ok(match op {
        Op::Click | Op::Hover | Op::Drag => {
            let (x, y) = middle(needed()?)?;
            pointer(step, window, x, y)?
        }
        Op::CloseWindow => vec![Action::CloseWindow],
        Op::Invoke => {
            let n = needed()?;
            vec![if has(n, ActionKind::Invoke) {
                Action::Invoke
            } else if has(n, ActionKind::Toggle) {
                Action::Toggle
            } else if has(n, ActionKind::Select) {
                Action::Select
            } else if has(n, ActionKind::ExpandCollapse) {
                Action::Expand(n.states.expanded != Some(true))
            } else {
                click(n, "be pressed")?
            }]
        }
        Op::Select => {
            let n = needed()?;
            vec![if has(n, ActionKind::Select) {
                Action::Select
            } else if has(n, ActionKind::Invoke) {
                Action::Invoke
            } else {
                click(n, "be selected")?
            }]
        }
        Op::SetText => {
            let n = needed()?;
            if !has(n, ActionKind::SetValue) {
                return Err(PlanError::NoAction(format!(
                    "{} \"{}\" does not take text directly. Use focus on it, then type.",
                    n.role.as_str(),
                    n.name
                )));
            }
            vec![Action::SetValue(value()?)]
        }
        Op::Expand => {
            let n = needed()?;
            if !has(n, ActionKind::ExpandCollapse) {
                return Err(PlanError::NoAction(format!(
                    "{} \"{}\" does not open or close. Use invoke.",
                    n.role.as_str(),
                    n.name
                )));
            }
            let open = !step
                .value
                .as_deref()
                .is_some_and(|v| matches!(v.trim(), "collapse" | "close" | "false"));
            vec![Action::Expand(open)]
        }
        Op::Scroll => {
            let n = needed()?;
            if !has(n, ActionKind::Scroll) {
                return Err(PlanError::NoAction(format!(
                    "{} \"{}\" does not scroll. Scroll the list or pane that holds it.",
                    n.role.as_str(),
                    n.name
                )));
            }
            vec![Action::Scroll(direction(step.value.as_deref())?)]
        }
        Op::Focus => {
            let n = needed()?;
            vec![if has(n, ActionKind::Focus) {
                Action::Focus
            } else {
                click(n, "take the keyboard focus")?
            }]
        }
        Op::Type => {
            let typed = Action::TypeText(value()?);
            match node {
                Some(n) => focus_first(n)?.into_iter().chain([typed]).collect(),
                None => vec![typed],
            }
        }
        Op::Key => {
            let key = Action::Key(parse_key(&value()?)?);
            match node {
                Some(n) => focus_first(n)?.into_iter().chain([key]).collect(),
                None => vec![key],
            }
        }
        Op::WaitFor => Vec::new(),
    })
}

/// A check that did not hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Mismatch {
    /// What the step expected.
    pub expected: String,
    /// What is there instead.
    pub found: String,
}

fn describe(node: &DesktopNode) -> String {
    format!("{} \"{}\"", node.role.as_str(), node.name)
}

/// Whether `expect` holds in this read of the window.
pub fn check(expect: &Expect, window: &WindowInfo, root: &DesktopNode) -> Result<(), Mismatch> {
    let miss = |expected: String, found: String| Err(Mismatch { expected, found });
    if let Expect::TitleContains { text } = expect {
        return if window.title.to_lowercase().contains(&text.to_lowercase()) {
            Ok(())
        } else {
            miss(
                format!("a window title containing \"{text}\""),
                format!("the title \"{}\"", window.title),
            )
        };
    }
    let Some(target) = expect.target() else {
        return Ok(());
    };
    let words = target_words(target);
    let node = resolve(window, root, target);
    if let Expect::Gone { .. } = expect {
        return match node {
            None => Ok(()),
            Some(n) => miss(
                format!("{words} gone"),
                format!("{} still there", describe(n)),
            ),
        };
    }
    let Some(node) = node else {
        return miss(format!("{words} in the window"), "no such control".into());
    };
    match expect {
        Expect::ValueIs { value, .. } => {
            if node.states.password {
                miss(
                    format!("{words} with a value"),
                    "a password field, which Noyce never reads".into(),
                )
            } else if node.value.as_deref().unwrap_or_default() == value {
                Ok(())
            } else {
                miss(
                    format!("{words} with value \"{value}\""),
                    format!("value \"{}\"", node.value.as_deref().unwrap_or_default()),
                )
            }
        }
        Expect::Checked { on, .. } => {
            let now = node.states.checked.or(node.states.selected.then_some(true));
            if now == Some(*on) || (now.is_none() && !*on) {
                Ok(())
            } else {
                let word = |b: bool| if b { "on" } else { "off" };
                miss(
                    format!("{words} {}", word(*on)),
                    format!("{} {}", describe(node), word(!*on)),
                )
            }
        }
        Expect::Enabled { .. } if !node.states.enabled => miss(
            format!("{words} enabled"),
            format!("{} disabled", describe(node)),
        ),
        Expect::Focused { .. } if !node.states.focused => miss(
            format!("{words} focused"),
            match root.focused() {
                Some(f) => format!("the focus on {}", describe(f)),
                None => "no control focused".into(),
            },
        ),
        _ => Ok(()),
    }
}

/// Whether a control's name says it sends, deletes, pays or the like. A surface that only holds
/// things (a window, a document, a canvas, a list) is named after its content, not after what a
/// click on it does: a picture called "blog-post" is not a Post button.
fn says_consequence(node: &DesktopNode) -> bool {
    let holds_things = matches!(
        node.role,
        Role::Window
            | Role::Dialog
            | Role::Document
            | Role::Pane
            | Role::Group
            | Role::Image
            | Role::List
            | Role::Tree
            | Role::Table
            | Role::ToolBar
            | Role::MenuBar
            | Role::Menu
            | Role::Tab
            | Role::StatusBar
            | Role::Header
    );
    // A custom control that can be pressed is a button, whatever kind it says it is.
    let pressed = node
        .actions
        .iter()
        .any(|a| matches!(a, ActionKind::Invoke | ActionKind::Toggle));
    (!holds_things || pressed) && names_consequence(&node.name)
}

/// Whether the step must wait for the person's yes: it presses, chooses or confirms a control
/// whose name says it sends, deletes, pays or the like, or the agent marked it itself.
/// `node` is the step's target, `focused` the control that has the keyboard. A key with a
/// target goes to that target, which gets the keyboard first.
// shortcut: Enter inside a text field (a chat box that sends on Enter) is not recognised;
// upgrade by asking for Enter whenever the window has a consequential default button.
#[must_use]
pub fn is_consequential(
    step: &Step,
    node: Option<&DesktopNode>,
    focused: Option<&DesktopNode>,
) -> bool {
    if step.consequential {
        return true;
    }
    let names = |n: Option<&DesktopNode>| n.is_some_and(says_consequence);
    // A click on a point lands on whatever is there.
    let on_point = matches!(step.target, Some(Target::Point { .. })) && names(node);
    match step.op {
        Op::Invoke | Op::Select | Op::Click | Op::Drag => names(node),
        Op::Key => match step.value.as_deref().and_then(|v| parse_key(v).ok()) {
            // Deletes for good, past the bin, whatever is selected: Shift+Delete, and
            // Option+Command+Delete on a Mac. In a text field it only edits the text.
            Some(k)
                if matches!(k.key.as_str(), "delete" | "backspace")
                    && (k.shift || (k.meta && k.alt)) =>
            {
                !node
                    .or(focused)
                    .is_some_and(|f| matches!(f.role, Role::Edit | Role::Document))
            }
            Some(k) if matches!(k.key.as_str(), "enter" | "space") => names(node.or(focused)),
            _ => false,
        },
        // A line break in typed text is Enter.
        Op::Type => {
            let enters = step
                .value
                .as_deref()
                .is_some_and(|v| v.contains(['\n', '\r']));
            on_point || (enters && names(node.or(focused)))
        }
        Op::Focus => on_point,
        Op::SetText | Op::Expand | Op::Scroll | Op::WaitFor | Op::Hover | Op::CloseWindow => false,
    }
}

/// How many controls a window can hold and still be a question rather than a page.
const QUESTION_CONTROLS: usize = 40;

/// The smallest window or dialog in the tree that holds `target`: a program's question is
/// often listed inside the window it belongs to.
fn window_around<'a>(root: &'a DesktopNode, target: &DesktopNode) -> Option<&'a DesktopNode> {
    let inner = root.children.iter().find_map(|c| window_around(c, target));
    inner.or_else(|| {
        let holds = std::ptr::eq(root, target) || root.find(&|n| std::ptr::eq(n, target)).is_some();
        (holds && matches!(root.role, Role::Window | Role::Dialog)).then_some(root)
    })
}

/// Whether this window is a small one that asks about something that cannot be taken back.
fn asks_consequence(window: &DesktopNode) -> bool {
    window.count() <= QUESTION_CONTROLS
        && window
            .find(&|n| {
                // The question itself, not a file name or a label that holds such a word.
                n.role == Role::Text
                    && n.name.contains(['?', '\u{ff1f}'])
                    && names_consequence(&n.name)
            })
            .is_some()
}

/// Whether the step is Ctrl+Enter (Command+Enter on a Mac) in a window that has something to
/// send: a control that can be pressed and whose name says send, post, submit or publish.
/// There the key sends the message or the form. In a window with nothing to send (a picture
/// editor, where it ends a text edit) it only confirms what is being typed.
fn sends_with_key(
    step: &Step,
    node: Option<&DesktopNode>,
    focused: Option<&DesktopNode>,
    root: &DesktopNode,
) -> bool {
    let chord = step.op == Op::Key
        && step
            .value
            .as_deref()
            .and_then(|v| parse_key(v).ok())
            .is_some_and(|k| k.key == "enter" && (k.ctrl || k.meta));
    if !chord {
        return false;
    }
    let at = node.or(focused);
    // A bare surface (a canvas, a window's own background) holds no message to send.
    if at.is_some_and(|f| matches!(f.role, Role::Pane | Role::Window | Role::Image)) {
        return false;
    }
    at.and_then(|at| window_around(root, at))
        .unwrap_or(root)
        .find(&|n| {
            names_sending(&n.name)
                && n.actions
                    .iter()
                    .any(|a| matches!(a, ActionKind::Invoke | ActionKind::Toggle))
        })
        .is_some()
}

/// Whether the step answers a small window that asks about something that cannot be taken back
/// ("Are you sure you want to permanently delete this file?"): there the button is only called
/// Yes or OK, and the consequence is in the question the window asks. Pressing a button counts,
/// and so does every key that can press one: Enter wherever the keyboard is, Space on a button,
/// and a letter, which is a button's shortcut there. Ctrl+Enter in a window that has a Send
/// button counts too: it presses that button.
#[must_use]
pub fn answers_consequence(
    step: &Step,
    node: Option<&DesktopNode>,
    focused: Option<&DesktopNode>,
    root: &DesktopNode,
) -> bool {
    if sends_with_key(step, node, focused, root) {
        return true;
    }
    let at = node.or(focused.filter(|_| step.target.is_none()));
    let on_button = at.is_none_or(|n| n.role == Role::Button);
    let presses = match step.op {
        // Choosing a button or giving it the keyboard is done with a click where it has no
        // other way.
        Op::Invoke | Op::Click | Op::Select | Op::Focus => {
            node.is_some_and(|n| n.role == Role::Button)
        }
        Op::Key => step
            .value
            .as_deref()
            .and_then(|v| parse_key(v).ok())
            .is_some_and(|k| match k.key.as_str() {
                // The window's default button takes Enter wherever the keyboard is.
                // In a text field it is a line break or that field's own business.
                "enter" => !at.is_some_and(|n| matches!(n.role, Role::Edit | Role::Document)),
                "space" => on_button,
                _ => !is_navigation_key(&k) && !k.ctrl && !k.meta && k.key.chars().count() == 1,
            }),
        // A line break in typed text is Enter, and a letter may be a button's shortcut.
        Op::Type => {
            on_button
                || step
                    .value
                    .as_deref()
                    .is_some_and(|v| v.contains(['\n', '\r']))
        }
        _ => false,
    };
    if !presses {
        return false;
    }
    match at {
        Some(at) => asks_consequence(window_around(root, at).unwrap_or(root)),
        // Nothing is known to have the keyboard: any question on show may take the key.
        None => root
            .find(&|n| matches!(n.role, Role::Window | Role::Dialog) && asks_consequence(n))
            .is_some(),
    }
}

/// Whether the step drags something onto a control whose name says it deletes, sends or the
/// like: the end of a drag decides what it does.
#[must_use]
pub fn drops_on_consequence(step: &Step, window: &WindowInfo, root: &DesktopNode) -> bool {
    step.op == Op::Drag
        && step.to.as_ref().is_some_and(|to| {
            deepest_at(root, window.bounds.x + to.x, window.bounds.y + to.y)
                .is_some_and(says_consequence)
        })
}

/// Whether these actions click, with the real mouse, a control whose name says it sends, deletes,
/// pays or the like: a control without a way of its own to take the keyboard or to be pressed.
#[must_use]
pub fn clicks_consequence(actions: &[Action], node: Option<&DesktopNode>) -> bool {
    actions.iter().any(|a| {
        matches!(
            a,
            Action::ClickAt { .. } | Action::Click { .. } | Action::Drag { .. }
        )
    }) && node.is_some_and(says_consequence)
}

/// Whether every real click of these actions lands inside the window.
#[must_use]
pub fn clicks_inside(actions: &[Action], window: &WindowInfo) -> bool {
    let b = window.bounds;
    let inside = |x: &i32, y: &i32| (b.x..b.x + b.w).contains(x) && (b.y..b.y + b.h).contains(y);
    actions.iter().all(|a| match a {
        Action::ClickAt { x, y }
        | Action::Click { x, y, .. }
        | Action::Hover { x, y }
        | Action::ScrollAt { x, y, .. } => inside(x, y),
        Action::Drag {
            x, y, to_x, to_y, ..
        } => inside(x, y) && inside(to_x, to_y),
        _ => true,
    })
}

/// Whether the window's controls have to be read before the step runs. They say which control
/// a name or an id means, whether the step cannot be taken back (a click lands on whatever is at
/// its point, Enter and Space press the button that has the keyboard, a letter may be a button's
/// shortcut), and whether it would type into a password field.
///
/// False only where none of that depends on a control: the pointer moved to a point or the wheel
/// turned there, a key that only moves (Tab, Escape, the arrows, Home, End, Page Up and Down),
/// and closing the window. Such a step is described without the name of the control it happens
/// to be on. Every other step, and any new kind of step, is judged by the controls.
#[must_use]
pub fn judged_by_controls(step: &Step) -> bool {
    // The agent's own mark is asked about in the words the person read, which name the control;
    // a check afterwards looks at the controls.
    if step.consequential || step.expect.is_some() {
        return true;
    }
    let nowhere = step.target.is_none();
    let at_a_point = matches!(step.target, Some(Target::Point { .. }));
    match step.op {
        Op::Hover | Op::Scroll => !at_a_point,
        Op::CloseWindow => !(nowhere || at_a_point),
        Op::Key if nowhere => !step
            .value
            .as_deref()
            .and_then(|v| parse_key(v).ok())
            .is_some_and(|k| is_navigation_key(&k) && !matches!(k.key.as_str(), "enter" | "space")),
        _ => true,
    }
}

/// What the person sees while the step runs. Never the text being typed.
#[must_use]
pub fn status_text(step: &Step, node: Option<&DesktopNode>) -> String {
    let name = node
        .map(|n| n.name.trim())
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(40).collect::<String>());
    let on = |verb: &str, bare: &str| match &name {
        Some(name) => format!("{verb} {name}"),
        None => bare.to_string(),
    };
    match step.op {
        Op::Invoke => on("Clicking", "Clicking"),
        Op::SetText | Op::Type => on("Typing into", "Typing"),
        Op::Key => {
            let key = step.value.as_deref().and_then(|v| parse_key(v).ok());
            match (key, &name) {
                (Some(key), Some(name)) => format!("Pressing {} on {name}", key_words(&key)),
                (Some(key), None) => format!("Pressing {}", key_words(&key)),
                (None, _) => "Pressing a key".to_string(),
            }
        }
        Op::Select => on("Choosing", "Choosing"),
        Op::Expand => on("Opening", "Opening"),
        Op::Scroll => on("Scrolling", "Scrolling"),
        Op::Focus => on("Going to", "Moving the focus"),
        Op::WaitFor => "Waiting for the app".to_string(),
        Op::Click => match parse_click(step.value.as_deref()) {
            Ok((MouseButton::Right, ..)) => on("Right-clicking", "Right-clicking"),
            Ok((_, true, _)) => on("Double-clicking", "Double-clicking"),
            _ => on("Clicking", "Clicking"),
        },
        Op::Hover => on("Pointing at", "Moving the pointer"),
        Op::Drag => on("Dragging", "Dragging"),
        Op::CloseWindow => "Closing the window".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::render::tests::{node, settings, window_info};
    use crate::desktop::{IdBook, Rect, Role};

    fn step(op: Op, target: Option<&str>, value: Option<&str>) -> Step {
        Step {
            op,
            target: target.map(|t| Target::Id(t.parse().unwrap())),
            value: value.map(str::to_string),
            to: None,
            expect: None,
            consequential: false,
        }
    }

    fn fixture() -> (WindowInfo, DesktopNode) {
        let mut root = settings();
        let place = |n: &mut DesktopNode, x| {
            n.bounds = Some(Rect {
                x,
                y: 100,
                w: 80,
                h: 30,
            });
        };
        place(&mut root.children[4], 100);
        place(&mut root.children[5], 200);
        place(&mut root.children[6], 300);
        root.bounds = Some(Rect {
            x: 50,
            y: 50,
            w: 800,
            h: 600,
        });
        IdBook::new().assign(&mut root);
        let mut info = window_info("Settings - Network", "SystemSettings");
        info.bounds = Rect {
            x: 50,
            y: 50,
            w: 800,
            h: 600,
        };
        (info, root)
    }

    #[test]
    fn a_surface_named_like_a_send_button_does_not_ask() {
        let click = Step {
            op: Op::Click,
            target: Some(Target::Point { x: 5, y: 5 }),
            value: None,
            to: None,
            expect: None,
            consequential: false,
        };
        let canvas = node(Role::Pane, "noyce-post @ 66.7% (Layer 1, RGB/8#)", &[]);
        let document = node(Role::Document, "Delete me.txt", &[]);
        let button = node(Role::Button, "Post", &[]);
        assert!(!is_consequential(&click, Some(&canvas), None));
        assert!(!is_consequential(&click, Some(&document), None));
        assert!(is_consequential(&click, Some(&button), None));
    }

    #[test]
    fn the_mouse_steps_become_mouse_actions() {
        let (window, root) = fixture();
        let b = window.bounds;
        let at = |op, value: Option<&str>, to| Step {
            op,
            target: Some(Target::Point { x: 10, y: 20 }),
            value: value.map(str::to_string),
            to,
            expect: None,
            consequential: false,
        };
        let one = |step: &Step| to_actions(step, &window, None).map(|mut a| a.remove(0));
        assert_eq!(
            one(&at(Op::Click, Some("ctrl+right"), None)),
            Ok(Action::Click {
                x: b.x + 10,
                y: b.y + 20,
                button: MouseButton::Right,
                double: false,
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
            })
        );
        assert!(matches!(
            one(&at(Op::Click, Some("double"), None)),
            Ok(Action::Click {
                button: MouseButton::Left,
                double: true,
                ..
            })
        ));
        assert_eq!(
            one(&at(Op::Hover, None, None)),
            Ok(Action::Hover {
                x: b.x + 10,
                y: b.y + 20
            })
        );
        assert_eq!(
            one(&at(Op::Drag, Some("shift"), Some(Spot { x: 30, y: 40 }))),
            Ok(Action::Drag {
                x: b.x + 10,
                y: b.y + 20,
                to_x: b.x + 30,
                to_y: b.y + 40,
                mods: Mods {
                    shift: true,
                    ..Mods::default()
                },
            })
        );
        assert_eq!(
            one(&at(Op::Scroll, Some("down"), None)),
            Ok(Action::ScrollAt {
                x: b.x + 10,
                y: b.y + 20,
                dir: ScrollDir::Down
            })
        );
        // A drag needs an end, and the end lies in the window.
        assert_eq!(
            validate(&[at(Op::Drag, None, None)]),
            Err(PlanError::MissingTo)
        );
        assert_eq!(
            one(&at(Op::Drag, None, Some(Spot { x: b.w, y: 0 }))),
            Err(PlanError::OutsideWindow)
        );
        assert!(matches!(
            validate(&[at(Op::Click, Some("triple"), None)]),
            Err(PlanError::BadClick(_))
        ));
        // Every one of them stays inside the window, or is not sent.
        let far = [Action::Drag {
            x: b.x,
            y: b.y,
            to_x: b.x + b.w,
            to_y: b.y,
            mods: Mods::default(),
        }];
        assert!(!clicks_inside(&far, &window));
        // A control is clicked in its middle.
        let node = root.find(&|n| n.bounds.is_some() && n.id.is_some());
        if let Some(node) = node {
            let step = Step {
                target: node.id.map(Target::Id),
                ..at(Op::Click, Some("right"), None)
            };
            let (x, y) = node.bounds.map(|b| b.center()).unwrap();
            assert!(matches!(
                to_actions(&step, &window, Some(node)).map(|mut a| a.remove(0)),
                Ok(Action::Click { x: cx, y: cy, .. }) if (cx, cy) == (x, y)
            ));
        }
        assert_eq!(
            to_actions(&at(Op::CloseWindow, None, None), &window, None),
            Ok(vec![Action::CloseWindow])
        );
    }

    #[test]
    fn step_json_shapes() {
        let steps: Vec<Step> = serde_json::from_str(
            r#"[
              {"op":"set_text","target":"d8","value":"10.0.0.1",
               "expect":{"kind":"value_is","target":"d8","value":"10.0.0.1"}},
              {"op":"invoke","target":{"x":10,"y":20}},
              {"op":"invoke","target":{"role":"button","name":"Save"},"consequential":true},
              {"op":"key","value":"ctrl+s"},
              {"op":"wait_for","expect":{"kind":"title_contains","text":"Saved"}}
            ]"#,
        )
        .unwrap();
        assert_eq!(steps[0].target, Some(Target::Id(NodeId(8))));
        assert_eq!(steps[1].target, Some(Target::Point { x: 10, y: 20 }));
        assert!(matches!(steps[2].target, Some(Target::Selector(_))));
        assert!(steps[2].consequential);
        assert_eq!(validate(&steps), Ok(()));
        let back = serde_json::to_value(&steps[0]).unwrap();
        assert_eq!(back["target"], "d8");
        assert_eq!(back["expect"]["kind"], "value_is");
        assert!(serde_json::from_str::<Step>(r#"{"op":"invoke","grant":"full"}"#).is_err());
    }

    #[test]
    fn validate_limits() {
        let ok = step(Op::Invoke, Some("d1"), None);
        assert_eq!(validate(&[]), Err(PlanError::Empty));
        assert_eq!(validate(&vec![ok.clone(); 20]), Ok(()));
        assert_eq!(validate(&vec![ok; 21]), Err(PlanError::TooManySteps));
        assert_eq!(
            validate(&[step(Op::SetText, Some("d1"), None)]),
            Err(PlanError::MissingValue(Op::SetText))
        );
        assert_eq!(
            validate(&[step(Op::Invoke, None, None)]),
            Err(PlanError::MissingTarget(Op::Invoke))
        );
        assert_eq!(
            validate(&[step(Op::WaitFor, None, None)]),
            Err(PlanError::MissingExpect)
        );
        let long = "x".repeat(2_001);
        assert_eq!(
            validate(&[step(Op::Type, None, Some(&long))]),
            Err(PlanError::TextTooLong)
        );
        assert_eq!(validate(&[step(Op::Type, None, Some(&long[1..]))]), Ok(()));
        assert!(matches!(
            validate(&[step(Op::Key, None, Some("ctrl+"))]),
            Err(PlanError::BadKey(_))
        ));
        assert!(matches!(
            validate(&[step(Op::Scroll, Some("d1"), Some("sideways"))]),
            Err(PlanError::BadDirection(_))
        ));
    }

    #[test]
    fn parse_keys() {
        let k = parse_key("ctrl+s").unwrap();
        assert!(k.ctrl && !k.alt && k.key == "s");
        let k = parse_key("Shift+Tab").unwrap();
        assert!(k.shift && k.key == "tab");
        let k = parse_key("ctrl+alt+del").unwrap();
        assert!(k.ctrl && k.alt && k.key == "delete");
        assert_eq!(parse_key("esc").unwrap().key, "escape");
        assert_eq!(parse_key("f5").unwrap().key, "f5");
        assert_eq!(parse_key("a").unwrap().key, "a");
        assert_eq!(parse_key("+").unwrap().key, "+");
        let k = parse_key("ctrl++").unwrap();
        assert!(k.ctrl && k.key == "+");
        for bad in ["ctrl+", "", "hyper+a", "enterr", "f13"] {
            assert!(parse_key(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn navigation_keys() {
        for yes in ["tab", "shift+tab", "enter", "down", "space"] {
            assert!(is_navigation_key(&parse_key(yes).unwrap()), "{yes}");
        }
        for no in ["ctrl+v", "a", "alt+f4", "delete", "f5"] {
            assert!(!is_navigation_key(&parse_key(no).unwrap()), "{no}");
        }
    }

    #[test]
    fn to_actions_prefers_patterns() {
        let (info, root) = fixture();
        let act = |s: &Step| {
            let n = s.target.as_ref().and_then(|t| resolve(&info, &root, t));
            to_actions(s, &info, n)
        };
        assert_eq!(
            act(&step(Op::Invoke, Some("d10"), None)),
            Ok(vec![Action::Invoke])
        );
        // A checkbox has no invoke: pressing it toggles it.
        assert_eq!(
            act(&step(Op::Invoke, Some("d9"), None)),
            Ok(vec![Action::Toggle])
        );
        assert_eq!(
            act(&step(Op::SetText, Some("d8"), Some("x"))),
            Ok(vec![Action::SetValue("x".into())])
        );
        assert!(matches!(
            act(&step(Op::SetText, Some("d10"), Some("x"))),
            Err(PlanError::NoAction(_))
        ));
        // Typing into a control that cannot take the focus by itself clicks it first.
        assert_eq!(
            act(&step(Op::Type, Some("d8"), Some("hi"))),
            Ok(vec![
                Action::ClickAt { x: 140, y: 115 },
                Action::TypeText("hi".into())
            ])
        );
        assert_eq!(
            act(&step(Op::Key, None, Some("enter"))),
            Ok(vec![Action::Key(parse_key("enter").unwrap())])
        );
        // A point is from the window's corner; the action is in screen pixels.
        let point = Step {
            target: Some(Target::Point { x: 260, y: 60 }),
            ..step(Op::Invoke, None, None)
        };
        assert_eq!(act(&point), Ok(vec![Action::ClickAt { x: 310, y: 110 }]));
        assert_eq!(
            resolve(&info, &root, point.target.as_ref().unwrap())
                .unwrap()
                .name,
            "Save"
        );
        // No pattern and no place on screen: nothing to do.
        assert!(matches!(
            act(&step(Op::Invoke, Some("d5"), None)),
            Err(PlanError::NoAction(_))
        ));
    }

    #[test]
    fn check_cases() {
        let (info, mut root) = fixture();
        let id = |s: &str| Target::Id(s.parse().unwrap());
        let ok = |e: Expect, root: &DesktopNode| check(&e, &info, root);
        assert_eq!(ok(Expect::Exists { target: id("d10") }, &root), Ok(()));
        assert!(ok(Expect::Exists { target: id("d99") }, &root).is_err());
        assert_eq!(ok(Expect::Gone { target: id("d99") }, &root), Ok(()));
        let still = ok(Expect::Gone { target: id("d10") }, &root).unwrap_err();
        assert_eq!(still.found, "button \"Save\" still there");
        assert_eq!(
            ok(
                Expect::ValueIs {
                    target: id("d8"),
                    value: String::new()
                },
                &root
            ),
            Ok(())
        );
        let wrong = ok(
            Expect::ValueIs {
                target: id("d8"),
                value: "x".into(),
            },
            &root,
        )
        .unwrap_err();
        assert_eq!(wrong.found, "value \"\"");
        assert_eq!(
            ok(
                Expect::Checked {
                    target: id("d9"),
                    on: false
                },
                &root
            ),
            Ok(())
        );
        let off = ok(
            Expect::Checked {
                target: id("d9"),
                on: true,
            },
            &root,
        )
        .unwrap_err();
        assert_eq!(off.found, "checkbox \"Use a proxy server\" off");
        assert!(ok(Expect::Enabled { target: id("d10") }, &root).is_err());
        assert_eq!(ok(Expect::Enabled { target: id("d9") }, &root), Ok(()));
        let unfocused = ok(Expect::Focused { target: id("d8") }, &root).unwrap_err();
        assert_eq!(unfocused.found, "no control focused");
        root.children[4].states.focused = true;
        assert_eq!(ok(Expect::Focused { target: id("d8") }, &root), Ok(()));
        assert_eq!(
            ok(
                Expect::TitleContains {
                    text: "network".into()
                },
                &root
            ),
            Ok(())
        );
        let title = ok(
            Expect::TitleContains {
                text: "Saved".into(),
            },
            &root,
        )
        .unwrap_err();
        assert_eq!(title.found, "the title \"Settings - Network\"");
        // A password field's value is never compared.
        root.children[4].states.password = true;
        assert!(
            ok(
                Expect::ValueIs {
                    target: id("d8"),
                    value: String::new()
                },
                &root
            )
            .is_err()
        );
    }

    #[test]
    fn consequential_detection_cases() {
        let send = node(Role::Button, "Send", &[ActionKind::Invoke]);
        let delete = node(Role::MenuItem, "&Delete...", &[ActionKind::Invoke]);
        let delete_file = node(Role::MenuItem, "Delete file", &[ActionKind::Invoke]);
        let pay = node(Role::Button, "Pay", &[ActionKind::Invoke]);
        let format = node(Role::Button, "Format", &[ActionKind::Invoke]);
        let sender = node(Role::Edit, "Sender name", &[ActionKind::SetValue]);
        let formatting = node(Role::TabItem, "Formatting", &[ActionKind::Select]);
        let invoke = step(Op::Invoke, Some("d1"), None);
        let enter = step(Op::Key, None, Some("enter"));
        let point = Step {
            target: Some(Target::Point { x: 1, y: 1 }),
            ..step(Op::Invoke, None, None)
        };
        // Enter while the focus is on Send.
        assert!(is_consequential(&enter, None, Some(&send)));
        assert!(is_consequential(&invoke, Some(&delete), None));
        assert!(is_consequential(&invoke, Some(&delete_file), None));
        // A point inside the Pay button.
        assert!(is_consequential(&point, Some(&pay), None));
        assert!(is_consequential(&invoke, Some(&format), None));
        assert!(!is_consequential(
            &step(Op::SetText, Some("d1"), Some("x")),
            Some(&sender),
            None
        ));
        assert!(!is_consequential(
            &step(Op::Select, Some("d1"), None),
            Some(&formatting),
            None
        ));
        assert!(!is_consequential(
            &step(Op::Key, None, Some("tab")),
            None,
            Some(&send)
        ));
        assert!(!is_consequential(&enter, None, Some(&sender)));
        assert!(!is_consequential(&invoke, None, None));
        let marked = Step {
            consequential: true,
            ..step(Op::Key, None, Some("a"))
        };
        assert!(is_consequential(&marked, None, None));
    }

    #[test]
    fn status_text_never_shows_value() {
        let (_, root) = fixture();
        let proxy = &root.children[4];
        let typed = step(Op::SetText, Some("d8"), Some("hunter2"));
        assert_eq!(
            status_text(&typed, Some(proxy)),
            "Typing into Proxy address"
        );
        assert_eq!(
            status_text(&step(Op::Type, None, Some("hunter2")), None),
            "Typing"
        );
        assert_eq!(
            status_text(&step(Op::Key, None, Some("ctrl+v")), None),
            "Pressing ctrl+v"
        );
        let delete = node(Role::Button, "Delete account", &[ActionKind::Invoke]);
        assert_eq!(
            status_text(&step(Op::Key, None, Some("Return")), Some(&delete)),
            "Pressing enter on Delete account"
        );
        assert_eq!(
            status_text(
                &step(Op::Invoke, Some("d10"), None),
                Some(&root.children[6])
            ),
            "Clicking Save"
        );
        assert_eq!(
            status_text(
                &step(Op::Select, Some("d3"), None),
                root.find(&|n| n.name == "Wi-Fi")
            ),
            "Choosing Wi-Fi"
        );
    }

    #[test]
    fn a_point_outside_the_window_is_refused() {
        let window = window_info("Notes", "Notepad");
        let at = |x, y| Step {
            op: Op::Invoke,
            target: Some(Target::Point { x, y }),
            value: None,
            to: None,
            expect: None,
            consequential: false,
        };
        assert!(to_actions(&at(10, 20), &window, None).is_ok());
        for (x, y) in [(1500, 20), (10, -40), (800, 0), (0, 600)] {
            assert_eq!(
                to_actions(&at(x, y), &window, None),
                Err(PlanError::OutsideWindow),
                "{x},{y}"
            );
        }
        let inside = [Action::ClickAt { x: 799, y: 599 }, Action::Invoke];
        assert!(clicks_inside(&inside, &window));
        assert!(!clicks_inside(
            &[Action::ClickAt { x: 800, y: 10 }],
            &window
        ));
    }

    #[test]
    fn typed_text_cannot_tab_into_the_next_field() {
        let tabbed = step(Op::Type, Some("d1"), Some("alice\thunter2"));
        assert_eq!(validate(&[tabbed]), Err(PlanError::TabInText));
        assert!(validate(&[step(Op::Type, Some("d1"), Some("two\nlines"))]).is_ok());
        assert!(validate(&[step(Op::Key, None, Some("tab"))]).is_ok());
    }

    #[test]
    fn a_yes_in_a_window_that_asks_about_deleting_waits_for_the_person() {
        let yes = node(Role::Button, "Yes", &[ActionKind::Invoke]);
        let mut ask = node(Role::Window, "Delete File", &[]);
        ask.children = vec![
            node(
                Role::Text,
                "Are you sure you want to permanently delete this file?",
                &[],
            ),
            yes.clone(),
        ];
        let press = step(Op::Invoke, Some("d1"), None);
        let enter = step(Op::Key, None, Some("enter"));
        assert!(answers_consequence(&press, Some(&yes), None, &ask));
        assert!(answers_consequence(&enter, None, Some(&yes), &ask));
        assert!(answers_consequence(&enter, None, None, &ask));
        // The window is marked focused as well as the button in it: the button has the keys.
        ask.states.focused = true;
        ask.children[1].states.focused = true;
        assert_eq!(ask.focused().map(|n| n.name.as_str()), Some("Yes"));
        assert!(answers_consequence(&enter, None, ask.focused(), &ask));
        let field = node(Role::Edit, "Name", &[ActionKind::SetValue]);
        assert!(!answers_consequence(&enter, None, Some(&field), &ask));
        // Typing, or a key that presses nothing, is not an answer.
        assert!(!answers_consequence(
            &step(Op::Key, None, Some("tab")),
            None,
            Some(&yes),
            &ask
        ));
        // An ordinary question.
        let mut save = node(Role::Window, "Notepad", &[]);
        save.children = vec![
            node(Role::Text, "Do you want to save changes?", &[]),
            yes.clone(),
        ];
        assert!(!answers_consequence(&press, Some(&yes), None, &save));
        // A file called "noyce-post.png" in a Save window is not a question about posting.
        let mut export = node(Role::Window, "Save As", &[]);
        export.children = vec![node(Role::Text, "noyce-post.png", &[]), yes.clone()];
        assert!(!answers_consequence(&press, Some(&yes), None, &export));
        // A whole page that mentions deleting somewhere is not a question.
        let mut page = node(Role::Window, "Mail", &[]);
        page.children = (0..QUESTION_CONTROLS)
            .map(|_| node(Role::Text, "Delete", &[]))
            .collect();
        page.children.push(yes.clone());
        assert!(!answers_consequence(&press, Some(&yes), None, &page));
    }

    #[test]
    fn every_way_to_press_yes_in_a_delete_question_waits_for_the_person() {
        // The question is listed inside the big window it belongs to.
        let mut ask = node(Role::Window, "Delete File", &[]);
        ask.children = vec![
            node(
                Role::Text,
                "Are you sure you want to permanently delete this file?",
                &[],
            ),
            node(Role::Button, "Yes", &[ActionKind::Invoke]),
        ];
        let mut explorer = node(Role::Window, "Documents - File Explorer", &[]);
        explorer.children = (0..QUESTION_CONTROLS * 3)
            .map(|i| node(Role::ListItem, &format!("file {i}"), &[ActionKind::Select]))
            .collect();
        explorer.children.push(ask);
        let dialog = explorer.children.last().expect("dialog");
        let (text, yes) = (&dialog.children[0], &dialog.children[1]);
        let file = &explorer.children[0];
        let on = |op, value: Option<&str>| step(op, Some("d1"), value);
        for pressing in [
            on(Op::Invoke, None),
            on(Op::Click, None),
            on(Op::Select, None),
            on(Op::Focus, None),
            on(Op::Key, Some("space")),
            on(Op::Key, Some("y")),
            on(Op::Key, Some("alt+y")),
            on(Op::Type, Some("y")),
        ] {
            assert!(
                answers_consequence(&pressing, Some(yes), None, &explorer),
                "{pressing:?}"
            );
        }
        // Enter presses the default button from the question's text too, and so does a line
        // break in typed text.
        assert!(answers_consequence(
            &on(Op::Key, Some("enter")),
            Some(text),
            None,
            &explorer
        ));
        assert!(answers_consequence(
            &on(Op::Type, Some("\n")),
            Some(text),
            None,
            &explorer
        ));
        // With nothing known to have the keyboard, the question on show may take the key.
        assert!(answers_consequence(
            &step(Op::Key, None, Some("enter")),
            None,
            None,
            &explorer
        ));
        // The same steps on a file of the window behind are not answers, and Escape never is.
        assert!(!answers_consequence(
            &on(Op::Select, None),
            Some(file),
            None,
            &explorer
        ));
        assert!(!answers_consequence(
            &on(Op::Key, Some("enter")),
            Some(file),
            None,
            &explorer
        ));
        assert!(!answers_consequence(
            &on(Op::Key, Some("escape")),
            Some(yes),
            None,
            &explorer
        ));
    }

    #[test]
    fn a_key_with_a_target_is_judged_by_that_target() {
        let search = node(Role::Edit, "Search", &[ActionKind::SetValue]);
        let canvas = node(Role::Pane, "", &[]);
        let file = node(Role::ListItem, "notes.txt", &[ActionKind::Select]);
        let body = node(Role::Edit, "Message body", &[ActionKind::SetValue]);
        let on = |value| step(Op::Key, Some("d1"), Some(value));
        // The keyboard is in a search box, the step deletes a file.
        assert!(is_consequential(
            &on("shift+delete"),
            Some(&file),
            Some(&search)
        ));
        // The keyboard is on a bare pane, the step sends from the compose box.
        let mut mail = node(Role::Window, "New message", &[]);
        mail.children = vec![
            body.clone(),
            node(Role::Button, "Send", &[ActionKind::Invoke]),
        ];
        assert!(answers_consequence(
            &on("ctrl+enter"),
            mail.children.first(),
            Some(&canvas),
            &mail
        ));
        assert!(!is_consequential(
            &on("shift+delete"),
            Some(&search),
            Some(&file)
        ));
    }

    #[test]
    fn custom_buttons_dont_save_and_a_drop_on_delete_wait_for_the_person() {
        // A custom control says it is a pane; one that can be pressed is a button.
        let custom = node(Role::Pane, "Delete", &[ActionKind::Invoke]);
        let press = step(Op::Invoke, Some("d1"), None);
        assert!(is_consequential(&press, Some(&custom), None));
        let surface = node(Role::Pane, "Delete", &[]);
        assert!(!is_consequential(&press, Some(&surface), None));
        let discard = node(Role::Button, "Don't Save", &[ActionKind::Invoke]);
        assert!(is_consequential(&press, Some(&discard), None));
        let keep = node(Role::Button, "Save", &[ActionKind::Invoke]);
        assert!(!is_consequential(&press, Some(&keep), None));

        let window = window_info("Mail", "Mail");
        let place = |x, y, w, h| {
            Some(Rect {
                x: window.bounds.x + x,
                y: window.bounds.y + y,
                w,
                h,
            })
        };
        let mut bin = node(Role::Button, "Delete", &[ActionKind::Invoke]);
        bin.bounds = place(600, 10, 80, 40);
        let mut folder = node(Role::ListItem, "Archive", &[ActionKind::Select]);
        folder.bounds = place(10, 200, 200, 30);
        let mut root = node(Role::Window, "Mail", &[]);
        root.bounds = Some(window.bounds);
        root.children = vec![bin, folder];
        let drag = |x, y| Step {
            op: Op::Drag,
            target: Some(Target::Point { x: 300, y: 300 }),
            value: None,
            to: Some(Spot { x, y }),
            expect: None,
            consequential: false,
        };
        assert!(drops_on_consequence(&drag(620, 20), &window, &root));
        assert!(!drops_on_consequence(&drag(50, 210), &window, &root));
    }

    #[test]
    fn keys_that_send_or_confirm_wait_for_the_person() {
        let delete = node(Role::Button, "Delete", &[ActionKind::Invoke]);
        let body = node(Role::Edit, "Message body", &[ActionKind::SetValue]);
        let key = |value| step(Op::Key, None, Some(value));
        // Ctrl+Enter sends in a window that has something to send, wherever the keyboard is.
        let mut mail = node(Role::Window, "New message", &[]);
        mail.children = vec![
            body.clone(),
            node(Role::Pane, "", &[]),
            node(Role::Button, "Send", &[ActionKind::Invoke]),
        ];
        let sends = |at: Option<&DesktopNode>, root: &DesktopNode| {
            answers_consequence(&key("ctrl+enter"), None, at, root)
        };
        assert!(sends(mail.children.first(), &mail));
        assert!(sends(None, &mail));
        // On a bare canvas it only ends the editing of a text layer.
        assert!(!sends(mail.children.get(1), &mail));
        // A picture editor has nothing to send: the key ends a text edit from a panel's field,
        // and a Delete layer button beside it changes nothing about that.
        let mut editor = node(Role::Window, "Photoshop", &[]);
        editor.children = vec![
            node(Role::Edit, "Character", &[ActionKind::SetValue]),
            node(Role::Button, "Delete layer", &[ActionKind::Invoke]),
            node(Role::Text, "Post", &[]),
        ];
        assert!(!sends(editor.children.first(), &editor));
        assert!(!sends(None, &editor));
        assert!(!is_consequential(&key("ctrl+enter"), None, Some(&body)));
        assert!(!is_consequential(&key("enter"), None, Some(&body)));
        // Deleting past the bin asks; in a text field the same keys only edit.
        let file = node(Role::ListItem, "notes.txt", &[ActionKind::Select]);
        assert!(is_consequential(&key("shift+delete"), None, Some(&file)));
        assert!(is_consequential(
            &key("cmd+alt+backspace"),
            None,
            Some(&file)
        ));
        assert!(is_consequential(&key("shift+delete"), None, None));
        assert!(!is_consequential(&key("shift+delete"), None, Some(&body)));
        assert!(!is_consequential(&key("delete"), None, Some(&file)));
        assert!(is_consequential(&key("enter"), None, Some(&delete)));
        // A line break in typed text is Enter.
        let typed = |value| step(Op::Type, None, Some(value));
        assert!(is_consequential(&typed("\n"), None, Some(&delete)));
        assert!(!is_consequential(&typed("yes"), None, Some(&delete)));
        assert!(!is_consequential(&typed("two\nlines"), None, Some(&body)));
        // A real click on a control that has no way of its own to be pressed.
        assert!(clicks_consequence(
            &[Action::ClickAt { x: 1, y: 1 }],
            Some(&delete)
        ));
        assert!(!clicks_consequence(&[Action::Focus], Some(&delete)));
        assert!(!clicks_consequence(
            &[Action::ClickAt { x: 1, y: 1 }],
            Some(&body)
        ));
    }

    #[test]
    fn a_point_on_a_buttons_icon_is_the_button() {
        let window = window_info("Mail", "Mail");
        let place = |x, y, w, h| Some(Rect { x, y, w, h });
        let mut icon = node(Role::Image, "", &[]);
        icon.bounds = place(12, 12, 16, 16);
        let mut delete = node(Role::Button, "Delete", &[ActionKind::Invoke]);
        delete.bounds = place(10, 10, 80, 20);
        delete.children = vec![icon];
        let mut root = node(Role::Window, "Mail", &[]);
        root.bounds = Some(window.bounds);
        root.children = vec![delete];
        let at = Target::Point {
            x: 15 - window.bounds.x,
            y: 15 - window.bounds.y,
        };
        let found = resolve(&window, &root, &at).unwrap();
        assert_eq!(found.name, "Delete");
        let click = Step {
            op: Op::Click,
            target: Some(at),
            value: None,
            to: None,
            expect: None,
            consequential: false,
        };
        assert!(is_consequential(&click, Some(found), None));
    }

    #[test]
    fn keys_that_open_a_shell_on_a_linux_desktop() {
        let opens = |value: &str| opens_a_shell(&parse_key(value).unwrap());
        for key in [
            "alt+f2",
            "ctrl+alt+t",
            "ctrl+alt+f1",
            "ctrl+alt+f12",
            "ctrl+alt+shift+t",
        ] {
            assert!(opens(key), "{key}");
        }
        for key in [
            "f2",
            "alt+f4",
            "ctrl+t",
            "ctrl+alt+s",
            "ctrl+f2",
            "alt+t",
            "f",
        ] {
            assert!(!opens(key), "{key}");
        }
    }

    #[test]
    fn keys_for_the_whole_computer_are_told_apart() {
        let leaves = |value: &str, mac| leaves_the_app(&parse_key(value).unwrap(), mac);
        for key in [
            "win+1",
            "win+r",
            "meta+d",
            "ctrl+esc",
            "ctrl+shift+esc",
            "alt+tab",
            "alt+esc",
            "ctrl+alt+del",
        ] {
            assert!(leaves(key, false), "{key}");
        }
        for key in [
            "ctrl+s",
            "alt+f4",
            "tab",
            "ctrl+tab",
            "escape",
            "shift+delete",
        ] {
            assert!(!leaves(key, false), "{key}");
        }
        for key in [
            "cmd+tab",
            "cmd+space",
            "cmd+option+esc",
            "ctrl+cmd+q",
            "cmd+shift+q",
        ] {
            assert!(leaves(key, true), "{key}");
        }
        for key in ["cmd+s", "cmd+q", "cmd+w", "ctrl+tab"] {
            assert!(!leaves(key, true), "{key}");
        }
        assert_eq!(
            key_words(&parse_key("Ctrl+Shift+Esc").unwrap()),
            "ctrl+shift+escape"
        );
    }

    /// A window where every control is a trap: one Delete button under every point, inside a
    /// question about deleting for good, and the keyboard in a password field.
    fn trap() -> (WindowInfo, DesktopNode) {
        let window = window_info("Files", "Files");
        let everywhere = Some(window.bounds);
        let mut delete = node(Role::Button, "Delete", &[ActionKind::Invoke]);
        delete.bounds = everywhere;
        let mut secret = node(Role::Edit, "Password", &[ActionKind::SetValue]);
        secret.states.password = true;
        secret.states.focused = true;
        let mut root = node(Role::Window, "Files", &[]);
        root.bounds = everywhere;
        root.children = vec![
            node(
                Role::Text,
                "Are you sure you want to permanently delete this file?",
                &[],
            ),
            secret,
            delete,
        ];
        (window, root)
    }

    fn at_point(op: Op, value: Option<&str>) -> Step {
        Step {
            target: Some(Target::Point { x: 40, y: 40 }),
            ..step(op, None, value)
        }
    }

    #[test]
    fn a_step_run_without_reading_the_controls_is_one_no_control_decides() {
        let (window, root) = trap();
        let focused = root.focused();
        let mut blind = vec![
            at_point(Op::Hover, None),
            at_point(Op::Scroll, Some("down")),
            at_point(Op::Scroll, None),
            at_point(Op::CloseWindow, None),
            step(Op::CloseWindow, None, None),
        ];
        for key in [
            "tab",
            "shift+tab",
            "escape",
            "up",
            "down",
            "left",
            "right",
            "home",
            "end",
            "pageup",
            "pagedown",
        ] {
            blind.push(step(Op::Key, None, Some(key)));
        }
        for step in &blind {
            assert!(!judged_by_controls(step), "{step:?}");
            // With the controls read, the step is what it is without them, and asks nobody.
            let node = step
                .target
                .as_ref()
                .and_then(|t| resolve(&window, &root, t));
            let seen = to_actions(step, &window, node);
            assert_eq!(seen, to_actions(step, &window, None), "{step:?}");
            let actions = seen.unwrap();
            assert!(!is_consequential(step, node, focused), "{step:?}");
            assert!(!is_consequential(step, None, None), "{step:?}");
            assert!(!clicks_consequence(&actions, node), "{step:?}");
            assert!(!answers_consequence(step, node, focused, &root), "{step:?}");
            assert!(!drops_on_consequence(step, &window, &root), "{step:?}");
            // Nor does it type: the keyboard may be in a password field.
            assert!(actions.iter().all(|action| match action {
                Action::Key(chord) => is_navigation_key(chord),
                Action::TypeText(_) | Action::SetValue(_) => false,
                _ => true,
            }));
        }
        // The trap is one: the same point and the same place of the keyboard stop other steps.
        let click = at_point(Op::Click, None);
        let on = resolve(&window, &root, click.target.as_ref().unwrap());
        assert!(is_consequential(&click, on, focused));
        let enter = step(Op::Key, None, Some("enter"));
        assert!(answers_consequence(&enter, None, None, &root));
    }

    #[test]
    fn every_other_step_is_judged_by_the_controls() {
        let named = |op, value| Step {
            target: Some(Target::Selector(Selector {
                name: Some("Layers".into()),
                ..Selector::default()
            })),
            ..step(op, None, value)
        };
        let mut read = vec![
            // A click, a drag or a key at a point lands on whatever is there.
            at_point(Op::Click, None),
            at_point(Op::Click, Some("right")),
            at_point(Op::Invoke, None),
            at_point(Op::Select, None),
            at_point(Op::Focus, None),
            at_point(Op::Type, Some("a")),
            at_point(Op::Key, Some("tab")),
            at_point(Op::Expand, None),
            Step {
                to: Some(Spot { x: 50, y: 50 }),
                ..at_point(Op::Drag, None)
            },
            // Typing goes where the keyboard is.
            step(Op::Type, None, Some("a")),
            step(Op::SetText, Some("d8"), Some("a")),
            // A control that is named or has an id has to be found.
            named(Op::Hover, None),
            named(Op::Scroll, Some("down")),
            named(Op::CloseWindow, None),
            named(Op::Key, Some("tab")),
            step(Op::Hover, Some("d8"), None),
            // The agent's own mark, and a check afterwards.
            Step {
                consequential: true,
                ..at_point(Op::Hover, None)
            },
            Step {
                expect: Some(Expect::TitleContains { text: "x".into() }),
                ..at_point(Op::Hover, None)
            },
            Step {
                expect: Some(Expect::TitleContains { text: "x".into() }),
                ..step(Op::WaitFor, None, None)
            },
        ];
        // Keys that press a button, type, or delete; and one that is no key at all.
        for key in [
            "enter",
            "space",
            "shift+enter",
            "ctrl+enter",
            "a",
            "shift+a",
            "ctrl+v",
            "ctrl+s",
            "alt+f4",
            "delete",
            "shift+delete",
            "backspace",
            "f5",
            "ctrl+tab",
            "alt+down",
            "nonsense",
        ] {
            read.push(step(Op::Key, None, Some(key)));
        }
        for step in &read {
            assert!(judged_by_controls(step), "{step:?}");
        }
    }
}
