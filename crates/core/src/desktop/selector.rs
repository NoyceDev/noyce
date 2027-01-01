//! Finding the same control again later, in another run of the app, without its short id.

use serde::{Deserialize, Serialize};

use super::node::{DesktopNode, NodeId, Role};

/// What a saved step remembers about its control. Tried in order: the app's own id, then role
/// with name and the roles above, then the visible text, then the position among its siblings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selector {
    /// The app's own id for the control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<String>,
    /// Its role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// Its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The roles above it, from the window down.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<Role>,
    /// Text shown inside it, for a control with no name of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Which one it is among siblings of the same role, from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
}

struct Found<'a> {
    node: &'a DesktopNode,
    path: Vec<Role>,
    index: u32,
}

fn each<'a>(root: &'a DesktopNode, mut visit: impl FnMut(Found<'a>) -> bool) {
    fn go<'a>(
        node: &'a DesktopNode,
        index: u32,
        path: &mut Vec<Role>,
        visit: &mut impl FnMut(Found<'a>) -> bool,
    ) -> bool {
        if visit(Found {
            node,
            path: path.clone(),
            index,
        }) {
            return true;
        }
        path.push(node.role);
        let mut stop = false;
        for (i, child) in node.children.iter().enumerate() {
            let same_role = node.children[..i]
                .iter()
                .filter(|c| c.role == child.role)
                .count();
            if go(
                child,
                u32::try_from(same_role).unwrap_or(u32::MAX),
                path,
                visit,
            ) {
                stop = true;
                break;
            }
        }
        path.pop();
        stop
    }
    go(root, 0, &mut Vec::new(), &mut visit);
}

fn inner_text(node: &DesktopNode) -> Option<String> {
    node.find(&|n| n.role == Role::Text && !n.name.trim().is_empty())
        .map(|n| n.name.clone())
}

/// The selector for the control that has `id` now.
#[must_use]
pub fn selector_for(root: &DesktopNode, id: NodeId) -> Option<Selector> {
    let mut out = None;
    each(root, |found| {
        if found.node.id != Some(id) {
            return false;
        }
        let node = found.node;
        out = Some(Selector {
            automation_id: node.automation_id.clone().filter(|a| !a.is_empty()),
            role: Some(node.role),
            name: (!node.name.is_empty()).then(|| node.name.clone()),
            text: node.name.is_empty().then(|| inner_text(node)).flatten(),
            path: found.path,
            index: Some(found.index),
        });
        true
    });
    out
}

/// The control a selector means in this read of the window, or none. It never returns a
/// control that merely sits nearby: each rule needs the role to match.
#[must_use]
pub fn find<'a>(root: &'a DesktopNode, sel: &Selector) -> Option<&'a DesktopNode> {
    let role_ok = |node: &DesktopNode| sel.role.is_none_or(|r| r == node.role);
    let mut all = Vec::new();
    each(root, |found| {
        if role_ok(found.node) {
            all.push(found);
        }
        false
    });
    // Among several matches, the one at the remembered position; else the first.
    let pick = |matches: Vec<&Found<'a>>| -> Option<&'a DesktopNode> {
        matches
            .iter()
            .find(|f| Some(f.index) == sel.index)
            .or(matches.first())
            .map(|f| f.node)
    };
    if let Some(id) = &sel.automation_id {
        let hit = pick(
            all.iter()
                .filter(|f| f.node.automation_id.as_ref() == Some(id))
                .collect(),
        );
        if hit.is_some() {
            return hit;
        }
    }
    if let Some(name) = &sel.name {
        let hit = pick(
            all.iter()
                .filter(|f| &f.node.name == name && f.path == sel.path)
                .collect(),
        );
        if hit.is_some() {
            return hit;
        }
    }
    if let Some(text) = sel.text.as_ref().or(sel.name.as_ref()) {
        let hit = pick(
            all.iter()
                .filter(|f| &f.node.name == text || inner_text(f.node).as_ref() == Some(text))
                .collect(),
        );
        if hit.is_some() {
            return hit;
        }
    }
    // Position only means something with a role and under the same kind of parents.
    let index = sel.index?;
    sel.role?;
    all.iter()
        .find(|f| f.index == index && f.path == sel.path && !sel.path.is_empty())
        .map(|f| f.node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::IdBook;
    use crate::desktop::render::tests::settings;

    fn fixture() -> DesktopNode {
        let mut root = settings();
        let mut list = DesktopNode::new(Role::List, "Networks");
        for i in 0..11 {
            list.children
                .push(DesktopNode::new(Role::ListItem, &format!("Network {i}")));
        }
        for _ in 0..3 {
            list.children
                .push(DesktopNode::new(Role::ListItem, "Hidden network"));
        }
        let mut dialog = DesktopNode::new(Role::Dialog, "Confirm");
        for name in ["OK", "Cancel", "Save"] {
            dialog.children.push(DesktopNode::new(Role::Button, name));
        }
        let mut unnamed = DesktopNode::new(Role::Button, "");
        unnamed.children.push(DesktopNode::new(Role::Text, "More"));
        dialog.children.push(unnamed);
        let mut bar = DesktopNode::new(Role::ToolBar, "Main");
        for i in 0..8 {
            let mut b = DesktopNode::new(Role::Button, &format!("Tool {i}"));
            b.automation_id = Some(format!("tool{i}"));
            bar.children.push(b);
        }
        root.children.extend([list, dialog, bar]);
        IdBook::new().assign(&mut root);
        root
    }

    #[test]
    fn selector_round_trip() {
        let root = fixture();
        let count = root.count();
        assert!(count >= 40, "{count}");
        for n in 1..=u32::try_from(count).unwrap() {
            let sel = selector_for(&root, NodeId(n)).unwrap();
            let found = find(&root, &sel).unwrap();
            assert_eq!(found.id, Some(NodeId(n)), "{sel:?}");
        }
        assert_eq!(selector_for(&root, NodeId(9_999)), None);
    }

    #[test]
    fn selector_falls_back_in_order() {
        let root = fixture();
        let tool = root.find(&|n| n.name == "Tool 3").unwrap();
        let sel = selector_for(&root, tool.id.unwrap()).unwrap();
        assert_eq!(sel.automation_id.as_deref(), Some("tool3"));

        // Renamed, same id of its own: still found.
        let mut renamed = root.clone();
        rename(&mut renamed, "Tool 3", "Tool three");
        assert_eq!(find(&renamed, &sel).unwrap().name, "Tool three");

        // No id of its own: role, name and the roles above find it.
        let mut no_id = root.clone();
        strip_ids(&mut no_id);
        assert_eq!(find(&no_id, &sel).unwrap().name, "Tool 3");

        // Name changed too: its place among the buttons of the toolbar finds it.
        rename(&mut no_id, "Tool 3", "Tool three");
        assert_eq!(find(&no_id, &sel).unwrap().name, "Tool three");

        // Moved under other parents as well: nothing is guessed.
        let mut moved = DesktopNode::new(Role::Window, "w");
        let mut group = DesktopNode::new(Role::Group, "g");
        group.children = no_id.children.pop().unwrap().children;
        moved.children.push(group);
        assert_eq!(find(&moved, &sel), None);
    }

    #[test]
    fn text_finds_a_control_without_a_name() {
        let root = fixture();
        let more = root
            .find(&|n| n.role == Role::Button && n.name.is_empty())
            .unwrap();
        let mut sel = selector_for(&root, more.id.unwrap()).unwrap();
        assert_eq!(sel.text.as_deref(), Some("More"));
        sel.path.clear();
        sel.index = None;
        assert_eq!(find(&root, &sel).unwrap().id, more.id);
    }

    #[test]
    fn selector_json_is_small() {
        let sel = Selector {
            role: Some(Role::Button),
            name: Some("Save".into()),
            ..Selector::default()
        };
        assert_eq!(
            serde_json::to_string(&sel).unwrap(),
            r#"{"role":"button","name":"Save"}"#
        );
        assert!(serde_json::from_str::<Selector>(r#"{"x":1,"y":2}"#).is_err());
    }

    fn rename(node: &mut DesktopNode, from: &str, to: &str) {
        if node.name == from {
            node.name = to.to_string();
        }
        node.children.iter_mut().for_each(|c| rename(c, from, to));
    }

    fn strip_ids(node: &mut DesktopNode) {
        node.automation_id = None;
        node.children.iter_mut().for_each(strip_ids);
    }
}
