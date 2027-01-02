//! Short ids (`d1`, `d2`...) that stay with the same control from one read to the next.

use std::collections::HashMap;

use super::node::{DesktopNode, NodeId, Role};

/// Most controls one chat remembers ids for. Past it the book starts again.
pub const ID_BOOK_MAX: usize = 20_000;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

/// What makes a control the same control in the next read: the app's own id for it when there
/// is one (so a renamed button keeps its id), else its role and name; plus the roles above it,
/// and which one it is among controls that are otherwise alike.
#[must_use]
pub fn fingerprint(
    automation_id: Option<&str>,
    role: Role,
    name: &str,
    ancestors: &[Role],
    occurrence: u32,
) -> u64 {
    let mut hash = FNV_OFFSET;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(FNV_PRIME);
    };
    match automation_id.filter(|id| !id.is_empty()) {
        Some(id) => {
            mix(b"a");
            mix(id.as_bytes());
        }
        None => {
            mix(b"n");
            mix(name.as_bytes());
        }
    }
    mix(role.as_str().as_bytes());
    for ancestor in ancestors {
        mix(ancestor.as_str().as_bytes());
    }
    mix(&occurrence.to_le_bytes());
    hash
}

/// The ids one chat has given out.
#[derive(Debug, Default)]
pub struct IdBook {
    ids: HashMap<u64, NodeId>,
    next: u32,
}

impl IdBook {
    /// An empty book.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many controls have an id.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Whether no control has an id yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Starts again from `d1`. The next snapshot must be a full one, not a diff.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.next = 0;
    }

    /// Gives every node its id: the one it had before, or a new one. `true` when the book was
    /// full and started again, so ids from earlier reads no longer hold.
    pub fn assign(&mut self, root: &mut DesktopNode) -> bool {
        let reset = self.ids.len() + root.count() > ID_BOOK_MAX;
        if reset {
            self.clear();
        }
        let mut seen = HashMap::new();
        self.walk(root, &mut Vec::new(), &mut seen);
        reset
    }

    fn walk(&mut self, node: &mut DesktopNode, path: &mut Vec<Role>, seen: &mut HashMap<u64, u32>) {
        let id = node.automation_id.as_deref();
        let base = fingerprint(id, node.role, &node.name, path, 0);
        let occurrence = seen.entry(base).or_insert(0);
        let print = fingerprint(id, node.role, &node.name, path, *occurrence);
        *occurrence += 1;
        let next = &mut self.next;
        node.id = Some(*self.ids.entry(print).or_insert_with(|| {
            *next += 1;
            NodeId(*next)
        }));
        path.push(node.role);
        for child in &mut node.children {
            self.walk(child, path, seen);
        }
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(name: &str) -> DesktopNode {
        DesktopNode::new(Role::Button, name)
    }

    fn window(children: Vec<DesktopNode>) -> DesktopNode {
        let mut root = DesktopNode::new(Role::Window, "Settings");
        root.children = children;
        root
    }

    fn id_of(root: &DesktopNode, name: &str) -> NodeId {
        root.find(&|n| n.name == name).and_then(|n| n.id).unwrap()
    }

    #[test]
    fn same_control_keeps_id_across_snapshots() {
        let mut book = IdBook::new();
        let mut first = window(vec![button("Save"), button("Cancel")]);
        book.assign(&mut first);
        let mut second = window(vec![button("Help"), button("Cancel"), button("Save")]);
        book.assign(&mut second);
        assert_eq!(id_of(&first, "Save"), id_of(&second, "Save"));
        assert_eq!(id_of(&first, "Cancel"), id_of(&second, "Cancel"));
        assert_ne!(id_of(&second, "Help"), id_of(&second, "Save"));
        assert_eq!(first.id, Some(NodeId(1)));
    }

    #[test]
    fn duplicate_names_get_distinct_ids() {
        let rows = || {
            window(
                (0..3)
                    .map(|_| DesktopNode::new(Role::ListItem, "Row"))
                    .collect(),
            )
        };
        let mut book = IdBook::new();
        let mut first = rows();
        book.assign(&mut first);
        let ids: Vec<_> = first.children.iter().map(|c| c.id).collect();
        assert_ne!(ids[0], ids[1]);
        assert_ne!(ids[1], ids[2]);
        let mut again = rows();
        book.assign(&mut again);
        assert_eq!(ids, again.children.iter().map(|c| c.id).collect::<Vec<_>>());
        assert_eq!(book.len(), 4);
    }

    #[test]
    fn automation_id_wins_over_name_change() {
        let named = |name: &str| {
            let mut b = button(name);
            b.automation_id = Some("save".into());
            window(vec![b])
        };
        let mut book = IdBook::new();
        let mut first = named("Save");
        book.assign(&mut first);
        let mut second = named("Save changes");
        book.assign(&mut second);
        assert_eq!(first.children[0].id, second.children[0].id);
    }

    #[test]
    fn same_name_under_different_parents_differs() {
        let mut dialog = DesktopNode::new(Role::Dialog, "Confirm");
        dialog.children.push(button("OK"));
        let mut root = window(vec![button("OK"), dialog]);
        IdBook::new().assign(&mut root);
        assert_ne!(root.children[0].id, root.children[1].children[0].id);
    }

    #[test]
    fn full_book_starts_again() {
        let mut book = IdBook::new();
        let many = |tag: &str| window((0..1_999).map(|i| button(&format!("{tag}{i}"))).collect());
        for round in 0..10 {
            assert!(!book.assign(&mut many(&format!("r{round}-"))), "{round}");
        }
        assert!(book.assign(&mut many("last-")));
        assert_eq!(book.len(), 2_000);
    }
}
