//! The short text an agent reads for a window, and what changed since the last read.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::node::{ActionKind, DesktopNode, NodeId, Role, WindowInfo};

/// Longest name shown for a control.
pub const NAME_MAX_CHARS: usize = 80;
/// Longest value shown for a control.
pub const VALUE_MAX_CHARS: usize = 200;
/// A window showing fewer usable controls than this exposes too little; a screenshot helps.
pub const SPARSE_INTERACTIVE: usize = 5;

/// One control as the agent reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The control's id.
    pub id: NodeId,
    /// `d3 button "Wi-Fi" selected`
    pub text: String,
    /// Whether the control can be used, not only read.
    pub interactive: bool,
}

/// One read of a window as text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    /// `window "Settings - Network" (app: SystemSettings) focused`
    pub header: String,
    /// The controls, in the order they appear.
    pub lines: Vec<Line>,
}

impl Snapshot {
    /// The whole text.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = self.header.clone();
        for line in &self.lines {
            out.push('\n');
            out.push_str(&line.text);
        }
        out
    }

    /// How many controls can be used.
    #[must_use]
    pub fn interactive_count(&self) -> usize {
        self.lines.iter().filter(|l| l.interactive).count()
    }
}

/// What changed between two reads of one window.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SnapshotDiff {
    /// The new header, when it changed.
    pub header: Option<String>,
    /// Lines of controls that appeared.
    pub added: Vec<String>,
    /// Controls that went away.
    pub removed: Vec<NodeId>,
    /// Lines of controls that read differently now.
    pub changed: Vec<String>,
}

impl SnapshotDiff {
    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.header.is_none()
            && self.added.is_empty()
            && self.removed.is_empty()
            && self.changed.is_empty()
    }

    /// The header if it changed, then `~ line`, `+ line` and `- d7` lines.
    #[must_use]
    pub fn text(&self) -> String {
        let mut out = String::new();
        let mut push = |line: std::fmt::Arguments<'_>| {
            if !out.is_empty() {
                out.push('\n');
            }
            let _ = out.write_fmt(line);
        };
        if let Some(header) = &self.header {
            push(format_args!("{header}"));
        }
        for line in &self.changed {
            push(format_args!("~ {line}"));
        }
        for line in &self.added {
            push(format_args!("+ {line}"));
        }
        for id in &self.removed {
            push(format_args!("- {id}"));
        }
        out
    }
}

/// The window as text: only what an agent can use or needs to read, one control per line.
/// Nodes need their ids first ([`super::IdBook::assign`]); one without an id is left out.
#[must_use]
pub fn render(window: &WindowInfo, root: &DesktopNode) -> Snapshot {
    let mut header = format!(
        "window {} (app: {})",
        quoted(&window.title, NAME_MAX_CHARS),
        window.app_name
    );
    if window.focused {
        header.push_str(" focused");
    }
    let mut lines = Vec::new();
    for child in &root.children {
        walk(child, root, &mut lines);
    }
    Snapshot { header, lines }
}

fn walk(node: &DesktopNode, parent: &DesktopNode, lines: &mut Vec<Line>) {
    // A hidden subtree is noise, unless the focus is somewhere inside it.
    if node.states.offscreen && !node.states.focused && !has_focus(node) {
        return;
    }
    if node.role == Role::ScrollBar {
        return;
    }
    if keeps(node, parent)
        && let Some(id) = node.id
    {
        lines.push(Line {
            id,
            text: line(id, node),
            interactive: !node.actions.is_empty(),
        });
    }
    for child in &node.children {
        walk(child, node, lines);
    }
}

fn has_focus(node: &DesktopNode) -> bool {
    node.find(&|n| n.states.focused).is_some()
}

fn keeps(node: &DesktopNode, parent: &DesktopNode) -> bool {
    if node.states.focused {
        return true;
    }
    let named = !node.name.trim().is_empty();
    match node.role {
        // Layout boxes say nothing without a name; their children are shown in their place.
        Role::Pane | Role::Group | Role::Image => named,
        // The label inside a button repeats the button.
        Role::Text => named && node.name != parent.name,
        _ => {
            named
                || node.actions.iter().any(|a| *a != ActionKind::Focus)
                || node.value.as_deref().is_some_and(|v| !v.is_empty())
        }
    }
}

fn line(id: NodeId, node: &DesktopNode) -> String {
    let mut out = format!(
        "{id} {} {}",
        node.role.as_str(),
        quoted(&node.name, NAME_MAX_CHARS)
    );
    let states = &node.states;
    if states.password {
        out.push_str(" value=[hidden]");
    } else if let Some(value) = &node.value {
        out.push_str(" value=");
        out.push_str(&quoted(value, VALUE_MAX_CHARS));
    }
    let words = [
        (states.checked == Some(true), " on"),
        (states.checked == Some(false), " off"),
        (states.selected, " selected"),
        (states.expanded == Some(true), " expanded"),
        (states.expanded == Some(false), " collapsed"),
        (states.focused, " focused"),
        (!states.enabled, " disabled"),
    ];
    for (_, word) in words.iter().filter(|(on, _)| *on) {
        out.push_str(word);
    }
    out
}

/// In quotes, on one line, cut to `max` characters.
fn quoted(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max) + 2);
    out.push('"');
    for c in text.trim().chars().take(max) {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// What changed from `before` to `after`.
#[must_use]
pub fn diff(before: &Snapshot, after: &Snapshot) -> SnapshotDiff {
    let old: HashMap<NodeId, &str> = before
        .lines
        .iter()
        .map(|l| (l.id, l.text.as_str()))
        .collect();
    let mut out = SnapshotDiff {
        header: (before.header != after.header).then(|| after.header.clone()),
        ..SnapshotDiff::default()
    };
    let mut still = std::collections::HashSet::new();
    for line in &after.lines {
        still.insert(line.id);
        match old.get(&line.id) {
            None => out.added.push(line.text.clone()),
            Some(text) if *text != line.text => out.changed.push(line.text.clone()),
            Some(_) => {}
        }
    }
    out.removed = before
        .lines
        .iter()
        .map(|l| l.id)
        .filter(|id| !still.contains(id))
        .collect();
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::desktop::{AppId, IdBook, NodeStates, Rect, WindowRef};

    pub(crate) fn window_info(title: &str, app: &str) -> WindowInfo {
        WindowInfo {
            window: WindowRef(1),
            app: AppId(format!("{}.exe", app.to_lowercase())),
            app_name: app.to_string(),
            title: title.to_string(),
            pid: 1,
            process_started: 1,
            focused: true,
            elevated: false,
            bounds: Rect {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
        }
    }

    pub(crate) fn node(role: Role, name: &str, actions: &[ActionKind]) -> DesktopNode {
        let mut n = DesktopNode::new(role, name);
        n.actions = actions.to_vec();
        n
    }

    /// The window of the design's example.
    pub(crate) fn settings() -> DesktopNode {
        let mut root = DesktopNode::new(Role::Window, "Settings - Network");
        let mut wifi = node(Role::Button, "Wi-Fi", &[ActionKind::Invoke]);
        wifi.states.selected = true;
        wifi.children.push(DesktopNode::new(Role::Text, "Wi-Fi"));
        let mut proxy = node(Role::Edit, "Proxy address", &[ActionKind::SetValue]);
        proxy.value = Some(String::new());
        let mut check = node(Role::CheckBox, "Use a proxy server", &[ActionKind::Toggle]);
        check.states.checked = Some(false);
        let mut save = node(Role::Button, "Save", &[ActionKind::Invoke]);
        save.states.enabled = false;
        // Ids d1 and d2 go to the window and the unnamed pane, as in the example.
        let mut pane = DesktopNode::new(Role::Pane, "");
        pane.children = vec![wifi];
        root.children = vec![
            pane,
            DesktopNode::new(Role::Image, ""),
            DesktopNode::new(Role::Pane, ""),
            DesktopNode::new(Role::ScrollBar, "Vertical"),
            proxy,
            check,
            save,
        ];
        root
    }

    fn read(root: &mut DesktopNode, book: &mut IdBook) -> Snapshot {
        book.assign(root);
        render(&window_info("Settings - Network", "SystemSettings"), root)
    }

    #[test]
    fn render_matches_spec_example() {
        let mut root = settings();
        // The example's ids: give the scroll bar and boxes theirs first.
        let snap = read(&mut root, &mut IdBook::new());
        let texts: Vec<_> = snap.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(
            snap.header,
            "window \"Settings - Network\" (app: SystemSettings) focused"
        );
        assert_eq!(
            texts,
            [
                "d3 button \"Wi-Fi\" selected",
                "d8 edit \"Proxy address\" value=\"\"",
                "d9 checkbox \"Use a proxy server\" off",
                "d10 button \"Save\" disabled",
            ]
        );
        assert_eq!(snap.interactive_count(), 4);
        assert!(snap.text().starts_with("window \"Settings"));
        assert_eq!(snap.text().lines().count(), 5);
    }

    #[test]
    fn password_value_never_rendered() {
        let mut root = DesktopNode::new(Role::Window, "Sign in");
        let mut pass = node(Role::Edit, "Password", &[ActionKind::SetValue]);
        pass.value = Some("hunter2".into());
        pass.states.password = true;
        root.children.push(pass);
        let text = read(&mut root, &mut IdBook::new()).text();
        assert!(text.contains("value=[hidden]"), "{text}");
        assert!(!text.contains("hunter2"));
    }

    #[test]
    fn prune_hoists_unnamed_groups_and_drops_offscreen() {
        let mut root = DesktopNode::new(Role::Window, "w");
        let mut group = DesktopNode::new(Role::Group, "");
        group
            .children
            .push(node(Role::Button, "Inside", &[ActionKind::Invoke]));
        let mut hidden = DesktopNode::new(Role::List, "Hidden");
        hidden.states.offscreen = true;
        hidden
            .children
            .push(node(Role::ListItem, "Row", &[ActionKind::Select]));
        let mut scrolled = DesktopNode::new(Role::List, "Scrolled");
        scrolled.states.offscreen = true;
        let mut focused = node(Role::ListItem, "Current", &[ActionKind::Select]);
        focused.states = NodeStates {
            enabled: true,
            focused: true,
            offscreen: true,
            ..NodeStates::default()
        };
        scrolled.children.push(focused);
        root.children = vec![
            group,
            hidden,
            scrolled,
            DesktopNode::new(Role::Group, "Named"),
            DesktopNode::new(Role::Text, "Hello"),
            DesktopNode::new(Role::Text, " "),
        ];
        let text = read(&mut root, &mut IdBook::new()).text();
        assert!(text.contains("button \"Inside\""), "{text}");
        assert!(
            !text.contains("Hidden") && !text.contains("\"Row\""),
            "{text}"
        );
        assert!(text.contains("listitem \"Current\" focused"), "{text}");
        assert!(text.contains("group \"Named\""), "{text}");
        assert!(text.contains("text \"Hello\""), "{text}");
        assert!(
            !text.contains("group \"\"") && !text.contains("text \"\""),
            "{text}"
        );
    }

    #[test]
    fn long_names_cut_on_char_boundary() {
        let mut root = DesktopNode::new(Role::Window, "w");
        root.children.push(node(
            Role::Button,
            &"ü\"\n".repeat(40),
            &[ActionKind::Invoke],
        ));
        let snap = read(&mut root, &mut IdBook::new());
        let text = &snap.lines[0].text;
        assert_eq!(text.matches('ü').count(), 27);
        assert!(text.contains("\\\"") && !text.contains('\n'), "{text}");
    }

    #[test]
    fn diff_reports_added_removed_changed() {
        let mut book = IdBook::new();
        let mut first = settings();
        let before = read(&mut first, &mut book);
        assert!(diff(&before, &before).is_empty());

        let mut second = settings();
        second.children[5].states.checked = Some(true);
        second.children.remove(4);
        second
            .children
            .push(node(Role::Button, "Apply", &[ActionKind::Invoke]));
        book.assign(&mut second);
        let mut info = window_info("Settings - Proxy", "SystemSettings");
        info.focused = false;
        let after = render(&info, &second);
        let d = diff(&before, &after);
        assert_eq!(d.changed, ["d9 checkbox \"Use a proxy server\" on"]);
        assert_eq!(d.added, ["d11 button \"Apply\""]);
        assert_eq!(d.removed, [NodeId(8)]);
        assert_eq!(
            d.text(),
            "window \"Settings - Proxy\" (app: SystemSettings)\n\
             ~ d9 checkbox \"Use a proxy server\" on\n\
             + d11 button \"Apply\"\n\
             - d8"
        );
    }

    #[test]
    fn typical_window_stays_under_twelve_tokens_a_line() {
        let mut root = DesktopNode::new(Role::Window, "Document - Editor");
        for i in 0..20 {
            root.children.push(node(
                Role::Button,
                ["Bold", "Italic", "Underline", "Align left", "Insert table"][i % 5],
                &[ActionKind::Invoke],
            ));
            let mut item = node(
                Role::MenuItem,
                ["File", "Edit", "View"][i % 3],
                &[ActionKind::ExpandCollapse],
            );
            item.states.expanded = Some(false);
            root.children.push(item);
            let mut check = node(Role::CheckBox, "Show ruler", &[ActionKind::Toggle]);
            check.states.checked = Some(i % 2 == 0);
            root.children.push(check);
        }
        let snap = read(&mut root, &mut IdBook::new());
        assert_eq!(snap.lines.len(), 60);
        let chars: usize = snap.lines.iter().map(|l| l.text.len()).sum();
        // About four characters a token.
        assert!(chars / 4 / snap.lines.len() < 12, "{chars}");
    }
}
