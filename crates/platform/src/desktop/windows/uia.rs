//! Reads a window's controls through UI Automation: one bulk request for the whole tree.

use noyce_core::desktop::{ActionKind, DesktopNode, MAX_DEPTH, MAX_NODES, NodeStates, Rect, Role};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::*;
use windows::core::Interface;

use crate::Error;

/// Nodes read before [`noyce_core::desktop::cap_tree`] picks which stay.
const RAW_MAX_NODES: usize = MAX_NODES * 3;
/// Values fetched per read: each is one call into the app.
const MAX_VALUE_READS: usize = 300;
/// Longest value kept, enough for every check an agent may ask.
const VALUE_READ_CHARS: i32 = 2_000;

pub(super) fn os(call: &'static str, e: &windows::core::Error) -> Error {
    // The app closed the control or the window while it was read.
    const UIA_E_ELEMENTNOTAVAILABLE: i32 = 0x8004_0201_u32 as i32;
    const UIA_E_TIMEOUT: i32 = 0x8013_1505_u32 as i32;
    match e.code().0 {
        UIA_E_ELEMENTNOTAVAILABLE => Error::DesktopElementGone,
        UIA_E_TIMEOUT => Error::DesktopTimeout,
        code => Error::DesktopOs { call, code },
    }
}

const PROPERTIES: &[UIA_PROPERTY_ID] = &[
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_IsPasswordPropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsTextPatternAvailablePropertyId,
];

/// The request that brings a whole window in one call. A value is never part of it, so a
/// password is never asked for.
/// What one read fetches: every property of `PROPERTIES`, for the whole window at once
/// (`whole`) or for one element and its children.
pub(super) fn cache_request(
    auto: &IUIAutomation,
    whole: bool,
) -> Result<IUIAutomationCacheRequest, Error> {
    // SAFETY: COM calls on interfaces this thread owns; every result is checked.
    unsafe {
        let request = auto
            .CreateCacheRequest()
            .map_err(|e| os("CreateCacheRequest", &e))?;
        for property in PROPERTIES {
            request
                .AddProperty(*property)
                .map_err(|e| os("AddProperty", &e))?;
        }
        request
            .SetTreeScope(if whole {
                TreeScope_Subtree
            } else {
                TreeScope(TreeScope_Element.0 | TreeScope_Children.0)
            })
            .map_err(|e| os("SetTreeScope", &e))?;
        let control = auto
            .ControlViewCondition()
            .map_err(|e| os("ControlViewCondition", &e))?;
        request
            .SetTreeFilter(&control)
            .map_err(|e| os("SetTreeFilter", &e))?;
        request
            .SetAutomationElementMode(AutomationElementMode_Full)
            .map_err(|e| os("SetAutomationElementMode", &e))?;
        Ok(request)
    }
}

#[allow(non_upper_case_globals)] // the system's own names
pub(super) fn role_of(control: UIA_CONTROLTYPE_ID) -> Role {
    match control {
        UIA_WindowControlTypeId => Role::Window,
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => Role::Button,
        UIA_EditControlTypeId => Role::Edit,
        UIA_TextControlTypeId => Role::Text,
        UIA_CheckBoxControlTypeId => Role::CheckBox,
        UIA_RadioButtonControlTypeId => Role::RadioButton,
        UIA_ComboBoxControlTypeId => Role::ComboBox,
        UIA_ListControlTypeId => Role::List,
        UIA_ListItemControlTypeId => Role::ListItem,
        UIA_MenuControlTypeId => Role::Menu,
        UIA_MenuBarControlTypeId => Role::MenuBar,
        UIA_MenuItemControlTypeId => Role::MenuItem,
        UIA_TabControlTypeId => Role::Tab,
        UIA_TabItemControlTypeId => Role::TabItem,
        UIA_TreeControlTypeId => Role::Tree,
        UIA_TreeItemControlTypeId => Role::TreeItem,
        UIA_TableControlTypeId | UIA_DataGridControlTypeId => Role::Table,
        UIA_DataItemControlTypeId => Role::Row,
        UIA_HyperlinkControlTypeId => Role::Link,
        UIA_ImageControlTypeId => Role::Image,
        UIA_GroupControlTypeId => Role::Group,
        UIA_PaneControlTypeId | UIA_CustomControlTypeId => Role::Pane,
        UIA_ToolBarControlTypeId | UIA_AppBarControlTypeId => Role::ToolBar,
        UIA_ScrollBarControlTypeId | UIA_ThumbControlTypeId => Role::ScrollBar,
        UIA_SliderControlTypeId => Role::Slider,
        UIA_SpinnerControlTypeId => Role::Spinner,
        UIA_ProgressBarControlTypeId => Role::ProgressBar,
        UIA_DocumentControlTypeId => Role::Document,
        UIA_StatusBarControlTypeId => Role::StatusBar,
        UIA_HeaderControlTypeId | UIA_HeaderItemControlTypeId => Role::Header,
        _ => Role::Other,
    }
}

struct Walk<'a> {
    elements: &'a mut Vec<IUIAutomationElement>,
    /// Set when the window is read level by level: children are fetched per element.
    level: Option<&'a IUIAutomationCacheRequest>,
    value_reads: usize,
    truncated: bool,
}

fn flag(el: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> bool {
    // SAFETY: reads a property the cache request asked for; a failure reads as false.
    unsafe { el.GetCachedPropertyValue(property) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false)
}

fn number(el: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> Option<i32> {
    // SAFETY: as in `flag`. A pattern the control lacks gives a value that is not a number.
    unsafe { el.GetCachedPropertyValueEx(property, true) }
        .ok()
        .and_then(|v| i32::try_from(&v).ok())
}

/// The text a field holds. Only called for a field that is not a password.
fn value_of(el: &IUIAutomationElement, has_value: bool) -> Option<String> {
    // SAFETY: COM calls on a live element; every failure reads as "no value".
    unsafe {
        if has_value {
            let v = el.GetCurrentPropertyValue(UIA_ValueValuePropertyId).ok()?;
            let text = windows::core::BSTR::try_from(&v).ok()?.to_string();
            return Some(text.chars().take(VALUE_READ_CHARS as usize).collect());
        }
        let pattern: IUIAutomationTextPattern =
            el.GetCurrentPattern(UIA_TextPatternId).ok()?.cast().ok()?;
        let text = pattern
            .DocumentRange()
            .ok()?
            .GetText(VALUE_READ_CHARS)
            .ok()?;
        Some(text.to_string())
    }
}

fn node(el: &IUIAutomationElement, depth: usize, walk: &mut Walk<'_>) -> DesktopNode {
    let handle = u32::try_from(walk.elements.len()).unwrap_or(u32::MAX);
    walk.elements.push(el.clone());
    // SAFETY: cached reads of properties the cache request asked for; failures read as empty.
    let (control, name, automation_id, rect) = unsafe {
        (
            el.CachedControlType().unwrap_or_default(),
            el.CachedName().map(|n| n.to_string()).unwrap_or_default(),
            el.CachedAutomationId()
                .map(|n| n.to_string())
                .unwrap_or_default(),
            el.CachedBoundingRectangle().ok(),
        )
    };
    let role = role_of(control);
    let password = flag(el, UIA_IsPasswordPropertyId);
    let has_value = flag(el, UIA_IsValuePatternAvailablePropertyId);
    let writable = has_value && !flag(el, UIA_ValueIsReadOnlyPropertyId);
    let mut actions = Vec::new();
    let mut offer = |on: bool, kind: ActionKind| {
        if on {
            actions.push(kind);
        }
    };
    offer(
        flag(el, UIA_IsInvokePatternAvailablePropertyId),
        ActionKind::Invoke,
    );
    offer(writable, ActionKind::SetValue);
    offer(
        flag(el, UIA_IsTogglePatternAvailablePropertyId),
        ActionKind::Toggle,
    );
    offer(
        flag(el, UIA_IsSelectionItemPatternAvailablePropertyId),
        ActionKind::Select,
    );
    offer(
        flag(el, UIA_IsExpandCollapsePatternAvailablePropertyId),
        ActionKind::ExpandCollapse,
    );
    offer(
        flag(el, UIA_IsScrollPatternAvailablePropertyId),
        ActionKind::Scroll,
    );
    offer(
        flag(el, UIA_IsKeyboardFocusablePropertyId),
        ActionKind::Focus,
    );

    let reads_text = matches!(role, Role::Edit | Role::Document)
        && flag(el, UIA_IsTextPatternAvailablePropertyId);
    let value = if !password
        && (has_value || reads_text)
        && !matches!(role, Role::Window | Role::Pane)
        && walk.value_reads < MAX_VALUE_READS
    {
        walk.value_reads += 1;
        value_of(el, has_value)
    } else {
        None
    };
    let toggle = number(el, UIA_ToggleToggleStatePropertyId);
    let expand = number(el, UIA_ExpandCollapseExpandCollapseStatePropertyId);
    let mut out = DesktopNode {
        id: None,
        handle,
        automation_id: (!automation_id.is_empty()).then_some(automation_id),
        role,
        name,
        value,
        states: NodeStates {
            enabled: flag(el, UIA_IsEnabledPropertyId),
            focused: flag(el, UIA_HasKeyboardFocusPropertyId),
            selected: flag(el, UIA_SelectionItemIsSelectedPropertyId),
            expanded: match expand {
                Some(e) if e == ExpandCollapseState_Collapsed.0 => Some(false),
                Some(e) if e == ExpandCollapseState_LeafNode.0 => None,
                Some(_) => Some(true),
                None => None,
            },
            checked: match toggle {
                Some(t) if t == ToggleState_On.0 => Some(true),
                Some(t) if t == ToggleState_Off.0 => Some(false),
                _ => None,
            },
            password,
            offscreen: flag(el, UIA_IsOffscreenPropertyId),
        },
        bounds: rect
            .map(|r| Rect {
                x: r.left,
                y: r.top,
                w: r.right - r.left,
                h: r.bottom - r.top,
            })
            .filter(|r| r.w > 0 && r.h > 0),
        actions,
        children: Vec::new(),
    };
    if depth + 1 >= MAX_DEPTH {
        return out;
    }
    // SAFETY: COM calls on a live element; a failure leaves this element without children.
    let children = unsafe {
        match walk.level {
            Some(level) => el
                .BuildUpdatedCache(level)
                .and_then(|fresh| fresh.GetCachedChildren()),
            None => el.GetCachedChildren(),
        }
    };
    let Ok(children) = children else {
        return out;
    };
    // SAFETY: plain reads of the array just returned.
    let len = unsafe { children.Length() }.unwrap_or(0);
    for i in 0..len {
        if walk.elements.len() >= RAW_MAX_NODES {
            walk.truncated = true;
            break;
        }
        // SAFETY: `i` is inside the array's length.
        if let Ok(child) = unsafe { children.GetElement(i) } {
            out.children.push(node(&child, depth + 1, walk));
        }
    }
    out
}

/// Reads the window into a tree. `elements[handle]` is the live element of each node.
///
/// One call fetches the whole window. Some windows refuse that (a classic dropdown while it
/// is open, for one); those are read level by level, which loses only the part that fails.
pub(super) fn read_tree(
    auto: &IUIAutomation,
    whole: &IUIAutomationCacheRequest,
    level: &IUIAutomationCacheRequest,
    hwnd: HWND,
    elements: &mut Vec<IUIAutomationElement>,
) -> Result<(DesktopNode, bool), Error> {
    // SAFETY: COM calls on this thread's automation object; the results are checked.
    let (root, level) = match unsafe { auto.ElementFromHandleBuildCache(hwnd, whole) } {
        Ok(root) => (root, None),
        Err(_) => (
            // SAFETY: as above.
            unsafe { auto.ElementFromHandleBuildCache(hwnd, level) }
                .map_err(|e| os("ElementFromHandleBuildCache", &e))?,
            Some(level),
        ),
    };
    elements.clear();
    let mut walk = Walk {
        elements,
        level,
        value_reads: 0,
        truncated: false,
    };
    let mut tree = node(&root, 0, &mut walk);
    // The top element is the window whatever the app calls it.
    tree.role = Role::Window;
    let raw_truncated = walk.truncated;
    let (tree, capped) = noyce_core::desktop::cap_tree(tree);
    Ok((tree, capped || raw_truncated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_from_control_types() {
        assert_eq!(role_of(UIA_ButtonControlTypeId), Role::Button);
        assert_eq!(role_of(UIA_EditControlTypeId), Role::Edit);
        assert_eq!(role_of(UIA_CheckBoxControlTypeId), Role::CheckBox);
        assert_eq!(role_of(UIA_ComboBoxControlTypeId), Role::ComboBox);
        assert_eq!(role_of(UIA_DocumentControlTypeId), Role::Document);
        assert_eq!(role_of(UIA_CONTROLTYPE_ID(1)), Role::Other);
    }
}
