//! Whether there is a desktop a person can see here, and which kind.

use std::time::Duration;

use zbus::connection::Builder;
use zbus::zvariant::OwnedVariant;
use zbus::{Connection, OwnedObjectPath};

use crate::desktop::DesktopSession;

/// Longest wait for the login service or the screen saver. They are on this computer.
const ASK_TIMEOUT: Duration = Duration::from_millis(500);

const LOGIN: &str = "org.freedesktop.login1";

/// Which display system the desktop runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Display {
    /// Windows, input and pictures can all be reached.
    X11,
    /// Only what apps say over the accessibility bus.
    Wayland,
}

/// The display named by the environment, as `(XDG_SESSION_TYPE, WAYLAND_DISPLAY, DISPLAY)`.
fn display_in(kind: &str, wayland: bool, x11: bool) -> Option<Display> {
    match kind {
        "x11" if x11 => Some(Display::X11),
        "wayland" if wayland => Some(Display::Wayland),
        // No session type, or one that has no display: whatever display is there.
        _ if wayland => Some(Display::Wayland),
        _ if x11 => Some(Display::X11),
        _ => None,
    }
}

pub(super) fn display() -> Option<Display> {
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    display_in(
        &std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
        set("WAYLAND_DISPLAY"),
        set("DISPLAY"),
    )
}

/// What the login service says about the session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Login {
    /// It is the one on the screen. Unknown when the service does not say.
    active: Option<bool>,
    locked: bool,
}

fn state(display: Option<Display>, login: Login, saver: bool) -> DesktopSession {
    if display.is_none() {
        DesktopSession::Unavailable("There is no desktop on this machine that a person can see.")
    } else if login.locked || login.active == Some(false) || saver {
        DesktopSession::Locked
    } else {
        DesktopSession::Available
    }
}

async fn property(conn: &Connection, path: &str, name: &str) -> Option<OwnedVariant> {
    let reply = conn
        .call_method(
            Some(LOGIN),
            path,
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.freedesktop.login1.Session", name),
        )
        .await
        .ok()?;
    reply.body().deserialize::<OwnedVariant>().ok()
}

async fn login() -> Option<Login> {
    let conn = Builder::system()
        .method_timeout(ASK_TIMEOUT)
        .build()
        .await
        .ok()?;
    let named = match std::env::var("XDG_SESSION_ID") {
        Ok(id) if !id.is_empty() => conn
            .call_method(
                Some(LOGIN),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "GetSession",
                &(id,),
            )
            .await
            .ok()
            .and_then(|reply| reply.body().deserialize::<OwnedObjectPath>().ok())
            .map(|path| path.to_string()),
        _ => None,
    };
    // A service has no session of its own; "auto" is then the person's graphical one.
    let path = named.unwrap_or_else(|| "/org/freedesktop/login1/session/auto".to_owned());
    // A text login (ssh, a console) is not the session on the screen.
    let kind = property(&conn, &path, "Type").await?;
    let kind = String::try_from(kind).ok()?;
    if !matches!(kind.as_str(), "x11" | "wayland" | "mir") {
        return None;
    }
    let flag = |value: Option<OwnedVariant>| value.and_then(|v| bool::try_from(v).ok());
    Some(Login {
        active: flag(property(&conn, &path, "Active").await),
        locked: flag(property(&conn, &path, "LockedHint").await).unwrap_or(false),
    })
}

/// Whether the desktop's own screen saver or lock covers the screen. Nothing is started to ask.
async fn saver() -> bool {
    let Ok(conn) = Builder::session().method_timeout(ASK_TIMEOUT).build().await else {
        return false;
    };
    for (name, path) in [
        ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"),
        (
            "org.freedesktop.ScreenSaver",
            "/org/freedesktop/ScreenSaver",
        ),
        ("org.cinnamon.ScreenSaver", "/org/cinnamon/ScreenSaver"),
        ("org.mate.ScreenSaver", "/org/mate/ScreenSaver"),
        ("org.xfce.ScreenSaver", "/org/xfce/ScreenSaver"),
    ] {
        if covers(&conn, name, path).await == Some(true) {
            return true;
        }
    }
    false
}

async fn covers(conn: &Connection, name: &str, path: &str) -> Option<bool> {
    let owned = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &(name,),
        )
        .await
        .ok()?;
    if !owned.body().deserialize::<bool>().ok()? {
        return None;
    }
    let reply = conn
        .call_method(Some(name), path, Some(name), "GetActive", &())
        .await
        .ok()?;
    reply.body().deserialize::<bool>().ok()
}

pub(super) fn session() -> DesktopSession {
    let display = display();
    if display.is_none() {
        return state(None, Login::default(), false);
    }
    zbus::block_on(async {
        let login = login().await.unwrap_or_default();
        let saver = !login.locked && saver().await;
        state(display, login, saver)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_comes_from_the_environment() {
        use Display::{Wayland, X11};
        assert_eq!(display_in("x11", false, true), Some(X11));
        assert_eq!(display_in("wayland", true, true), Some(Wayland));
        // An X11 session that runs inside a Wayland one keeps its own kind.
        assert_eq!(display_in("x11", true, true), Some(X11));
        assert_eq!(display_in("", true, true), Some(Wayland));
        assert_eq!(display_in("", false, true), Some(X11));
        assert_eq!(display_in("tty", false, true), Some(X11));
        assert_eq!(display_in("tty", false, false), None);
        assert_eq!(display_in("x11", false, false), None);
    }

    #[test]
    fn locked_or_switched_away_is_not_available() {
        let on = Login {
            active: Some(true),
            locked: false,
        };
        let x11 = Some(Display::X11);
        assert_eq!(state(x11, on, false), DesktopSession::Available);
        assert_eq!(
            state(x11, Login::default(), false),
            DesktopSession::Available
        );
        assert_eq!(state(x11, on, true), DesktopSession::Locked);
        let locked = Login { locked: true, ..on };
        assert_eq!(state(x11, locked, false), DesktopSession::Locked);
        let away = Login {
            active: Some(false),
            locked: false,
        };
        assert_eq!(state(x11, away, false), DesktopSession::Locked);
        assert!(matches!(
            state(None, on, false),
            DesktopSession::Unavailable(_)
        ));
    }
}
