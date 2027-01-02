//! Runs one batch of steps in a window: each step is resolved against a fresh read of the
//! window, done the control's own way where it has one, and checked before the next begins.
//! Blocking; call it from `spawn_blocking`.

use std::time::{Duration, Instant};

use noyce_core::desktop::{
    Action, DesktopNode, DesktopTree, IdBook, Level, Op, PlanError, Rect, STEP_TIMEOUT_MS, Step,
    Target, WindowInfo, WindowRef, answers_consequence, check, clicks_consequence, clicks_inside,
    drops_on_consequence, is_consequential, is_navigation_key, key_words, leaves_the_app,
    needed_level, opens_a_shell, parse_key, resolve, selector_for, status_text, to_actions,
};
use noyce_platform::desktop::{COMMAND_KEY, DesktopBackend, InputWatch, SHELL_KEYS};
use serde::Serialize;

/// How long a step without a check lets the app settle.
const SETTLE: Duration = Duration::from_millis(300);
/// How often a check is tried again while it does not hold.
const POLL: Duration = Duration::from_millis(150);

/// What the person is shown while a step runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StepEvent {
    /// Plain words; never the text being typed.
    pub(super) text: String,
    /// Where on screen the step happens, when it has a place.
    pub(super) target: Option<Rect>,
    /// The kind of step, for how the pointer is drawn.
    pub(super) op: Op,
    /// The window's place on screen.
    pub(super) window: Rect,
    /// Whether the person's input is held back.
    pub(super) locked: bool,
}

/// What a batch may do and how it reports.
pub(super) struct Ctx<'a> {
    /// How far the person allowed this app to be used.
    pub(super) level: Level,
    /// Steps (from 0) the person allowed although they cannot be taken back, each with the words
    /// they read for it.
    pub(super) approved: &'a [(usize, String)],
    /// Whether the window, as it is now, may still be acted on; else why not.
    pub(super) may_act: &'a (dyn Fn(&WindowInfo) -> Result<(), String> + Sync),
    /// Hold the person's input back while steps run.
    pub(super) lock: bool,
    /// Where clicks still go through while it is held back, asked for each time the hold is
    /// renewed: the Stop button is often drawn only after the first step began.
    pub(super) stop_area: &'a (dyn Fn() -> Option<Rect> + Sync),
    /// How long the drawn pointer takes to reach a control; the step waits for it.
    pub(super) glide: Duration,
    /// Whether the person stopped the run from the app.
    pub(super) stopped: &'a (dyn Fn() -> bool + Sync),
    /// Told before each step.
    pub(super) on_step: &'a (dyn Fn(StepEvent) + Sync),
}

/// One step that was tried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(super) struct StepReport {
    /// Its number in the batch, from 1.
    pub(super) step: usize,
    /// What it did, in plain words.
    pub(super) did: String,
    /// `done`, or what went wrong.
    pub(super) result: String,
}

/// How a batch ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum End {
    /// Every step ran and held.
    Done,
    /// The step with this number (from 0) failed; the rest did not run.
    Failed(usize),
    /// This step (from 0) cannot be taken back and the person has not allowed it yet.
    NeedsOk(usize),
    /// This step (from 0) needs more access than the person gave.
    NeedsLevel(usize, Level),
    /// The person stopped the run.
    Stopped,
    /// The person is using the computer and their input cannot be held back here.
    Paused,
}

/// What a batch did.
pub(super) struct Report {
    pub(super) steps: Vec<StepReport>,
    pub(super) end: End,
    /// The window after the last step, ids assigned. None when it could not be read.
    pub(super) tree: Option<DesktopTree>,
    /// The steps that ran, with targets that still hold in a later run.
    pub(super) recorded: Vec<Step>,
    /// Whether a step that ran could not be recorded that way.
    pub(super) gaps: bool,
}

/// Plain words for a backend error, for the agent.
pub(super) fn words(error: &noyce_platform::Error) -> String {
    use noyce_platform::Error as E;
    match error {
        E::DesktopWindowGone => "The window is gone. List the windows again.".to_owned(),
        E::DesktopElevated => {
            "This window runs as administrator, and Noyce does not use those.".to_owned()
        }
        E::DesktopElementGone => {
            "The control is no longer there. Take a snapshot and use an id from it.".to_owned()
        }
        E::DesktopNoPattern => "The control cannot do that.".to_owned(),
        E::DesktopSecureFocus => "The keyboard is in a password field, or Noyce cannot tell where it is, so nothing was typed. Click the control to type into first; a password is for the person to fill in.".to_owned(),
        E::DesktopTimeout => "The app did not answer in time.".to_owned(),
        other => other.to_string(),
    }
}

/// Reads the window and gives its controls their ids. Refuses a window that changed hands.
pub(super) fn read(
    backend: &dyn DesktopBackend,
    window: &WindowInfo,
    book: &mut IdBook,
) -> Result<DesktopTree, String> {
    read_fresh(backend, window, book).map(|(tree, _)| tree)
}

/// Reads the window, and says whether the id book was full and started again, so that ids
/// from earlier reads no longer hold.
fn read_fresh(
    backend: &dyn DesktopBackend,
    window: &WindowInfo,
    book: &mut IdBook,
) -> Result<(DesktopTree, bool), String> {
    let mut tree = backend.snapshot(window.window).map_err(|e| words(&e))?;
    if tree.window.pid != window.pid || tree.window.process_started != window.process_started {
        return Err(
            "The window now belongs to another program. List the windows again.".to_owned(),
        );
    }
    // The second guard below the backend's: a secure field's value never leaves here.
    noyce_core::desktop::hide_secure_values(&mut tree.root);
    let restarted = book.assign(&mut tree.root);
    Ok((tree, restarted))
}

/// The same step with targets that still hold in a later run, if they can be described.
fn durable(step: &Step, before: &DesktopNode, after: &DesktopNode) -> Option<Step> {
    let fix = |target: &Target, root: &DesktopNode| match target {
        Target::Id(id) => selector_for(root, *id).map(Target::Selector),
        other => Some(other.clone()),
    };
    let mut out = step.clone();
    if let Some(target) = &step.target {
        out.target = Some(fix(target, before)?);
    }
    if let Some(expect) = &step.expect
        && let Some(target) = expect.target()
    {
        // A control that is gone afterwards was there before.
        let fixed = fix(target, after).or_else(|| fix(target, before))?;
        out.expect = Some(expect.clone().with_target(fixed));
    }
    Some(out)
}

/// Gives the person's input back when the batch ends, however it ends.
struct Unwatch<'a>(&'a dyn DesktopBackend);

impl Drop for Unwatch<'_> {
    fn drop(&mut self) {
        let _ = self.0.watch_input(InputWatch::Off);
    }
}

/// The most characters typed in one go. After each such piece the hold on the person's input is
/// renewed, the place of Stop is read again and a stop is looked for, so Esc or Stop ends a
/// long text within about a second.
const TYPE_PIECE: usize = 48;

/// Types text piece by piece. `between` runs before every later piece; when it says no, the
/// rest is not typed.
fn type_parts(
    backend: &dyn DesktopBackend,
    window: WindowRef,
    handle: u32,
    text: &str,
    between: &mut dyn FnMut() -> bool,
) -> Result<(), noyce_platform::Error> {
    let mut rest = text;
    loop {
        let cut = rest
            .char_indices()
            .nth(TYPE_PIECE)
            .map_or(rest.len(), |(at, _)| at);
        let (piece, later) = rest.split_at(cut);
        type_halves(backend, window, handle, piece, between)?;
        if later.is_empty() || !between() {
            return Ok(());
        }
        rest = later;
    }
}

/// Types one piece, in halves where the system says it is too much for one go.
fn type_halves(
    backend: &dyn DesktopBackend,
    window: WindowRef,
    handle: u32,
    text: &str,
    between: &mut dyn FnMut() -> bool,
) -> Result<(), noyce_platform::Error> {
    let typed = backend.act(window, handle, &Action::TypeText(text.to_owned()));
    let count = text.chars().count();
    if !matches!(typed, Err(noyce_platform::Error::DesktopTooMuchToType)) || count < 2 {
        return typed;
    }
    // Nothing of it was typed: the system refuses before the first key.
    let middle = text
        .char_indices()
        .nth(count / 2)
        .map_or(text.len(), |(at, _)| at);
    let (first, rest) = text.split_at(middle);
    type_halves(backend, window, handle, first, between)?;
    if between() {
        type_halves(backend, window, handle, rest, between)?;
    }
    Ok(())
}

/// Runs `steps` in `window`. Stops at the first step that fails or may not run.
pub(super) fn run(
    backend: &dyn DesktopBackend,
    window: &WindowInfo,
    steps: &[Step],
    book: &mut IdBook,
    ctx: &Ctx<'_>,
) -> Report {
    let mode = || {
        if ctx.lock {
            InputWatch::Lock {
                stop_area: (ctx.stop_area)(),
            }
        } else {
            InputWatch::Watch
        }
    };
    // Where nothing can be watched (no permission yet), the run still works, unguarded by Esc.
    let mut held = backend.watch_input(mode()).unwrap_or(false);
    let _unwatch = Unwatch(backend);
    let stop_at = backend.input().stop;
    let mut seen = backend.input().user;
    let mut report = Report {
        steps: Vec::new(),
        end: End::Done,
        tree: None,
        recorded: Vec::new(),
        gaps: false,
    };
    let win: WindowRef = window.window;
    // Whether the person stopped the run, or (where input cannot be held back) touched the
    // computer since Noyce's own last act.
    let halted = |held: bool, seen: u64| {
        let now = backend.input();
        if (ctx.stopped)() || now.stop != stop_at {
            Some(End::Stopped)
        } else if !held && now.user != seen {
            Some(End::Paused)
        } else {
            None
        }
    };

    for (index, step) in steps.iter().enumerate() {
        if let Some(end) = halted(held, seen) {
            report.end = end;
            break;
        }
        let fail = |report: &mut Report, did: String, why: String| {
            report.steps.push(StepReport {
                step: index + 1,
                did,
                result: why,
            });
            report.end = End::Failed(index);
        };
        // An id the agent holds would now mean another control.
        let fresh = read_fresh(backend, window, book).and_then(|(tree, restarted)| {
            if restarted && matches!(step.target, Some(Target::Id(_))) {
                Err("So many controls were read that the ids start again. Take a snapshot and use ids from it.".to_owned())
            } else {
                Ok(tree)
            }
        });
        let before = match fresh {
            Ok(tree) => tree,
            Err(why) => {
                fail(&mut report, step.op.as_str().to_owned(), why);
                break;
            }
        };
        let node = step
            .target
            .as_ref()
            .and_then(|t| resolve(&before.window, &before.root, t));
        let focused = before.root.focused();
        // A step with no target acts where the keyboard is.
        let did = status_text(step, node.or(focused.filter(|_| step.target.is_none())));
        // The window may have become another page or app since the person said yes.
        if step.op != Op::WaitFor
            && let Err(why) = (ctx.may_act)(&before.window)
        {
            fail(&mut report, did, why);
            break;
        }
        if let Some(target) = &step.target
            && node.is_none()
            && !matches!(target, Target::Point { .. })
            && step.op != Op::WaitFor
        {
            let what = noyce_core::desktop::target_words(target);
            fail(
                &mut report,
                did,
                format!("{what} is not in the window now. Take a snapshot and use an id from it."),
            );
            break;
        }
        // Typing with no target goes where the keyboard is: never into a secret.
        let types = match step.op {
            Op::Type => true,
            Op::Key => step
                .value
                .as_deref()
                .and_then(|v| parse_key(v).ok())
                .is_some_and(|k| !is_navigation_key(&k)),
            _ => false,
        };
        if types && node.is_none() && focused.is_some_and(|n| n.states.password) {
            fail(
                &mut report,
                did,
                "The keyboard is in a password field, and Noyce never types into one. Ask the person to fill it in.".to_owned(),
            );
            break;
        }
        let actions = match to_actions(step, &before.window, node) {
            Ok(actions) => actions,
            Err(why) => {
                fail(&mut report, did, why.to_string());
                break;
            }
        };
        let system_key = actions.iter().find_map(|action| match action {
            Action::Key(chord)
                if leaves_the_app(chord, COMMAND_KEY) || (SHELL_KEYS && opens_a_shell(chord)) =>
            {
                Some(key_words(chord))
            }
            _ => None,
        });
        if let Some(key) = system_key {
            fail(&mut report, did, PlanError::SystemKey(key).to_string());
            break;
        }
        if !clicks_inside(&actions, &before.window) {
            fail(
                &mut report,
                did,
                "That control is outside the window. Scroll it into view first.".to_owned(),
            );
            break;
        }
        // The yes was for this step as the person read it: the same place and the same words.
        let risky = is_consequential(step, node, focused)
            || clicks_consequence(&actions, node)
            || answers_consequence(step, node, focused, &before.root)
            || drops_on_consequence(step, &before.window, &before.root);
        if risky
            && !ctx
                .approved
                .iter()
                .any(|(at, words)| *at == index && *words == did)
        {
            report.end = End::NeedsOk(index);
            break;
        }
        if let Some(needed) = actions.iter().map(needed_level).max()
            && needed > ctx.level
        {
            report.end = End::NeedsLevel(index, needed);
            break;
        }

        // Ask for the hold again: it ends by itself when nobody does.
        if ctx.lock {
            held = backend.watch_input(mode()).unwrap_or(false);
        }
        let place = match &step.target {
            Some(Target::Point { x, y }) => Some(Rect {
                x: before.window.bounds.x + x,
                y: before.window.bounds.y + y,
                w: 1,
                h: 1,
            }),
            _ => node.and_then(|n| n.bounds),
        };
        (ctx.on_step)(StepEvent {
            text: did.clone(),
            target: place,
            op: step.op,
            window: before.window.bounds,
            locked: held,
        });
        if place.is_some() && !ctx.glide.is_zero() {
            std::thread::sleep(ctx.glide);
        }
        // The person may have said stop while the pointer was on its way.
        if let Some(end) = halted(held, seen) {
            report.end = end;
            break;
        }

        let handle = node.map_or(0, |n| n.handle);
        // Between the parts of a long text: keep the hold, and give way to a stop.
        let mut stop = None;
        let mut between = || {
            stop = halted(held, seen);
            // A stop gave the person their input back: it is not taken again.
            if stop.is_none() && ctx.lock {
                held = backend.watch_input(mode()).unwrap_or(false);
            }
            stop.is_none()
        };
        let acted = actions.iter().try_for_each(|action| match action {
            Action::TypeText(text) => type_parts(backend, win, handle, text, &mut between),
            other => backend.act(win, handle, other),
        });
        if let Some(end) = stop {
            report.steps.push(StepReport {
                step: index + 1,
                did,
                result: "stopped part way through the text".to_owned(),
            });
            report.end = end;
            break;
        }
        if let Err(error) = acted {
            fail(&mut report, did, words(&error));
            break;
        }
        seen = backend.input().user;

        // Let the app answer, then look.
        let started = Instant::now();
        let mut seq = before.seq;
        let after = loop {
            let wait = if step.expect.is_some() { POLL } else { SETTLE };
            if let Ok(next) = backend.wait_change(win, seq, wait) {
                seq = next;
            }
            let tree = match read(backend, window, book) {
                Ok(tree) => tree,
                Err(why) => break Err(why),
            };
            let Some(expect) = &step.expect else {
                break Ok(tree);
            };
            match check(expect, &tree.window, &tree.root) {
                Ok(()) => break Ok(tree),
                Err(miss) if started.elapsed() >= Duration::from_millis(STEP_TIMEOUT_MS) => {
                    report.tree = Some(tree);
                    break Err(format!(
                        "Done, but the check did not hold: expected {}, found {}.",
                        miss.expected, miss.found
                    ));
                }
                Err(_) => {
                    if matches!(halted(true, seen), Some(End::Stopped)) {
                        break Err(String::new());
                    }
                    // A long wait: keep the hold, and learn where Stop is by now.
                    if ctx.lock {
                        let _ = backend.watch_input(mode());
                    }
                }
            }
        };
        match after {
            Ok(tree) => {
                match durable(step, &before.root, &tree.root) {
                    Some(kept) => report.recorded.push(kept),
                    None => report.gaps = true,
                }
                report.steps.push(StepReport {
                    step: index + 1,
                    did,
                    result: "done".to_owned(),
                });
                report.tree = Some(tree);
            }
            Err(why) if why.is_empty() => {
                report.end = End::Stopped;
                break;
            }
            // The step closed its own window (Escape or OK in a question): it did its work.
            Err(_)
                if backend
                    .windows()
                    .is_ok_and(|open| open.iter().all(|w| w.window != win)) =>
            {
                report.steps.push(StepReport {
                    step: index + 1,
                    did,
                    result: "done, and the window closed".to_owned(),
                });
                if let Some(next) = steps.get(index + 1) {
                    report.steps.push(StepReport {
                        step: index + 2,
                        did: next.op.as_str().to_owned(),
                        result: words(&noyce_platform::Error::DesktopWindowGone),
                    });
                    report.end = End::Failed(index + 1);
                }
                break;
            }
            Err(why) => {
                fail(&mut report, did, why);
                break;
            }
        }
    }
    // Esc while the last step settled still counts.
    if report.end == End::Done && matches!(halted(true, seen), Some(End::Stopped)) {
        report.end = End::Stopped;
    }
    if report.tree.is_none() {
        report.tree = read(backend, window, book).ok();
    }
    report
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use noyce_core::desktop::{
        Action, ActionKind, AppId, Expect, NodeId, NodeStates, Role, Selector,
    };
    use noyce_platform::desktop::{InputSeq, OcrLine, Picture};
    use std::sync::Mutex;

    type OnAct = Box<dyn Fn(&mut DesktopNode, u32, &Action) + Send + Sync>;

    /// A window that lives in memory.
    pub(in crate::desktop) struct Fake {
        pub(in crate::desktop) info: WindowInfo,
        pub(in crate::desktop) root: Mutex<DesktopNode>,
        pub(in crate::desktop) acts: Mutex<Vec<(u32, Action)>>,
        pub(in crate::desktop) watches: Mutex<Vec<InputWatch>>,
        pub(in crate::desktop) input: Mutex<InputSeq>,
        /// Whether this system can hold input back.
        pub(in crate::desktop) can_hold: bool,
        /// The longest text this system types in one go.
        pub(in crate::desktop) type_max: usize,
        /// Whether the window was closed.
        gone: std::sync::atomic::AtomicBool,
        on_act: OnAct,
    }

    fn control(role: Role, name: &str, handle: u32, actions: &[ActionKind]) -> DesktopNode {
        let mut node = DesktopNode::new(role, name);
        node.handle = handle;
        node.actions = actions.to_vec();
        node.states = NodeStates {
            enabled: true,
            ..NodeStates::default()
        };
        node.bounds = Some(Rect {
            x: 110,
            y: 100 + 30 * handle as i32,
            w: 80,
            h: 20,
        });
        node
    }

    pub(in crate::desktop) fn info(app: &str, title: &str) -> WindowInfo {
        WindowInfo {
            window: WindowRef(7),
            app: AppId(app.to_owned()),
            app_name: title.to_owned(),
            title: title.to_owned(),
            pid: 42,
            process_started: 1,
            focused: true,
            elevated: false,
            bounds: Rect {
                x: 100,
                y: 100,
                w: 400,
                h: 300,
            },
        }
    }

    impl Fake {
        /// A settings window: a checkbox, a text field, a password field, Save and Delete.
        pub(in crate::desktop) fn settings() -> Self {
            let mut root = DesktopNode::new(Role::Window, "Settings");
            let mut secret = control(Role::Edit, "Password", 3, &[ActionKind::SetValue]);
            secret.states.password = true;
            let mut address = control(
                Role::Edit,
                "Address",
                2,
                &[ActionKind::SetValue, ActionKind::Focus],
            );
            address.value = Some(String::new());
            let mut proxy = control(Role::CheckBox, "Use a proxy", 1, &[ActionKind::Toggle]);
            proxy.states.checked = Some(false);
            root.children = vec![
                proxy,
                address,
                secret,
                control(Role::Button, "Save", 4, &[ActionKind::Invoke]),
                control(Role::Button, "Delete account", 5, &[ActionKind::Invoke]),
            ];
            Self::new(info("settings.exe", "Settings"), root)
        }

        pub(in crate::desktop) fn new(info: WindowInfo, root: DesktopNode) -> Self {
            Self {
                info,
                root: Mutex::new(root),
                acts: Mutex::new(Vec::new()),
                watches: Mutex::new(Vec::new()),
                input: Mutex::new(InputSeq::default()),
                can_hold: true,
                type_max: usize::MAX,
                gone: std::sync::atomic::AtomicBool::new(false),
                on_act: Box::new(|root, handle, action| {
                    let Some(node) = root.children.iter_mut().find(|n| n.handle == handle) else {
                        return;
                    };
                    match action {
                        Action::Toggle => {
                            node.states.checked = node.states.checked.map(|on| !on);
                        }
                        Action::SetValue(text) => node.value = Some(text.clone()),
                        Action::Focus => node.states.focused = true,
                        _ => {}
                    }
                }),
            }
        }

        pub(in crate::desktop) fn acted(&self) -> Vec<(u32, Action)> {
            self.acts.lock().expect("acts").clone()
        }
    }

    impl DesktopBackend for Fake {
        fn windows(&self) -> Result<Vec<WindowInfo>, noyce_platform::Error> {
            if self.gone.load(std::sync::atomic::Ordering::Relaxed) {
                return Ok(Vec::new());
            }
            Ok(vec![self.info.clone()])
        }
        fn snapshot(&self, window: WindowRef) -> Result<DesktopTree, noyce_platform::Error> {
            if window != self.info.window || self.gone.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(noyce_platform::Error::DesktopWindowGone);
            }
            Ok(DesktopTree {
                window: self.info.clone(),
                root: self.root.lock().expect("root").clone(),
                truncated: false,
                seq: self.acts.lock().expect("acts").len() as u64 + 1,
            })
        }
        fn act(
            &self,
            _window: WindowRef,
            handle: u32,
            action: &Action,
        ) -> Result<(), noyce_platform::Error> {
            if let Action::TypeText(text) = action
                && text.chars().count() > self.type_max
            {
                return Err(noyce_platform::Error::DesktopTooMuchToType);
            }
            self.acts
                .lock()
                .expect("acts")
                .push((handle, action.clone()));
            if *action == Action::CloseWindow {
                self.gone.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            (self.on_act)(&mut self.root.lock().expect("root"), handle, action);
            Ok(())
        }
        fn wait_change(
            &self,
            _window: WindowRef,
            after_seq: u64,
            _timeout: Duration,
        ) -> Result<u64, noyce_platform::Error> {
            let now = self.acts.lock().expect("acts").len() as u64 + 1;
            if now > after_seq {
                Ok(now)
            } else {
                Err(noyce_platform::Error::DesktopTimeout)
            }
        }
        fn capture(
            &self,
            _window: WindowRef,
            _region: Option<Rect>,
        ) -> Result<Picture, noyce_platform::Error> {
            Ok(Picture {
                rgba: vec![255; 4 * 4 * 2],
                width: 4,
                height: 2,
            })
        }
        fn ocr(
            &self,
            _window: WindowRef,
            _region: Option<Rect>,
        ) -> Result<Vec<OcrLine>, noyce_platform::Error> {
            Ok(Vec::new())
        }
        fn bring_to_front(&self, _window: WindowRef) -> Result<(), noyce_platform::Error> {
            Ok(())
        }
        fn watch_input(&self, mode: InputWatch) -> Result<bool, noyce_platform::Error> {
            self.watches.lock().expect("watches").push(mode);
            Ok(self.can_hold && matches!(mode, InputWatch::Lock { .. }))
        }
        fn input(&self) -> InputSeq {
            *self.input.lock().expect("input")
        }
        fn release(&self, _window: WindowRef) {}
    }

    fn by_name(role: Role, name: &str) -> Option<Target> {
        Some(Target::Selector(Selector {
            role: Some(role),
            name: Some(name.to_owned()),
            ..Selector::default()
        }))
    }

    fn step(op: Op, target: Option<Target>, value: Option<&str>) -> Step {
        Step {
            op,
            target,
            value: value.map(str::to_owned),
            to: None,
            expect: None,
            consequential: false,
        }
    }

    fn go(fake: &Fake, steps: &[Step], level: Level, approved: &[(usize, &str)]) -> Report {
        let approved: Vec<(usize, String)> = approved
            .iter()
            .map(|(at, words)| (*at, (*words).to_owned()))
            .collect();
        let ctx = Ctx {
            level,
            approved: &approved,
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| false,
            on_step: &|_| {},
        };
        run(fake, &fake.info, steps, &mut IdBook::new(), &ctx)
    }

    #[test]
    fn a_step_that_closes_its_window_is_done() {
        let close = step(Op::CloseWindow, None, None);
        let report = go(
            &Fake::settings(),
            std::slice::from_ref(&close),
            Level::Full,
            &[],
        );
        assert_eq!(report.end, End::Done);
        assert_eq!(report.steps[0].result, "done, and the window closed");
        // A step after it has no window to act in.
        let save = step(Op::Invoke, by_name(Role::Button, "Save"), None);
        let fake = Fake::settings();
        let report = go(&fake, &[close, save], Level::Full, &[]);
        assert_eq!(report.end, End::Failed(1));
        assert_eq!(report.steps.len(), 2);
        assert_eq!(fake.acted().len(), 1);
    }

    #[test]
    fn a_batch_runs_checks_and_records() {
        let fake = Fake::settings();
        let mut tick = step(Op::Invoke, by_name(Role::CheckBox, "Use a proxy"), None);
        tick.expect = Some(Expect::Checked {
            target: by_name(Role::CheckBox, "Use a proxy").expect("target"),
            on: true,
        });
        let fill = step(
            Op::SetText,
            by_name(Role::Edit, "Address"),
            Some("10.0.0.1"),
        );
        let report = go(&fake, &[tick, fill], Level::Full, &[]);
        assert_eq!(report.end, End::Done);
        assert_eq!(report.steps.len(), 2);
        assert!(report.steps.iter().all(|s| s.result == "done"));
        assert_eq!(
            fake.acted(),
            vec![
                (1, Action::Toggle),
                (2, Action::SetValue("10.0.0.1".into()))
            ]
        );
        assert_eq!(report.recorded.len(), 2);
        assert!(!report.gaps);
        // The typed text is not in what the person is shown.
        assert!(
            !report.steps[1].did.contains("10.0.0.1"),
            "{}",
            report.steps[1].did
        );
        // Held back while it ran, given back at the end.
        let watches = fake.watches.lock().expect("watches").clone();
        assert!(matches!(watches[0], InputWatch::Lock { .. }));
        assert_eq!(watches.last(), Some(&InputWatch::Off));
    }

    #[test]
    fn ids_from_a_snapshot_work_and_are_recorded_as_selectors() {
        let fake = Fake::settings();
        let mut book = IdBook::new();
        let tree = read(&fake, &fake.info, &mut book).expect("read");
        let save: NodeId = tree
            .root
            .find(&|n| n.name == "Save")
            .and_then(|n| n.id)
            .expect("id");
        let ctx = Ctx {
            level: Level::Click,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: false,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| false,
            on_step: &|_| {},
        };
        let press = step(Op::Invoke, Some(Target::Id(save)), None);
        let report = run(&fake, &fake.info, &[press], &mut book, &ctx);
        assert_eq!(report.end, End::Done);
        assert_eq!(fake.acted(), vec![(4, Action::Invoke)]);
        assert!(matches!(
            report.recorded[0].target,
            Some(Target::Selector(_))
        ));
        // Not asked to hold input back: it only watched.
        assert_eq!(fake.watches.lock().expect("watches")[0], InputWatch::Watch);
    }

    #[test]
    fn a_stop_button_drawn_after_the_batch_began_is_let_through() {
        let fake = Fake::settings();
        // The app draws Stop, and says where, only once the first step is under way.
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let area = Rect {
            x: 1000,
            y: 14,
            w: 560,
            h: 48,
        };
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| {
                (asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) > 0).then_some(area)
            },
            glide: Duration::ZERO,
            stopped: &|| false,
            on_step: &|_| {},
        };
        let tick = step(Op::Invoke, by_name(Role::CheckBox, "Use a proxy"), None);
        let report = run(&fake, &fake.info, &[tick], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Done);
        let watches = fake.watches.lock().expect("watches").clone();
        assert_eq!(watches[0], InputWatch::Lock { stop_area: None });
        assert!(
            watches.contains(&InputWatch::Lock {
                stop_area: Some(area)
            }),
            "{watches:?}"
        );
    }

    #[test]
    fn a_failed_check_ends_the_batch() {
        let fake = Fake::settings();
        let mut press = step(Op::Invoke, by_name(Role::Button, "Save"), None);
        press.expect = Some(Expect::TitleContains {
            text: "Saved".to_owned(),
        });
        let fill = step(Op::SetText, by_name(Role::Edit, "Address"), Some("x"));
        let started = Instant::now();
        let report = go(&fake, &[press, fill], Level::Full, &[]);
        assert_eq!(report.end, End::Failed(0));
        assert!(
            report.steps[0].result.contains("expected"),
            "{:?}",
            report.steps
        );
        assert!(started.elapsed() >= Duration::from_millis(STEP_TIMEOUT_MS));
        assert_eq!(fake.acted().len(), 1, "the second step did not run");
        assert!(report.tree.is_some());
    }

    #[test]
    fn what_cannot_be_taken_back_waits_for_the_person() {
        let fake = Fake::settings();
        let delete = step(Op::Invoke, by_name(Role::Button, "Delete account"), None);
        let report = go(&fake, std::slice::from_ref(&delete), Level::Full, &[]);
        assert_eq!(report.end, End::NeedsOk(0));
        assert!(fake.acted().is_empty());
        // A yes for other words, such as for what the step was before the window changed.
        let other = [(0, "Clicking Save")];
        let report = go(&fake, std::slice::from_ref(&delete), Level::Full, &other);
        assert_eq!(report.end, End::NeedsOk(0));
        let report = go(
            &fake,
            &[delete],
            Level::Full,
            &[(0, "Clicking Delete account")],
        );
        assert_eq!(report.end, End::Done);
        assert_eq!(fake.acted(), vec![(5, Action::Invoke)]);
    }

    #[test]
    fn a_window_that_became_off_limits_stops_the_batch() {
        let fake = Fake::settings();
        let tick = step(Op::Invoke, by_name(Role::CheckBox, "Use a proxy"), None);
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Err("This window can only be looked at.".to_owned()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| false,
            on_step: &|_| {},
        };
        let report = run(&fake, &fake.info, &[tick], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Failed(0));
        assert_eq!(report.steps[0].result, "This window can only be looked at.");
        assert!(fake.acted().is_empty());
    }

    #[test]
    fn a_step_above_the_allowed_level_does_not_run() {
        let fake = Fake::settings();
        let fill = step(Op::SetText, by_name(Role::Edit, "Address"), Some("x"));
        let report = go(&fake, &[fill], Level::Click, &[]);
        assert_eq!(report.end, End::NeedsLevel(0, Level::Full));
        assert!(fake.acted().is_empty());
    }

    #[test]
    fn passwords_are_never_typed() {
        let fake = Fake::settings();
        let fill = step(
            Op::SetText,
            by_name(Role::Edit, "Password"),
            Some("hunter2"),
        );
        let report = go(&fake, &[fill], Level::Full, &[]);
        assert_eq!(report.end, End::Failed(0));
        assert!(report.steps[0].result.contains("password field"));
        // Nor where the keyboard already is.
        fake.root.lock().expect("root").children[2].states.focused = true;
        let report = go(
            &fake,
            &[step(Op::Type, None, Some("hunter2"))],
            Level::Full,
            &[],
        );
        assert_eq!(report.end, End::Failed(0));
        assert!(fake.acted().is_empty());
        assert!(!format!("{:?}", report.steps).contains("hunter2"));
    }

    fn typed(fake: &Fake) -> Vec<String> {
        fake.acted()
            .into_iter()
            .filter_map(|(_, action)| match action {
                Action::TypeText(text) => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_long_text_is_typed_in_parts_and_arrives_whole() {
        let mut fake = Fake::settings();
        fake.type_max = 3;
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| false,
            on_step: &|_| {},
        };
        let text = "gr\u{fc}\u{df}e, \u{4f60}\u{597d}!";
        let write = step(Op::Type, by_name(Role::Edit, "Address"), Some(text));
        let report = run(&fake, &fake.info, &[write], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Done);
        let parts = typed(&fake);
        assert!(parts.len() > 1 && parts.iter().all(|part| part.chars().count() <= 3));
        assert_eq!(parts.concat(), text);
        // The hold is asked for again before each later part.
        assert!(fake.watches.lock().expect("watches").len() > parts.len());
    }

    #[test]
    fn esc_ends_a_long_text_part_way() {
        let mut fake = Fake::settings();
        fake.type_max = 2;
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            // The person stops it once the first part is in.
            stopped: &|| !typed(&fake).is_empty(),
            on_step: &|_| {},
        };
        let write = step(Op::Type, by_name(Role::Edit, "Address"), Some("abcdefgh"));
        let report = run(&fake, &fake.info, &[write], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Stopped);
        assert_eq!(typed(&fake), ["ab"]);
        assert_eq!(report.steps[0].result, "stopped part way through the text");
    }

    #[test]
    fn a_long_text_goes_in_short_pieces_so_stop_is_never_far() {
        // The system would take it all in one go; it is still typed piece by piece.
        let fake = Fake::settings();
        let text = "The quick brown fox jumps over the lazy dog. ".repeat(6);
        let area = Rect {
            x: 1,
            y: 2,
            w: 3,
            h: 4,
        };
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            // The Stop bar is drawn once the typing has begun.
            stop_area: &|| (!typed(&fake).is_empty()).then_some(area),
            glide: Duration::ZERO,
            stopped: &|| typed(&fake).len() == 2,
            on_step: &|_| {},
        };
        let write = step(Op::Type, by_name(Role::Edit, "Address"), Some(&text));
        let report = run(&fake, &fake.info, &[write], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Stopped);
        let parts = typed(&fake);
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|part| part.chars().count() == TYPE_PIECE));
        // After the first piece the hold knows where Stop is.
        assert!(
            fake.watches
                .lock()
                .expect("watches")
                .contains(&InputWatch::Lock {
                    stop_area: Some(area)
                })
        );
    }

    #[test]
    fn esc_stops_the_step_that_was_about_to_run() {
        let fake = Fake::settings();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| false,
            // The person presses Esc while the pointer is on its way to the second control.
            on_step: &|_| {
                if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                    fake.input.lock().expect("input").stop += 1;
                }
            },
        };
        let tick = step(Op::Invoke, by_name(Role::CheckBox, "Use a proxy"), None);
        let steps = [tick.clone(), tick.clone(), tick];
        let report = run(&fake, &fake.info, &steps, &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Stopped);
        assert_eq!(fake.acted().len(), 1);
        assert_eq!(
            fake.watches.lock().expect("watches").last(),
            Some(&InputWatch::Off)
        );
    }

    #[test]
    fn the_stop_button_in_the_app_stops_too() {
        let fake = Fake::settings();
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| true,
            on_step: &|_| {},
        };
        let tick = step(Op::Invoke, by_name(Role::CheckBox, "Use a proxy"), None);
        let report = run(&fake, &fake.info, &[tick], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Stopped);
        assert!(fake.acted().is_empty());
    }

    #[test]
    fn where_input_cannot_be_held_the_persons_touch_pauses() {
        let mut fake = Fake::settings();
        fake.can_hold = false;
        // A touch before the run began does not count.
        fake.input.lock().expect("input").user = 5;
        let tick = step(Op::Invoke, by_name(Role::CheckBox, "Use a proxy"), None);
        let report = go(&fake, std::slice::from_ref(&tick), Level::Full, &[]);
        assert_eq!(report.end, End::Done);
        // One during it does.
        let ctx = Ctx {
            level: Level::Full,
            approved: &[],
            may_act: &|_| Ok(()),
            lock: true,
            stop_area: &|| None,
            glide: Duration::ZERO,
            stopped: &|| false,
            on_step: &|_| fake.input.lock().expect("input").user += 1,
        };
        let report = run(&fake, &fake.info, &[tick], &mut IdBook::new(), &ctx);
        assert_eq!(report.end, End::Paused);
        assert_eq!(fake.acted().len(), 1, "only the first run acted");
    }

    #[test]
    fn a_window_that_changed_hands_is_refused() {
        let fake = Fake::settings();
        let mut other = fake.info.clone();
        other.pid = 43;
        let why = read(&fake, &other, &mut IdBook::new()).expect_err("refused");
        assert!(why.contains("another program"));
    }

    #[test]
    fn a_missing_control_says_so() {
        let fake = Fake::settings();
        let press = step(Op::Invoke, by_name(Role::Button, "Apply"), None);
        let report = go(&fake, &[press], Level::Full, &[]);
        assert_eq!(report.end, End::Failed(0));
        assert!(report.steps[0].result.contains("not in the window"));
    }
}
