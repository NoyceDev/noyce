//! Acting on a control through what the app itself offers, so the pointer does not move and the
//! window need not be in front.

use std::collections::HashMap;

use noyce_core::desktop::{Action, Role, ScrollDir};

use super::bus::{ACCESSIBLE, ACTION, Bus, COMPONENT, EDITABLE, Obj, SELECTION, VALUE};
use super::tree::{self, EXPAND, Element, PRESS, TOGGLE, action_named, state};
use crate::Error;

/// A press that got no answer in time went through all the same: the app is inside it, most
/// often because it opened a dialog and waits for it.
fn pressed(result: Result<bool, Error>) -> Result<(), Error> {
    match result {
        Ok(true) | Err(Error::DesktopTimeout) => Ok(()),
        Ok(false) => Err(Error::DesktopNoPattern),
        Err(e) => Err(e),
    }
}

async fn press(bus: &Bus, el: &Element, wanted: &[&str]) -> Result<(), Error> {
    let at = action_named(&el.actions, wanted).ok_or(Error::DesktopNoPattern)?;
    pressed(bus.call(&el.obj, ACTION, "DoAction", &(at,)).await)
}

/// Asks the control again whether it is a secure field. Not knowing reads as yes.
async fn is_secure(bus: &Bus, obj: &Obj) -> bool {
    let role = bus.call::<_, u32>(obj, ACCESSIBLE, "GetRole", &()).await;
    let attributes = bus
        .call::<_, HashMap<String, String>>(obj, ACCESSIBLE, "GetAttributes", &())
        .await;
    match (role, attributes) {
        (Ok(role), Ok(attributes)) => tree::is_password(role, &attributes),
        _ => true,
    }
}

async fn states(bus: &Bus, obj: &Obj) -> Result<tree::States, Error> {
    let words: Vec<u32> = bus.call(obj, ACCESSIBLE, "GetState", &()).await?;
    Ok(tree::States::from_words(&words))
}

async fn choose(bus: &Bus, list: &Element, index: i32) -> Result<(), Error> {
    // Choosing one means only that one, also where several could be chosen.
    if list.multiselect {
        let _ = bus
            .call::<_, bool>(&list.obj, SELECTION, "ClearSelection", &())
            .await;
    }
    pressed(
        bus.call(&list.obj, SELECTION, "SelectChild", &(index,))
            .await,
    )
}

/// Chooses an item of a dropdown by its text.
async fn choose_text(bus: &Bus, all: &[Element], list: &Element, text: &str) -> Result<(), Error> {
    let mut inside = list.children.clone();
    let mut items = Vec::new();
    while let Some(at) = inside.pop() {
        let Some(el) = all.get(at) else { continue };
        if matches!(el.role, Role::MenuItem | Role::ListItem) {
            items.push(el);
        } else {
            inside.extend(&el.children);
        }
    }
    let item = items
        .iter()
        .find(|el| el.name == text)
        .ok_or(Error::DesktopNoPattern)?;
    match choose(bus, list, item.index).await {
        Ok(()) => Ok(()),
        Err(_) => press(bus, item, PRESS).await,
    }
}

async fn set_value(bus: &Bus, all: &[Element], el: &Element, text: &str) -> Result<(), Error> {
    if is_secure(bus, &el.obj).await {
        return Err(Error::DesktopNoPattern);
    }
    if el.editable {
        // The bus ends the connection of a program that sends this character.
        let text = text.replace('\0', "");
        let done: bool = bus
            .call(&el.obj, EDITABLE, "SetTextContents", &(text,))
            .await?;
        return if done {
            Ok(())
        } else {
            Err(Error::DesktopNoPattern)
        };
    }
    if el.role == Role::ComboBox && el.selects {
        return choose_text(bus, all, el, text).await;
    }
    let number: f64 = text.trim().parse().map_err(|_| Error::DesktopNoPattern)?;
    if !el.number || !number.is_finite() {
        return Err(Error::DesktopNoPattern);
    }
    bus.set(&el.obj, VALUE, "CurrentValue", number).await
}

/// Moves the scroll bar of a pane by about what it shows. `Ok(false)`: it has none.
async fn scroll(bus: &Bus, all: &[Element], el: &Element, dir: ScrollDir) -> Result<bool, Error> {
    let vertical = matches!(dir, ScrollDir::Up | ScrollDir::Down);
    let Some(bar) = el
        .children
        .iter()
        .filter_map(|c| all.get(*c))
        .find(|c| c.role == Role::ScrollBar && c.number && c.vertical == vertical)
    else {
        return Ok(false);
    };
    let now: f64 = bus.get(&bar.obj, VALUE, "CurrentValue").await?;
    let most: f64 = bus.get(&bar.obj, VALUE, "MaximumValue").await?;
    let least: f64 = bus.get(&bar.obj, VALUE, "MinimumValue").await?;
    let page = el
        .bounds
        .map(|b| f64::from(if vertical { b.h } else { b.w }) * 0.9)
        .filter(|page| *page > 0.0 && *page < most - least)
        .unwrap_or((most - least) / 10.0);
    let next = match dir {
        ScrollDir::Up | ScrollDir::Left => now - page,
        ScrollDir::Down | ScrollDir::Right => now + page,
    };
    let next = next.max(least).min(most.max(least));
    bus.set(&bar.obj, VALUE, "CurrentValue", next).await?;
    Ok(true)
}

/// Does `action` the control's own way. `Ok(false)`: only the wheel of the mouse could.
pub(super) async fn act(
    bus: &Bus,
    all: &[Element],
    el: &Element,
    action: &Action,
) -> Result<bool, Error> {
    match action {
        Action::Invoke => press(bus, el, PRESS).await?,
        Action::Toggle => press(bus, el, TOGGLE).await?,
        Action::SetValue(text) => set_value(bus, all, el, text).await?,
        Action::Select => {
            let list = el.parent.and_then(|p| all.get(p)).filter(|p| p.selects);
            match list {
                Some(list) if el.role != Role::RadioButton => choose(bus, list, el.index).await?,
                _ => press(bus, el, PRESS).await?,
            }
        }
        Action::Expand(open) => {
            // The state may have changed since the window was read, and the action only turns
            // it around.
            let states = states(bus, &el.obj).await?;
            let now = el.expanded.map(|_| states.has(state::EXPANDED));
            if now != Some(*open) {
                press(bus, el, EXPAND).await?;
            }
        }
        Action::Focus => {
            let done: bool = bus.call(&el.obj, COMPONENT, "GrabFocus", &()).await?;
            if !done {
                return Err(Error::DesktopNoPattern);
            }
        }
        Action::Scroll(dir) => return scroll(bus, all, el, *dir).await,
        Action::TypeText(_)
        | Action::Key(_)
        | Action::ClickAt { .. }
        | Action::Click { .. }
        | Action::Hover { .. }
        | Action::Drag { .. }
        | Action::ScrollAt { .. }
        | Action::CloseWindow => {
            return Err(Error::DesktopNoPattern);
        }
    }
    Ok(true)
}
