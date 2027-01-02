//! Reads a window's controls over the accessibility bus, level by level, many calls at a time.

use std::collections::HashMap;

use futures_util::future::{join, join_all, join4, join5};
use futures_util::stream::{self, StreamExt as _};
use noyce_core::desktop::{ActionKind, DesktopNode, MAX_DEPTH, MAX_NODES, NodeStates, Rect, Role};
use zbus::OwnedObjectPath;

use super::bus::{
    ACCESSIBLE, ACTION, APPLICATION, Bus, COMPONENT, EDITABLE, Obj, SELECTION, TEXT, VALUE,
};
use crate::Error;

/// Controls asked about at the same time. Each one is about eight calls.
const AT_ONCE: usize = 48;
/// Longest value kept, enough for every check an agent may ask.
const VALUE_READ_CHARS: i32 = 2_000;
/// Values fetched per read.
const MAX_VALUE_READS: usize = 300;
/// Most actions looked at per control.
const MAX_ACTIONS: i32 = 8;
/// A control that says it has more children than this is asked for them one by one: a
/// spreadsheet may claim billions.
const MAX_CHILDREN_AT_ONCE: i32 = 20_000;

/// Role numbers of the AT-SPI protocol (`AtspiRole`), which never change.
pub(super) mod role {
    pub(in super::super) const ALERT: u32 = 2;
    pub(in super::super) const CHECK_BOX: u32 = 7;
    pub(in super::super) const CHECK_MENU_ITEM: u32 = 8;
    pub(in super::super) const COLOR_CHOOSER: u32 = 9;
    pub(in super::super) const COMBO_BOX: u32 = 11;
    pub(in super::super) const DIALOG: u32 = 16;
    pub(in super::super) const FILE_CHOOSER: u32 = 19;
    pub(in super::super) const FRAME: u32 = 23;
    pub(in super::super) const PASSWORD_TEXT: u32 = 40;
    pub(in super::super) const RADIO_BUTTON: u32 = 44;
    pub(in super::super) const RADIO_MENU_ITEM: u32 = 45;
    pub(in super::super) const TOGGLE_BUTTON: u32 = 62;
    pub(in super::super) const WINDOW: u32 = 69;
    pub(in super::super) const SWITCH: u32 = 130;
}

/// State bits of the AT-SPI protocol (`AtspiStateType`).
pub(super) mod state {
    pub(in super::super) const ACTIVE: u32 = 1;
    pub(in super::super) const CHECKED: u32 = 4;
    pub(in super::super) const EDITABLE: u32 = 7;
    pub(in super::super) const ENABLED: u32 = 8;
    pub(in super::super) const EXPANDABLE: u32 = 9;
    pub(in super::super) const EXPANDED: u32 = 10;
    pub(in super::super) const FOCUSABLE: u32 = 11;
    pub(in super::super) const FOCUSED: u32 = 12;
    pub(in super::super) const MULTISELECTABLE: u32 = 18;
    pub(in super::super) const PRESSED: u32 = 20;
    pub(in super::super) const SELECTABLE: u32 = 22;
    pub(in super::super) const SELECTED: u32 = 23;
    pub(in super::super) const SENSITIVE: u32 = 24;
    pub(in super::super) const SHOWING: u32 = 25;
    pub(in super::super) const VERTICAL: u32 = 29;
    pub(in super::super) const INDETERMINATE: u32 = 32;
    pub(in super::super) const CHECKABLE: u32 = 41;
    pub(in super::super) const READ_ONLY: u32 = 43;
}

/// The states of a control, as the two words the protocol sends.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct States(u64);

impl States {
    pub(super) fn from_words(words: &[u32]) -> Self {
        let word = |i: usize| u64::from(words.get(i).copied().unwrap_or(0));
        Self(word(0) | word(1) << 32)
    }

    pub(super) fn has(self, bit: u32) -> bool {
        self.0 >> bit & 1 == 1
    }
}

pub(super) fn role_of(number: u32) -> Role {
    match number {
        role::FRAME | role::WINDOW | 28 => Role::Window,
        role::ALERT | role::DIALOG | role::FILE_CHOOSER | role::COLOR_CHOOSER | 22 => Role::Dialog,
        // Push button, toggle button, push button that opens a menu.
        43 | role::TOGGLE_BUTTON | 129 => Role::Button,
        // Date editor, password, text, autocomplete, edit bar, entry.
        12 | role::PASSWORD_TEXT | 61 | 76 | 77 | 79 => Role::Edit,
        // Label, caption, heading, static text.
        29 | 81 | 83 | 116 => Role::Text,
        role::CHECK_BOX | role::SWITCH => Role::CheckBox,
        role::RADIO_BUTTON => Role::RadioButton,
        role::COMBO_BOX => Role::ComboBox,
        // List, list box, description list.
        31 | 98 | 121 => Role::List,
        32 => Role::ListItem,
        33 | 41 => Role::Menu,
        34 => Role::MenuBar,
        role::CHECK_MENU_ITEM | 35 | role::RADIO_MENU_ITEM | 59 => Role::MenuItem,
        38 => Role::Tab,
        37 => Role::TabItem,
        65 => Role::Tree,
        91 => Role::TreeItem,
        55 | 66 => Role::Table,
        90 => Role::Row,
        56 => Role::Cell,
        88 => Role::Link,
        26 | 27 => Role::Image,
        // Form, grouping.
        87 | 99 => Role::Group,
        // Canvas, drawing area, filler, glass pane, layered pane, option pane, panel, root pane,
        // scroll pane, split pane, viewport.
        6 | 18 | 20 | 24 | 30 | 36 | 39 | 46 | 49 | 53 | 68 => Role::Pane,
        63 => Role::ToolBar,
        48 => Role::ScrollBar,
        15 | 51 => Role::Slider,
        52 => Role::Spinner,
        42 | 103 => Role::ProgressBar,
        // HTML container, terminal, and the kinds of document.
        25 | 60 | 82 | 92..=96 => Role::Document,
        54 => Role::StatusBar,
        10 | 47 | 57 | 58 | 71 => Role::Header,
        _ => Role::Other,
    }
}

/// Whether a control is a secure field. Toolkits say it in different ways: by the role, or by
/// an attribute of a plain field (browsers and apps built on them).
pub(super) fn is_password(role: u32, attributes: &HashMap<String, String>) -> bool {
    let says = |key: &str| {
        attributes
            .get(key)
            .is_some_and(|v| v.to_ascii_lowercase().contains("password"))
    };
    role == role::PASSWORD_TEXT
        || says("type")
        || says("text-input-type")
        || says("input-type")
        || says("xml-roles")
}

fn is_checkable(number: u32, states: States) -> bool {
    matches!(
        number,
        role::CHECK_BOX
            | role::CHECK_MENU_ITEM
            | role::RADIO_BUTTON
            | role::RADIO_MENU_ITEM
            | role::TOGGLE_BUTTON
            | role::SWITCH
    ) || states.has(state::CHECKABLE)
}

/// The position of the action that presses, opens or switches the control. Toolkits name the
/// same thing differently, and some also offer actions that are something else (a context menu).
pub(super) fn action_named(names: &[String], wanted: &[&str]) -> Option<i32> {
    wanted
        .iter()
        .find_map(|w| names.iter().position(|n| n.eq_ignore_ascii_case(w)))
        .and_then(|i| i32::try_from(i).ok())
}

pub(super) const PRESS: &[&str] = &[
    "click",
    "press",
    "activate",
    "jump",
    "open",
    "dodefault",
    "toggle",
    "check",
    "uncheck",
    "select",
    // All a menu of Qt's menu bar offers. Last: where there is another way, this one opens a
    // menu beside the control.
    "showmenu",
];
pub(super) const TOGGLE: &[&str] = &[
    "toggle",
    "check",
    "uncheck",
    "click",
    "press",
    "activate",
    "dodefault",
];
pub(super) const EXPAND: &[&str] = &[
    "expand or contract",
    "expand",
    "collapse",
    "open",
    "press",
    "click",
    "activate",
    "dodefault",
    "showmenu",
];

/// What acting on a control needs to know about it.
#[derive(Debug, Clone)]
pub(super) struct Element {
    pub(super) obj: Obj,
    pub(super) role: Role,
    pub(super) actions: Vec<String>,
    pub(super) expanded: Option<bool>,
    pub(super) bounds: Option<Rect>,
    pub(super) multiselect: bool,
    /// Its text can be replaced.
    pub(super) editable: bool,
    /// It holds a number that can be set.
    pub(super) number: bool,
    pub(super) vertical: bool,
    /// It can choose among its children.
    pub(super) selects: bool,
    pub(super) parent: Option<usize>,
    pub(super) children: Vec<usize>,
    /// Which child of its parent it is.
    pub(super) index: i32,
    pub(super) name: String,
}

/// One read of a window.
pub(super) struct Read {
    pub(super) root: DesktopNode,
    pub(super) truncated: bool,
    /// `elements[handle]` is the control of each node.
    pub(super) elements: Vec<Element>,
}

/// A control waiting to be read.
struct Next {
    obj: Obj,
    parent: Option<usize>,
    index: i32,
}

/// What was learned about one control.
struct Found {
    node: DesktopNode,
    element: Element,
    children: Vec<Obj>,
    /// It said it has more children than were fetched.
    more: bool,
    /// Its parent may choose it.
    selectable: bool,
}

/// A number the way a person writes it: `50`, `0.5`.
pub(super) fn number_text(value: f64) -> String {
    let rounded = (value * 1_000.0).round() / 1_000.0;
    format!("{rounded}")
}

fn on_screen((x, y, w, h): (i32, i32, i32, i32)) -> Option<Rect> {
    // A control that is not drawn says it is at the smallest number there is.
    const FAR: i32 = 1_000_000;
    (w > 0
        && h > 0
        && w < FAR
        && h < FAR
        && x.abs_diff(0) < FAR as u32
        && y.abs_diff(0) < FAR as u32)
        .then_some(Rect { x, y, w, h })
}

/// The text a field holds. Never called for a secure field.
async fn text_of(bus: &Bus, obj: &Obj) -> Option<String> {
    let count: i32 = bus.get(obj, TEXT, "CharacterCount").await.ok()?;
    if count <= 0 {
        return Some(String::new());
    }
    let end = count.min(VALUE_READ_CHARS);
    let text: String = bus.call(obj, TEXT, "GetText", &(0i32, end)).await.ok()?;
    Some(readable(&text))
}

/// Text without the marks that stand for a picture or another control inside it. Those
/// controls are in the tree themselves.
fn readable(text: &str) -> String {
    const INSIDE: char = '\u{fffc}';
    if text.contains(INSIDE) {
        text.replace(INSIDE, "").trim().to_owned()
    } else {
        text.to_owned()
    }
}

/// The name of the chosen item of a dropdown.
async fn chosen(bus: &Bus, obj: &Obj) -> Option<String> {
    let item: (String, OwnedObjectPath) = bus
        .call(obj, SELECTION, "GetSelectedChild", &(0i32,))
        .await
        .ok()?;
    let item = Obj::from(item);
    if item.is_null() {
        return None;
    }
    bus.get::<String>(&item, ACCESSIBLE, "Name").await.ok()
}

async fn action_names(bus: &Bus, obj: &Obj) -> Vec<String> {
    // Not `GetActions`, which answers all at once: it ends apps on some GTK 3 versions.
    let count: i32 = bus.get(obj, ACTION, "NActions").await.unwrap_or(0);
    join_all((0..count.clamp(0, MAX_ACTIONS)).map(|i| async move {
        bus.call::<_, String>(obj, ACTION, "GetName", &(i,))
            .await
            .unwrap_or_default()
    }))
    .await
}

/// The label beside a control that has no name of its own.
async fn label_of(bus: &Bus, obj: &Obj) -> Option<String> {
    const LABELLED_BY: u32 = 2;
    let relations: Vec<(u32, Vec<(String, OwnedObjectPath)>)> = bus
        .call(obj, ACCESSIBLE, "GetRelationSet", &())
        .await
        .ok()?;
    let label = relations
        .into_iter()
        .find(|(kind, _)| *kind == LABELLED_BY)?
        .1
        .into_iter()
        .next()?;
    bus.get::<String>(&Obj::from(label), ACCESSIBLE, "Name")
        .await
        .ok()
}

async fn children_of(bus: &Bus, obj: &Obj) -> (Vec<Obj>, bool) {
    let count: i32 = bus.get(obj, ACCESSIBLE, "ChildCount").await.unwrap_or(0);
    if count == 0 {
        return (Vec::new(), false);
    }
    if count <= MAX_CHILDREN_AT_ONCE {
        return (bus.children(obj).await.unwrap_or_default(), false);
    }
    let first = i32::try_from(MAX_NODES).unwrap_or(i32::MAX);
    let mut asked = std::pin::pin!(
        stream::iter(0..first)
            .map(|i| async move {
                bus.call::<_, (String, OwnedObjectPath)>(obj, ACCESSIBLE, "GetChildAtIndex", &(i,))
                    .await
            })
            .buffered(AT_ONCE)
    );
    let mut found = Vec::new();
    while let Some(child) = asked.next().await {
        match child.map(Obj::from) {
            Ok(child) if !child.is_null() => found.push(child),
            // The app stopped answering: the rest is not asked for.
            Err(Error::DesktopTimeout) => break,
            _ => {}
        }
    }
    (found, true)
}

/// What a read wants to know about every control, and whose controls they are.
#[derive(Clone, Copy)]
struct Asked {
    /// Positions mean something on this display.
    places: bool,
    /// Values are still fetched: a read stops asking after [`MAX_VALUE_READS`].
    values: bool,
    /// The app is made with Qt.
    qt: bool,
}

/// Whether the app behind a window is made with Qt, which says some things its own way.
async fn is_qt(bus: &Bus, window: &Obj) -> bool {
    let app = Obj::new(window.bus.as_str(), "/org/a11y/atspi/accessible/root");
    bus.get::<String>(&app, APPLICATION, "ToolkitName")
        .await
        .is_ok_and(|toolkit| toolkit == "Qt")
}

/// Reads one control. The first answers decide what may be asked next: a value is asked for
/// only once the control is known not to be a secure field.
async fn look(bus: &Bus, next: &Next, asked: Asked) -> Result<Found, Error> {
    let Asked { places, values, qt } = asked;
    let obj = &next.obj;
    let ((number, name, states, interfaces), attributes) = join(
        join4(
            bus.call::<_, u32>(obj, ACCESSIBLE, "GetRole", &()),
            bus.get::<String>(obj, ACCESSIBLE, "Name"),
            bus.call::<_, Vec<u32>>(obj, ACCESSIBLE, "GetState", &()),
            bus.call::<_, Vec<String>>(obj, ACCESSIBLE, "GetInterfaces", &()),
        ),
        bus.call::<_, HashMap<String, String>>(obj, ACCESSIBLE, "GetAttributes", &()),
    )
    .await;
    let number = number?;
    let mut name = name.unwrap_or_default();
    let states = States::from_words(&states?);
    let interfaces = interfaces.unwrap_or_default();
    let has = |interface: &str| interfaces.iter().any(|i| i == interface);
    let role = role_of(number);
    let password = match &attributes {
        Ok(attributes) => is_password(number, attributes),
        // A field that will not say what it is is taken for a secure one.
        Err(_) => role == Role::Edit,
    };
    let attributes = attributes.unwrap_or_default();

    let writable = states.has(state::EDITABLE) && !states.has(state::READ_ONLY) && !password;
    let editable = writable && has(EDITABLE);
    let numeric = has(VALUE) && !password;
    let ranged = matches!(role, Role::Slider | Role::Spinner | Role::ProgressBar);
    let selects = has(SELECTION);
    let reads_text = has(TEXT)
        && !password
        && (matches!(role, Role::Edit | Role::Document)
            || editable
            || (role == Role::Text && name.is_empty()));
    // Qt names a dropdown after what is chosen in it, and a label beside it says what it is for.
    let named_by_choice = qt && role == Role::ComboBox && !selects;
    let wants_label = (name.is_empty() || named_by_choice)
        && matches!(
            role,
            Role::Edit | Role::ComboBox | Role::Slider | Role::Spinner | Role::CheckBox
        );

    let value = async {
        if password || !values {
            None
        } else if ranged && numeric {
            bus.get::<f64>(obj, VALUE, "CurrentValue")
                .await
                .ok()
                .map(number_text)
        } else if reads_text {
            text_of(bus, obj).await
        } else if role == Role::ComboBox && selects {
            chosen(bus, obj).await
        } else {
            None
        }
    };
    let place = async {
        if places && has(COMPONENT) {
            bus.call::<_, (i32, i32, i32, i32)>(obj, COMPONENT, "GetExtents", &(0u32,))
                .await
                .ok()
                .and_then(on_screen)
        } else {
            None
        }
    };
    let actions = async {
        if has(ACTION) {
            action_names(bus, obj).await
        } else {
            Vec::new()
        }
    };
    let label = async {
        if wants_label {
            label_of(bus, obj).await
        } else {
            None
        }
    };
    let children = async {
        // What is inside a secure field is its content.
        if password {
            (Vec::new(), false)
        } else {
            children_of(bus, obj).await
        }
    };
    let (mut value, bounds, actions, label, (children, more)) =
        join5(value, place, actions, label, children).await;

    if named_by_choice {
        value = Some(std::mem::take(&mut name));
    }
    if name.is_empty() {
        name = label
            .filter(|l| !l.is_empty())
            .or_else(|| attributes.get("placeholder-text").cloned())
            .unwrap_or_default();
    }
    // Only a field is empty; anything else just has no text of its own.
    if role != Role::Edit && value.as_deref() == Some("") {
        value = None;
    }
    // Text that has no name is its own name, as it is for a person.
    if role == Role::Text && name.is_empty() {
        name = value.take().unwrap_or_default();
    }

    let checkable = is_checkable(number, states);
    let radio = matches!(number, role::RADIO_BUTTON | role::RADIO_MENU_ITEM);
    let checked = (checkable && !states.has(state::INDETERMINATE))
        .then(|| states.has(state::CHECKED) || states.has(state::PRESSED));
    let expanded = (states.has(state::EXPANDABLE) || states.has(state::EXPANDED))
        .then(|| states.has(state::EXPANDED));
    let pressable = action_named(&actions, PRESS).is_some();
    let opens = role == Role::ComboBox || expanded.is_some();

    let mut kinds = Vec::new();
    let mut offer = |on: bool, kind: ActionKind| {
        if on {
            kinds.push(kind);
        }
    };
    offer(
        pressable && !checkable && !matches!(role, Role::Edit | Role::ComboBox),
        ActionKind::Invoke,
    );
    offer(
        editable
            || (matches!(role, Role::Slider | Role::Spinner) && numeric)
            || (role == Role::ComboBox && selects),
        ActionKind::SetValue,
    );
    offer(
        checkable && !radio && action_named(&actions, TOGGLE).is_some(),
        ActionKind::Toggle,
    );
    offer(radio && pressable, ActionKind::Select);
    offer(
        opens && action_named(&actions, EXPAND).is_some(),
        ActionKind::ExpandCollapse,
    );
    offer(states.has(state::FOCUSABLE), ActionKind::Focus);

    Ok(Found {
        node: DesktopNode {
            id: None,
            handle: 0,
            automation_id: attributes.get("id").filter(|id| !id.is_empty()).cloned(),
            role,
            name: name.clone(),
            value,
            states: NodeStates {
                enabled: states.has(state::SENSITIVE) || states.has(state::ENABLED),
                focused: states.has(state::FOCUSED),
                selected: states.has(state::SELECTED) || (radio && checked == Some(true)),
                expanded,
                checked,
                password,
                offscreen: !states.has(state::SHOWING),
            },
            bounds,
            actions: kinds,
            children: Vec::new(),
        },
        element: Element {
            obj: obj.clone(),
            role,
            actions,
            expanded,
            bounds,
            multiselect: states.has(state::MULTISELECTABLE),
            editable,
            number: numeric,
            vertical: states.has(state::VERTICAL),
            selects,
            parent: next.parent,
            children: Vec::new(),
            index: next.index,
            name,
        },
        children,
        more,
        selectable: states.has(state::SELECTABLE),
    })
}

/// Adds what only the whole tree tells: who can be chosen or scrolled, and the name of a row
/// that is only known from the text in it.
fn finish(nodes: &mut [DesktopNode], elements: &mut [Element], selectable: &[bool], places: bool) {
    for i in (0..nodes.len()).rev() {
        let role = nodes[i].role;
        if elements[i].name.is_empty()
            && matches!(
                role,
                Role::ListItem
                    | Role::Row
                    | Role::Cell
                    | Role::Button
                    | Role::TabItem
                    | Role::MenuItem
                    | Role::TreeItem
                    | Role::Link
            )
        {
            let mut inside = elements[i].children.clone();
            while let Some(child) = inside.pop() {
                if nodes[child].role == Role::Text && !nodes[child].name.is_empty() {
                    nodes[i].name = nodes[child].name.clone();
                    elements[i].name = nodes[i].name.clone();
                    break;
                }
                inside.extend(elements[child].children.iter().rev());
            }
        }
        let chosen_by_parent = elements[i].parent.is_some_and(|p| elements[p].selects);
        if selectable[i] && chosen_by_parent && !nodes[i].actions.contains(&ActionKind::Select) {
            nodes[i].actions.push(ActionKind::Select);
        }
        let has_bar = elements[i]
            .children
            .iter()
            .any(|c| elements[*c].role == Role::ScrollBar && elements[*c].number);
        // Without a scroll bar of its own the wheel does it, which needs a place on screen.
        let by_wheel = places
            && nodes[i].bounds.is_some()
            && matches!(role, Role::Document | Role::List | Role::Tree | Role::Table);
        if has_bar || by_wheel {
            nodes[i].actions.push(ActionKind::Scroll);
        }
    }
}

/// Reads a window. `places` says whether positions mean anything on this display.
pub(super) async fn read(bus: &Bus, window: &Obj, places: bool) -> Result<Read, Error> {
    let mut nodes: Vec<DesktopNode> = Vec::new();
    let mut elements: Vec<Element> = Vec::new();
    let mut selectable: Vec<bool> = Vec::new();
    let mut truncated = false;
    let mut values = 0;
    let qt = is_qt(bus, window).await;
    let mut level = vec![Next {
        obj: window.clone(),
        parent: None,
        index: 0,
    }];
    // Level by level, as `cap_tree` keeps them: the nearest controls stay when there are too
    // many.
    for depth in 0..MAX_DEPTH {
        if level.is_empty() {
            break;
        }
        let asked = Asked {
            places,
            values: values < MAX_VALUE_READS,
            qt,
        };
        let mut looked = std::pin::pin!(
            stream::iter(level)
                .map(|next| async move { (next.parent, look(bus, &next, asked).await) })
                .buffered(AT_ONCE)
        );
        let mut below = Vec::new();
        while let Some((parent, found)) = looked.next().await {
            let mut found = match found {
                Ok(found) => found,
                // The window itself must answer, and an app that hangs is not asked again: the
                // read ends here, without waiting for the controls not yet heard from. Each
                // would take as long again, and a window has thousands.
                Err(e) if parent.is_none() || matches!(e, Error::DesktopTimeout) => return Err(e),
                // One control that went away while the window was read.
                Err(_) => continue,
            };
            let at = nodes.len();
            values += usize::from(found.node.value.is_some());
            truncated |= found.more;
            found.node.handle = u32::try_from(at).unwrap_or(u32::MAX);
            if let Some(parent) = parent {
                elements[parent].children.push(at);
            }
            for (i, child) in found.children.into_iter().enumerate() {
                below.push(Next {
                    obj: child,
                    parent: Some(at),
                    index: i32::try_from(i).unwrap_or(i32::MAX),
                });
            }
            nodes.push(found.node);
            elements.push(found.element);
            selectable.push(found.selectable);
        }
        let room = if depth + 1 == MAX_DEPTH {
            0
        } else {
            MAX_NODES - nodes.len()
        };
        truncated |= below.len() > room;
        below.truncate(room);
        level = below;
    }
    finish(&mut nodes, &mut elements, &selectable, places);
    Ok(Read {
        root: assemble(nodes, &elements),
        truncated,
        elements,
    })
}

/// Puts the nodes inside each other. Children always come after their parent.
fn assemble(nodes: Vec<DesktopNode>, elements: &[Element]) -> DesktopNode {
    let mut slots: Vec<Option<DesktopNode>> = nodes.into_iter().map(Some).collect();
    for i in (0..slots.len()).rev() {
        let children: Vec<DesktopNode> = elements[i]
            .children
            .iter()
            .filter_map(|c| slots[*c].take())
            .collect();
        if let Some(node) = &mut slots[i] {
            node.children = children;
        }
    }
    let mut root = slots
        .into_iter()
        .next()
        .flatten()
        .unwrap_or_else(|| DesktopNode::new(Role::Window, ""));
    // The top element is the window whatever the app calls it.
    root.role = Role::Window;
    root
}

/// A window as an app describes it.
#[derive(Debug, Clone)]
pub(super) struct Frame {
    pub(super) obj: Obj,
    pub(super) title: String,
    pub(super) active: bool,
    pub(super) showing: bool,
    pub(super) bounds: Option<Rect>,
}

/// The windows of one app: whatever is directly inside it. The role does not tell. GTK calls a
/// window a frame or a dialog, and Qt gives it the role of the widget it is made of, which for
/// a plain one is a filler.
pub(super) async fn frames(bus: &Bus, app: &Obj) -> Result<Vec<Frame>, Error> {
    let children = bus.children(app).await?;
    let found = join_all(children.into_iter().map(|obj| async move {
        let (title, states) = join(
            bus.get::<String>(&obj, ACCESSIBLE, "Name"),
            bus.call::<_, Vec<u32>>(&obj, ACCESSIBLE, "GetState", &()),
        )
        .await;
        let states = States::from_words(&states.ok()?);
        let bounds = bus
            .call::<_, (i32, i32, i32, i32)>(&obj, COMPONENT, "GetExtents", &(0u32,))
            .await
            .ok()
            .and_then(on_screen);
        Some(Frame {
            obj,
            title: title.unwrap_or_default(),
            active: states.has(state::ACTIVE),
            showing: states.has(state::SHOWING),
            bounds,
        })
    }))
    .await;
    Ok(found.into_iter().flatten().collect())
}

/// Which of an app's windows is the one on the display. None when that is not certain: acting
/// on the wrong window is worse than saying little about the right one.
pub(super) fn same_window<'a>(
    frames: &'a [Frame],
    title: &str,
    focused: bool,
    bounds: Rect,
) -> Option<&'a Frame> {
    let named: Vec<&Frame> = frames.iter().filter(|f| f.title == title).collect();
    let pool: Vec<&Frame> = match named.len() {
        1 => return named.first().copied(),
        0 => frames.iter().filter(|f| f.showing).collect(),
        _ => named,
    };
    // A few pixels apart are borders and shadows, not another window.
    const NEAR: u32 = 64;
    let near = |f: &&&Frame| {
        f.bounds.is_some_and(|b| {
            let ((x, y), (bx, by)) = (bounds.center(), b.center());
            x.abs_diff(bx) < NEAR && y.abs_diff(by) < NEAR && b.w.abs_diff(bounds.w) < 2 * NEAR
        })
    };
    let close: Vec<&&Frame> = pool.iter().filter(near).collect();
    match close.as_slice() {
        [one] => Some(**one),
        [] => None,
        several => {
            let mut same = several.iter().filter(|f| f.active == focused);
            let first = same.next()?;
            same.next().is_none().then_some(**first)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_for_controls_inside_text_are_left_out() {
        assert_eq!(readable("City \u{fffc}"), "City");
        assert_eq!(readable("\u{fffc}"), "");
        assert_eq!(readable(" as typed "), " as typed ");
    }

    fn attributes(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn roles_from_numbers() {
        for (number, role) in [
            (23, Role::Window),
            (16, Role::Dialog),
            (43, Role::Button),
            (62, Role::Button),
            (79, Role::Edit),
            (40, Role::Edit),
            (61, Role::Edit),
            (7, Role::CheckBox),
            (44, Role::RadioButton),
            (11, Role::ComboBox),
            (29, Role::Text),
            (32, Role::ListItem),
            (35, Role::MenuItem),
            (37, Role::TabItem),
            (38, Role::Tab),
            (95, Role::Document),
            (88, Role::Link),
            (51, Role::Slider),
            (9_999, Role::Other),
        ] {
            assert_eq!(role_of(number), role, "{number}");
        }
    }

    #[test]
    fn every_way_to_say_password_counts() {
        assert!(is_password(40, &HashMap::new()));
        for pair in [
            ("type", "password"),
            ("text-input-type", "password"),
            ("input-type", "Password"),
            ("xml-roles", "textbox password"),
        ] {
            assert!(is_password(79, &attributes(&[pair])), "{pair:?}");
        }
        assert!(!is_password(
            79,
            &attributes(&[("text-input-type", "email")])
        ));
        assert!(!is_password(79, &HashMap::new()));
    }

    #[test]
    fn states_are_read_from_both_words() {
        let states = States::from_words(&[1 << state::FOCUSED, 1 << (state::CHECKABLE - 32)]);
        assert!(states.has(state::FOCUSED) && states.has(state::CHECKABLE));
        assert!(!states.has(state::CHECKED) && !states.has(state::READ_ONLY));
        assert!(!States::from_words(&[]).has(state::ACTIVE));
    }

    #[test]
    fn the_pressing_action_is_found_among_others() {
        let names = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(action_named(&names(&["click"]), PRESS), Some(0));
        assert_eq!(action_named(&names(&["ShowMenu", "Press"]), PRESS), Some(1));
        // A menu of Qt's menu bar can only be shown.
        assert_eq!(action_named(&names(&["ShowMenu"]), PRESS), Some(0));
        assert_eq!(
            action_named(&names(&["clickAncestor", "showContextMenu"]), PRESS),
            None
        );
        assert_eq!(
            action_named(&names(&["activate", "expand or contract"]), EXPAND),
            Some(1)
        );
    }

    #[test]
    fn numbers_read_like_numbers() {
        assert_eq!(number_text(50.0), "50");
        assert_eq!(number_text(0.1 + 0.2), "0.3");
    }

    #[test]
    fn a_control_that_is_not_drawn_has_no_place() {
        assert_eq!(on_screen((i32::MIN, i32::MIN, 1, 1)), None);
        assert_eq!(on_screen((0, 0, 0, 10)), None);
        assert!(on_screen((-5, 3, 10, 10)).is_some());
    }

    fn frame(title: &str, x: i32, active: bool) -> Frame {
        Frame {
            obj: Obj::new(":1.1", format!("/{title}/{x}/{active}")),
            title: title.to_owned(),
            active,
            showing: true,
            bounds: Some(Rect {
                x,
                y: 0,
                w: 400,
                h: 300,
            }),
        }
    }

    #[test]
    fn a_window_is_matched_only_when_it_is_certain() {
        let at = |x| Rect {
            x,
            y: 0,
            w: 400,
            h: 300,
        };
        let two = [frame("A", 0, true), frame("B", 0, false)];
        assert_eq!(same_window(&two, "B", false, at(900)).unwrap().title, "B");
        // The same title twice: the place decides, then which one is in front.
        let alike = [frame("A", 0, false), frame("A", 500, true)];
        assert_eq!(
            same_window(&alike, "A", false, at(510)).unwrap().obj,
            alike[1].obj
        );
        let stacked = [frame("A", 0, false), frame("A", 0, true)];
        assert_eq!(
            same_window(&stacked, "A", true, at(0)).unwrap().obj,
            stacked[1].obj
        );
        let twins = [frame("A", 0, false), frame("A", 0, false)];
        assert!(same_window(&twins, "A", false, at(0)).is_none());
        // A title that just changed: the place must fit.
        assert!(same_window(&two[..1], "C", true, at(0)).is_some());
        assert!(same_window(&two[..1], "C", true, at(900)).is_none());
    }
}
