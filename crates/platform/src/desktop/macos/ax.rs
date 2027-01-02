//! Reads a window's controls through the Accessibility API (`AXUIElement`). Every call is a
//! message to the app and gives up after [`MESSAGE_SECS`], so an app that hangs cannot hold
//! Noyce.

use std::collections::VecDeque;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use noyce_core::desktop::{DesktopNode, MAX_DEPTH, MAX_NODES, NodeStates, Rect, Role};
use objc2_application_services::{
    AXCopyMultipleAttributeOptions, AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions,
    AXUIElement, AXValue, AXValueType, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGSize,
};

use super::super::macos_rules::{
    self as rules, AX_ATTRIBUTE_UNSUPPORTED, AX_NO_VALUE, Offers, Place, Read, ax_error, is_secure,
    press_action, role_of,
};
use crate::Error;

/// An element of another app. Used only on the worker thread.
pub(super) type El = CFRetained<AXUIElement>;

/// Longest an app may take to answer one message.
pub(super) const MESSAGE_SECS: f32 = 1.0;
/// Longest one read of a window may take; what was read by then is shown as cut short.
const READ_BUDGET: Duration = Duration::from_secs(4);
/// Longest value kept, enough for every check an agent may ask.
const VALUE_CHARS: usize = 2_000;
/// Lists longer than this are read by what they show now, not from their first row.
const LONG_LIST: usize = 200;

/// Read in one message per control. The value is never part of it: whether a field is secure
/// is known first, so a password is never asked for.
const ATTRIBUTES: [&str; 18] = [
    "AXRole",
    "AXSubrole",
    "AXTitle",
    "AXDescription",
    "AXTitleUIElement",
    "AXPlaceholderValue",
    "AXHelp",
    "AXIdentifier",
    "AXEnabled",
    "AXFocused",
    "AXSelected",
    "AXExpanded",
    "AXDisclosing",
    "AXPosition",
    "AXSize",
    "AXVerticalScrollBar",
    "AXHorizontalScrollBar",
    "AXChildren",
];
/// What tells whether a control is secure.
const KIND: [&str; 2] = ["AXRole", "AXSubrole"];
/// What a window is recognized by.
const PLACE: [&str; 3] = ["AXTitle", "AXPosition", "AXSize"];

/// Whether the person allowed Noyce to use other apps.
pub(super) fn trusted() -> bool {
    // SAFETY: takes nothing and only reads a setting.
    unsafe { AXIsProcessTrusted() }
}

/// Asks the person to allow Noyce to use other apps. macOS shows its own question, which
/// leads to the page of System Settings, and puts Noyce in the list there. It does not wait
/// for the answer, and shows nothing when Noyce is allowed already.
pub(super) fn ask_trust() {
    // SAFETY: reads a constant of the system.
    let prompt = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::from_slices(&[prompt], &[CFBoolean::new(true)]);
    // SAFETY: the dictionary has the one key this call knows, with a boolean as it wants.
    let _ = unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
}

/// Sets how long any message of this process may take.
pub(super) fn limit_messages() {
    // SAFETY: plain calls. On the system-wide element the timeout is for the whole process.
    let _ = unsafe { AXUIElement::new_system_wide().set_messaging_timeout(MESSAGE_SECS) };
}

/// The accessibility element of a running app.
pub(super) fn app(pid: u32) -> El {
    // SAFETY: takes any process id; one that is gone gives an element whose reads fail.
    unsafe { AXUIElement::new_application(pid as libc::pid_t) }
}

fn checked(call: &'static str, code: AXError) -> Result<(), Error> {
    if code == AXError::Success {
        Ok(())
    } else {
        Err(ax_error(call, code.0))
    }
}

/// Keeps the errors that are about the whole app, and turns the others, which are about one
/// answer, into "nothing".
fn soft<T: Default>(result: Result<T, Error>) -> Result<T, Error> {
    match result {
        Err(e @ (Error::DesktopTimeout | Error::DesktopPermission(_))) => Err(e),
        other => Ok(other.unwrap_or_default()),
    }
}

/// Reads one attribute. Never call it for the value of a control not known to be open.
pub(super) fn attribute(el: &AXUIElement, name: &str) -> Result<CFRetained<CFType>, Error> {
    let mut value: *const CFType = std::ptr::null();
    // SAFETY: `value` is a writable local; on success it holds an object this call owns,
    // which `from_raw` takes over.
    unsafe {
        let code = el.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value));
        checked("AXUIElementCopyAttributeValue", code)?;
        NonNull::new(value.cast_mut())
            .map(|v| CFRetained::from_raw(v))
            .ok_or(Error::DesktopNoPattern)
    }
}

/// An attribute that is another element.
pub(super) fn element(el: &AXUIElement, name: &str) -> Result<El, Error> {
    attribute(el, name)?
        .downcast::<AXUIElement>()
        .map_err(|_| Error::DesktopNoPattern)
}

/// An attribute that is a list of elements.
pub(super) fn elements(el: &AXUIElement, name: &str) -> Result<Vec<El>, Error> {
    Ok(as_elements(&*attribute(el, name)?))
}

/// An attribute that is on or off; none when the control does not have it.
pub(super) fn flag(el: &AXUIElement, name: &str) -> Result<Option<bool>, Error> {
    soft(attribute(el, name).map(|v| as_flag(&v)))
}

/// Whether an attribute can be changed.
pub(super) fn settable(el: &AXUIElement, name: &str) -> Result<bool, Error> {
    let mut on = 0u8;
    // SAFETY: `on` is a writable local of the size the call writes.
    let code =
        unsafe { el.is_attribute_settable(&CFString::from_str(name), NonNull::from(&mut on)) };
    soft(checked("AXUIElementIsAttributeSettable", code).map(|()| on != 0))
}

/// Changes an attribute.
pub(super) fn set(el: &AXUIElement, name: &str, value: &CFType) -> Result<(), Error> {
    // SAFETY: both arguments are live objects; the app checks the type and refuses a wrong one.
    let code = unsafe { el.set_attribute_value(&CFString::from_str(name), value) };
    checked("AXUIElementSetAttributeValue", code)
}

/// Switches an attribute on or off.
pub(super) fn set_flag(el: &AXUIElement, name: &str, on: bool) -> Result<(), Error> {
    set(el, name, CFBoolean::new(on).as_ref())
}

/// Performs one of the control's own actions.
pub(super) fn perform(el: &AXUIElement, action: &str) -> Result<(), Error> {
    // SAFETY: a live element and a live string; an action it lacks gives an error.
    let code = unsafe { el.perform_action(&CFString::from_str(action)) };
    checked("AXUIElementPerformAction", code)
}

/// The names of the control's own actions.
pub(super) fn action_names(el: &AXUIElement) -> Result<Vec<String>, Error> {
    let mut names: *const CFArray = std::ptr::null();
    // SAFETY: `names` is a writable local; on success it holds an array this call owns.
    let names = unsafe {
        let code = el.copy_action_names(NonNull::from(&mut names));
        soft(checked("AXUIElementCopyActionNames", code))?;
        NonNull::new(names.cast_mut()).map(|n| CFRetained::from_raw(n))
    };
    let items = names.map_or_else(Vec::new, |n| items(&n));
    Ok(items
        .iter()
        .filter_map(|n| n.downcast_ref::<CFString>().map(ToString::to_string))
        .collect())
}

/// The objects in an array the Accessibility API gave.
fn items(array: &CFArray) -> Vec<CFRetained<CFType>> {
    // SAFETY: the arrays of this API hold Core Foundation objects, and `CFType` is any of
    // them; the array is only read, for as long as the borrow lasts.
    let array = unsafe { &*std::ptr::from_ref(array).cast::<CFArray<CFType>>() };
    array.to_vec()
}

fn as_elements(value: &CFType) -> Vec<El> {
    value
        .downcast_ref::<CFArray>()
        .map_or_else(Vec::new, items)
        .into_iter()
        .filter_map(|i| i.downcast::<AXUIElement>().ok())
        .collect()
}

fn as_number(value: &CFType) -> Option<f64> {
    let on = |b: &CFBoolean| f64::from(u8::from(b.as_bool()));
    value
        .downcast_ref::<CFNumber>()
        .and_then(CFNumber::as_f64)
        .or_else(|| value.downcast_ref::<CFBoolean>().map(on))
}

fn as_flag(value: &CFType) -> Option<bool> {
    as_number(value).map(|n| n != 0.0)
}

fn as_text(value: &CFType) -> Option<String> {
    if let Some(text) = value.downcast_ref::<CFString>() {
        return Some(text.to_string().chars().take(VALUE_CHARS).collect());
    }
    as_number(value).map(rules::number_text)
}

/// Takes the C structure out of an `AXValue`, when it holds one of this kind.
fn unpack<T: Default>(value: &CFType, kind: AXValueType) -> Option<T> {
    let value = value.downcast_ref::<AXValue>()?;
    let mut out = T::default();
    // SAFETY: every caller pairs `kind` with the type of that kind (CGPoint, CGSize, or an
    // i32 for an error), so at most `size_of::<T>()` bytes are written; a value of another
    // kind writes nothing and gives false.
    let ok = unsafe { value.value(kind, NonNull::from(&mut out).cast()) };
    ok.then_some(out)
}

/// Several attributes of one element, read in one message.
struct Attributes {
    names: &'static [&'static str],
    values: Vec<CFRetained<CFType>>,
}

impl Attributes {
    fn read(el: &AXUIElement, names: &'static [&'static str]) -> Result<Self, Error> {
        let wanted: Vec<_> = names.iter().map(|n| CFString::from_static_str(n)).collect();
        let wanted = CFArray::from_retained_objects(&wanted);
        let mut values: *const CFArray = std::ptr::null();
        // SAFETY: `wanted` is an array of strings; `values` is a writable local that on
        // success holds an array this call owns.
        let values = unsafe {
            let code = el.copy_multiple_attribute_values(
                wanted.as_ref(),
                AXCopyMultipleAttributeOptions::empty(),
                NonNull::from(&mut values),
            );
            checked("AXUIElementCopyMultipleAttributeValues", code)?;
            NonNull::new(values.cast_mut())
                .map(|v| CFRetained::from_raw(v))
                .ok_or(Error::DesktopNoPattern)?
        };
        Ok(Self {
            names,
            values: items(&values),
        })
    }

    fn get(&self, name: &str) -> Option<&CFType> {
        let at = self.names.iter().position(|n| *n == name)?;
        self.values.get(at).map(|v| &**v)
    }

    /// A text, and if there is none, whether that is because the app did not say.
    fn said(&self, name: &str) -> Read {
        let Some(value) = self.get(name) else {
            return Read::Failed;
        };
        if let Some(text) = value.downcast_ref::<CFString>() {
            return Read::Text(text.to_string());
        }
        // In place of a value it does not have, an app gives an error wrapped as a value.
        match unpack::<i32>(value, AXValueType::AXError) {
            Some(AX_NO_VALUE | AX_ATTRIBUTE_UNSUPPORTED) | None => Read::Absent,
            Some(_) => Read::Failed,
        }
    }

    fn text(&self, name: &str) -> Option<String> {
        self.get(name)?
            .downcast_ref::<CFString>()
            .map(ToString::to_string)
            .filter(|t| !t.trim().is_empty())
    }

    fn flag(&self, name: &str) -> Option<bool> {
        as_flag(self.get(name)?)
    }

    fn has_element(&self, name: &str) -> bool {
        self.get(name)
            .is_some_and(|v| v.downcast_ref::<AXUIElement>().is_some())
    }

    fn bounds(&self) -> Option<Rect> {
        let at: CGPoint = unpack(self.get("AXPosition")?, AXValueType::CGPoint)?;
        let size: CGSize = unpack(self.get("AXSize")?, AXValueType::CGSize)?;
        Some(rules::rect(at.x, at.y, size.width, size.height)).filter(|r| r.w > 0 && r.h > 0)
    }

    fn secure(&self) -> bool {
        is_secure(&self.said("AXRole"), &self.said("AXSubrole"))
    }
}

/// Whether the control is a secure field, asked now. No answer reads as yes.
pub(super) fn secure_now(el: &AXUIElement) -> bool {
    Attributes::read(el, &KIND).map_or(true, |a| a.secure())
}

/// Whether the keyboard focus of the app is in a secure field. No answer reads as yes.
pub(super) fn focus_is_secure(app: &AXUIElement) -> bool {
    element(app, "AXFocusedUIElement").map_or(true, |el| secure_now(&el))
}

/// The windows of an app with their places and titles, front to back.
pub(super) fn windows_of(app: &AXUIElement) -> Result<Vec<(El, Place)>, Error> {
    let mut found = Vec::new();
    for window in soft(elements(app, "AXWindows"))? {
        let place = match Attributes::read(&window, &PLACE) {
            Err(e @ Error::DesktopTimeout) => return Err(e),
            Err(_) => continue, // closed meanwhile
            Ok(place) => place,
        };
        if let Some(bounds) = place.bounds() {
            let title = place.text("AXTitle").unwrap_or_default();
            found.push((window, (bounds, title)));
        }
    }
    Ok(found)
}

/// The label another control gives this one. Only a plain text's value is asked for.
fn label_of(value: &CFType) -> Result<Option<String>, Error> {
    let Some(label) = value.downcast_ref::<AXUIElement>() else {
        return Ok(None);
    };
    let Some(kind) = soft(Attributes::read(label, &KIND).map(Some))? else {
        return Ok(None);
    };
    let from = match kind.text("AXRole").as_deref() {
        Some("AXStaticText") => "AXValue",
        _ => "AXTitle",
    };
    soft(attribute(label, from).map(|v| as_text(&v)))
}

/// Something still to read: the element, its parent's position, its level, and the part of
/// the screen it can show in.
struct Pending {
    el: El,
    parent: usize,
    depth: usize,
    clip: Option<Rect>,
}

/// One control, read.
struct Seen {
    node: DesktopNode,
    /// The controls inside it that are worth reading.
    inside: Vec<El>,
    /// Whether `inside` leaves out some that a person could scroll to.
    cut: bool,
    /// The part of the screen they can show in.
    clip: Option<Rect>,
}

fn node(item: &Pending, handle: usize) -> Result<Seen, Error> {
    let el = &item.el;
    let a = Attributes::read(el, &ATTRIBUTES)?;
    let role_name = a.text("AXRole").unwrap_or_default();
    let role = role_of(&role_name, a.text("AXSubrole").as_deref());
    let secure = a.secure();

    // A secure field's own parts are not looked at either.
    let mut inside = match a.get("AXChildren") {
        Some(children) if !secure => as_elements(children),
        _ => Vec::new(),
    };
    let selected = a.flag("AXSelected").unwrap_or(false);
    let opens = matches!(role_name.as_str(), "AXPopUpButton" | "AXMenuButton");
    // A menu hangs on its button only while it is open.
    let menu_open = opens && !inside.is_empty();
    if role == Role::MenuItem && !selected {
        // Every closed menu of the menu bar is there too; it is read once it is opened.
        inside.clear();
    }
    let mut cut = false;
    if inside.len() > LONG_LIST && matches!(role, Role::Table | Role::Tree | Role::List) {
        let shown = match soft(elements(el, "AXVisibleRows"))? {
            rows if rows.is_empty() => soft(elements(el, "AXVisibleChildren"))?,
            rows => rows,
        };
        if !shown.is_empty() {
            cut = shown.len() < inside.len();
            inside = shown;
        }
    }

    let actions = match role {
        Role::Text | Role::Image | Role::Group | Role::Window => Vec::new(),
        _ => action_names(el)?,
    };
    let takes_value = matches!(
        role,
        Role::Edit | Role::ComboBox | Role::Slider | Role::Spinner | Role::Document
    );
    let item_like = matches!(
        role,
        Role::Row | Role::TreeItem | Role::Cell | Role::ListItem
    );
    let interactive = takes_value
        || matches!(
            role,
            Role::Button
                | Role::CheckBox
                | Role::RadioButton
                | Role::Link
                | Role::List
                | Role::Table
                | Role::Tree
        );
    let expanded = a
        .flag("AXExpanded")
        .or_else(|| a.flag("AXDisclosing").filter(|_| role == Role::TreeItem))
        .or_else(|| opens.then_some(menu_open));
    let offers = Offers {
        secure,
        press: press_action(&actions).is_some(),
        set_value: !secure && takes_value && settable(el, "AXValue")?,
        set_selected: item_like && settable(el, "AXSelected")?,
        expands: expanded.is_some(),
        scrolls: actions
            .iter()
            .any(|n| n.starts_with("AXScroll") && n.ends_with("ByPage"))
            || a.has_element("AXVerticalScrollBar")
            || a.has_element("AXHorizontalScrollBar")
            || (role == Role::ScrollBar && actions.iter().any(|n| n == "AXIncrement")),
        set_focus: interactive && settable(el, "AXFocused")?,
    };

    let reads_value = takes_value
        || matches!(
            role,
            Role::Text | Role::CheckBox | Role::RadioButton | Role::TabItem | Role::ProgressBar
        );
    let raw = if reads_value && !secure {
        soft(attribute(el, "AXValue").map(Some))?
    } else {
        None
    };
    let on_off = matches!(role, Role::CheckBox | Role::RadioButton | Role::TabItem);
    let number = raw.as_deref().and_then(as_number).filter(|_| on_off);
    let mut value = raw.as_deref().and_then(as_text).filter(|_| !on_off);

    let mut name = a.text("AXTitle").or_else(|| a.text("AXDescription"));
    if name.is_none()
        && let Some(label) = a.get("AXTitleUIElement")
    {
        name = label_of(label)?.filter(|t| !t.trim().is_empty());
    }
    if role == Role::Text && name.is_none() {
        name = value.take();
    }
    let name = name
        .or_else(|| a.text("AXPlaceholderValue"))
        .or_else(|| a.text("AXHelp"))
        .unwrap_or_default();

    let bounds = a.bounds();
    let hidden = |b: Rect, clip: Rect| {
        let shown = rules::overlap(b, clip);
        shown.w == 0 || shown.h == 0
    };
    let offscreen = bounds.zip(item.clip).is_some_and(|(b, c)| hidden(b, c));
    let clip = match (role_name.as_str(), bounds, item.clip) {
        ("AXScrollArea", Some(b), Some(c)) => Some(rules::overlap(b, c)),
        // An open menu reaches outside its window.
        ("AXMenu", ..) => None,
        (_, _, clip) => clip,
    };
    let node = DesktopNode {
        id: None,
        handle: u32::try_from(handle).unwrap_or(u32::MAX),
        automation_id: a.text("AXIdentifier"),
        role,
        name,
        value,
        states: NodeStates {
            enabled: a.flag("AXEnabled").unwrap_or(true),
            focused: a.flag("AXFocused").unwrap_or(false),
            selected: selected || (role != Role::CheckBox && number == Some(1.0)),
            expanded,
            // 2 is "some of them": neither on nor off.
            checked: number
                .filter(|n| *n < 2.0 && role != Role::TabItem)
                .map(|n| n != 0.0),
            password: secure,
            offscreen,
        },
        bounds,
        actions: rules::action_kinds(role, offers),
        children: Vec::new(),
    };
    Ok(Seen {
        node,
        inside,
        cut,
        clip,
    })
}

/// The menus of the app, which on macOS are not in its windows. Without the Apple menu: that
/// one acts on the computer (Shut Down, Log Out), not on the app.
fn menus(app: &AXUIElement) -> Result<Vec<El>, Error> {
    let Some(bar) = soft(element(app, "AXMenuBar").map(Some))? else {
        return Ok(Vec::new());
    };
    Ok(soft(elements(&bar, "AXChildren"))?
        .into_iter()
        .skip(1)
        .collect())
}

/// Reads the window into a tree, level by level, so that what is cut off at a limit is the
/// deepest part. `found[handle]` is the live element of each node.
pub(super) fn read_tree(
    app: &AXUIElement,
    window: &El,
    found: &mut Vec<El>,
) -> Result<(DesktopNode, bool), Error> {
    let began = Instant::now();
    found.clear();
    let mut flat: Vec<(usize, DesktopNode)> = Vec::new();
    let mut truncated = false;
    let mut queue = VecDeque::from([Pending {
        el: window.clone(),
        parent: 0,
        depth: 0,
        clip: None,
    }]);
    while let Some(item) = queue.pop_front() {
        if flat.len() >= MAX_NODES || began.elapsed() > READ_BUDGET {
            truncated = true;
            break;
        }
        let at = flat.len();
        let mut seen = match node(&item, at) {
            Ok(read) => read,
            Err(e @ (Error::DesktopTimeout | Error::DesktopPermission(_))) => return Err(e),
            Err(e) if at == 0 => return Err(e),
            Err(_) => continue, // the control went away while the window was read
        };
        if at == 0 {
            // The top element is the window whatever the app calls it.
            seen.node.role = Role::Window;
            seen.clip = seen.node.bounds;
        }
        let Seen {
            node,
            inside,
            cut,
            clip,
        } = seen;
        truncated |= cut;
        let child = |el: El, clip: Option<Rect>| Pending {
            el,
            parent: at,
            depth: item.depth + 1,
            clip,
        };
        if item.depth + 1 < MAX_DEPTH {
            // More than fits in the whole tree is not worth queueing.
            truncated |= inside.len() > MAX_NODES;
            queue.extend(inside.into_iter().take(MAX_NODES).map(|el| child(el, clip)));
            if at == 0 {
                queue.extend(menus(app)?.into_iter().map(|el| child(el, None)));
            }
        } else {
            truncated |= !inside.is_empty();
        }
        found.push(item.el);
        flat.push((item.parent, node));
    }
    let root = rules::assemble(flat).ok_or(Error::DesktopElementGone)?;
    Ok((root, truncated))
}
