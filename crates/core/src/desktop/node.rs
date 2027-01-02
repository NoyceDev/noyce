//! What Noyce knows about a desktop window: its controls as a capped tree.

use std::collections::VecDeque;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Most controls kept per window.
pub const MAX_NODES: usize = 2_000;
/// Deepest level kept per window; the window itself is level 1.
pub const MAX_DEPTH: usize = 40;

/// A text that is not a desktop id (`d12`) or window reference (`w1a2b`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a desktop id")]
pub struct BadId;

/// What kind of control a node is, the same on every operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Role {
    Window,
    Dialog,
    Button,
    Edit,
    Text,
    CheckBox,
    RadioButton,
    ComboBox,
    List,
    ListItem,
    Menu,
    MenuBar,
    MenuItem,
    Tab,
    TabItem,
    Tree,
    TreeItem,
    Table,
    Row,
    Cell,
    Link,
    Image,
    Group,
    Pane,
    ToolBar,
    ScrollBar,
    Slider,
    Spinner,
    ProgressBar,
    Document,
    StatusBar,
    Header,
    Other,
}

impl Role {
    /// The lowercase word an agent reads (`checkbox`, `listitem`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Dialog => "dialog",
            Self::Button => "button",
            Self::Edit => "edit",
            Self::Text => "text",
            Self::CheckBox => "checkbox",
            Self::RadioButton => "radiobutton",
            Self::ComboBox => "combobox",
            Self::List => "list",
            Self::ListItem => "listitem",
            Self::Menu => "menu",
            Self::MenuBar => "menubar",
            Self::MenuItem => "menuitem",
            Self::Tab => "tab",
            Self::TabItem => "tabitem",
            Self::Tree => "tree",
            Self::TreeItem => "treeitem",
            Self::Table => "table",
            Self::Row => "row",
            Self::Cell => "cell",
            Self::Link => "link",
            Self::Image => "image",
            Self::Group => "group",
            Self::Pane => "pane",
            Self::ToolBar => "toolbar",
            Self::ScrollBar => "scrollbar",
            Self::Slider => "slider",
            Self::Spinner => "spinner",
            Self::ProgressBar => "progressbar",
            Self::Document => "document",
            Self::StatusBar => "statusbar",
            Self::Header => "header",
            Self::Other => "other",
        }
    }
}

/// A rectangle in physical screen pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[allow(missing_docs)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    /// The middle point.
    #[must_use]
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    /// Whether the point is inside.
    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// The state of a control when it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[allow(missing_docs)]
pub struct NodeStates {
    pub enabled: bool,
    pub focused: bool,
    pub selected: bool,
    pub expanded: Option<bool>,
    pub checked: Option<bool>,
    /// A secure field: its value is never read and it is never typed into.
    pub password: bool,
    pub offscreen: bool,
}

/// A way a control can be used without the mouse or keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ActionKind {
    Invoke,
    SetValue,
    Toggle,
    Select,
    ExpandCollapse,
    Scroll,
    Focus,
}

/// The short id an agent uses for a control: `d12`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "d{}", self.0)
    }
}

impl FromStr for NodeId {
    type Err = BadId;
    fn from_str(s: &str) -> Result<Self, BadId> {
        let digits = s.strip_prefix('d').ok_or(BadId)?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BadId);
        }
        digits.parse().map(Self).map_err(|_| BadId)
    }
}

impl Serialize for NodeId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for NodeId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// One control in a window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopNode {
    /// Set by [`crate::desktop::IdBook::assign`].
    pub id: Option<NodeId>,
    /// The backend's own index for this element; 0 is the window itself.
    #[serde(skip)]
    pub handle: u32,
    /// The app's own name for the control, when it gives one.
    pub automation_id: Option<String>,
    /// The kind of control.
    pub role: Role,
    /// The label a person sees or hears.
    pub name: String,
    /// The text or value it holds; never set for a secure field.
    pub value: Option<String>,
    /// Its state.
    pub states: NodeStates,
    /// Where it is on screen, when the system says.
    pub bounds: Option<Rect>,
    /// What can be done with it without the mouse or keyboard.
    pub actions: Vec<ActionKind>,
    /// The controls inside it.
    pub children: Vec<DesktopNode>,
}

impl DesktopNode {
    /// A node with a role and a name and nothing else, enabled.
    #[must_use]
    pub fn new(role: Role, name: &str) -> Self {
        Self {
            id: None,
            handle: 0,
            automation_id: None,
            role,
            name: name.to_string(),
            value: None,
            states: NodeStates {
                enabled: true,
                ..NodeStates::default()
            },
            bounds: None,
            actions: Vec::new(),
            children: Vec::new(),
        }
    }

    /// How many nodes this subtree holds, itself included.
    #[must_use]
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Self::count).sum::<usize>()
    }

    /// The control that has the keyboard: the deepest one marked focused. A window that has the
    /// focus is marked too, and so is what holds the control; neither is what a key goes to.
    #[must_use]
    pub fn focused(&self) -> Option<&DesktopNode> {
        self.children
            .iter()
            .find_map(Self::focused)
            .or_else(|| self.states.focused.then_some(self))
    }

    /// The first node in the subtree, itself included, that `pred` accepts.
    pub fn find(&self, pred: &impl Fn(&DesktopNode) -> bool) -> Option<&DesktopNode> {
        if pred(self) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(pred))
    }
}

/// A window, as the backend names it: `w1a2b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowRef(pub u64);

impl fmt::Display for WindowRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "w{:x}", self.0)
    }
}

impl FromStr for WindowRef {
    type Err = BadId;
    fn from_str(s: &str) -> Result<Self, BadId> {
        let hex = s.strip_prefix('w').ok_or(BadId)?;
        u64::from_str_radix(hex, 16).map(Self).map_err(|_| BadId)
    }
}

impl Serialize for WindowRef {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for WindowRef {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Which app a window belongs to: the lowercase program file name on Windows (`notepad.exe`),
/// the bundle id on macOS, the application name on Linux.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AppId(pub String);

impl fmt::Display for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A top-level window a person can see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    /// The backend's reference.
    pub window: WindowRef,
    /// Which app it belongs to.
    pub app: AppId,
    /// The app's name as a person knows it.
    pub app_name: String,
    /// The window title.
    pub title: String,
    /// The process that owns it.
    pub pid: u32,
    /// When that process started, so a reused window reference is noticed.
    pub process_started: u64,
    /// Whether it is the window in front.
    pub focused: bool,
    /// Whether it runs with more rights than Noyce, so Noyce cannot use it.
    pub elevated: bool,
    /// Where it is on screen.
    pub bounds: Rect,
}

/// One read of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopTree {
    /// The window that was read.
    pub window: WindowInfo,
    /// Its controls.
    pub root: DesktopNode,
    /// Whether [`cap_tree`] dropped anything.
    pub truncated: bool,
    /// Goes up each time the backend saw the window change.
    pub seq: u64,
}

/// Keeps the first [`MAX_NODES`] nodes level by level and nothing below [`MAX_DEPTH`].
/// The flag says whether anything was dropped.
#[must_use]
pub fn cap_tree(mut root: DesktopNode) -> (DesktopNode, bool) {
    // How many nodes stay on each level: nearer levels first, left to right.
    let mut keep = vec![0usize; MAX_DEPTH];
    let mut kept = 0usize;
    let mut queue = VecDeque::from([(&root, 0usize)]);
    while let Some((node, depth)) = queue.pop_front() {
        if kept == MAX_NODES {
            break;
        }
        kept += 1;
        keep[depth] += 1;
        if depth + 1 < MAX_DEPTH {
            queue.extend(node.children.iter().map(|c| (c, depth + 1)));
        }
    }
    let total = root.count();
    let mut seen = vec![0usize; MAX_DEPTH + 1];
    trim(&mut root, 0, &keep, &mut seen);
    (root, kept < total)
}

fn trim(node: &mut DesktopNode, depth: usize, keep: &[usize], seen: &mut [usize]) {
    let below = depth + 1;
    let room = keep.get(below).copied().unwrap_or(0);
    node.children.retain(|_| {
        seen[below] += 1;
        seen[below] <= room
    });
    for child in &mut node.children {
        trim(child, below, keep, seen);
    }
}

/// Clears the value of every secure field. Backends never read one; this is the second guard.
pub fn hide_secure_values(root: &mut DesktopNode) {
    if root.states.password {
        root.value = None;
    }
    root.children.iter_mut().for_each(hide_secure_values);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn depth_of(node: &DesktopNode) -> usize {
        1 + node.children.iter().map(depth_of).max().unwrap_or(0)
    }

    #[test]
    fn cap_tree_limits_nodes_and_depth() {
        let mut root = DesktopNode::new(Role::Window, "big");
        for i in 0..50 {
            let mut list = DesktopNode::new(Role::List, &format!("list {i}"));
            list.children = (0..99)
                .map(|_| DesktopNode::new(Role::ListItem, "row"))
                .collect();
            root.children.push(list);
        }
        assert_eq!(root.count(), 5_001);
        let (capped, truncated) = cap_tree(root);
        assert_eq!(capped.count(), MAX_NODES);
        assert!(truncated);
        // Level by level: every list stays, the rows of the later lists go.
        assert_eq!(capped.children.len(), 50);
        assert!(capped.children[49].children.is_empty());

        let mut chain = DesktopNode::new(Role::Pane, "60");
        for i in (0..59).rev() {
            let mut parent = DesktopNode::new(Role::Pane, &i.to_string());
            parent.children.push(chain);
            chain = parent;
        }
        assert_eq!(depth_of(&chain), 60);
        let (capped, truncated) = cap_tree(chain);
        assert_eq!(depth_of(&capped), MAX_DEPTH);
        assert!(truncated);

        let (small, truncated) = cap_tree(DesktopNode::new(Role::Window, "small"));
        assert_eq!(small.count(), 1);
        assert!(!truncated);
    }

    #[test]
    fn node_id_round_trip() {
        assert_eq!("d12".parse::<NodeId>(), Ok(NodeId(12)));
        assert_eq!(NodeId(12).to_string(), "d12");
        for bad in ["x1", "d", "d-1", "d+1", "12", "d1x"] {
            assert_eq!(bad.parse::<NodeId>(), Err(BadId), "{bad}");
        }
        assert_eq!(serde_json::to_string(&NodeId(7)).unwrap(), "\"d7\"");
        assert_eq!(serde_json::from_str::<NodeId>("\"d7\"").unwrap(), NodeId(7));
    }

    #[test]
    fn window_ref_round_trip() {
        let w = WindowRef(0x1a2b);
        assert_eq!(w.to_string(), "w1a2b");
        assert_eq!("w1a2b".parse::<WindowRef>(), Ok(w));
        assert_eq!("1a2b".parse::<WindowRef>(), Err(BadId));
        assert_eq!("wzz".parse::<WindowRef>(), Err(BadId));
    }

    #[test]
    fn hide_secure_values_clears_password_value() {
        let mut root = DesktopNode::new(Role::Window, "login");
        let mut user = DesktopNode::new(Role::Edit, "User");
        user.value = Some("wahaj".into());
        let mut pass = DesktopNode::new(Role::Edit, "Password");
        pass.value = Some("hunter2".into());
        pass.states.password = true;
        root.children = vec![user, pass];
        hide_secure_values(&mut root);
        assert_eq!(root.children[0].value.as_deref(), Some("wahaj"));
        assert_eq!(root.children[1].value, None);
    }

    #[test]
    fn rect_center_and_contains() {
        let r = Rect {
            x: 10,
            y: 20,
            w: 100,
            h: 40,
        };
        assert_eq!(r.center(), (60, 40));
        assert!(r.contains(10, 20));
        assert!(!r.contains(110, 20));
    }

    #[test]
    fn role_words() {
        assert_eq!(Role::CheckBox.as_str(), "checkbox");
        assert_eq!(Role::ListItem.as_str(), "listitem");
        assert_eq!(
            serde_json::to_string(&Role::ComboBox).unwrap(),
            "\"combobox\""
        );
    }
}
