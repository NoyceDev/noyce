//! The accessibility bus: a D-Bus of its own on which apps describe their controls.

use std::time::Duration;

use serde::ser::Serialize;
use zbus::connection::Builder;
use zbus::zvariant::{DynamicDeserialize, DynamicType, OwnedVariant, Variant};
use zbus::{Connection, OwnedObjectPath};

use crate::Error;

/// Longest one call into an app may take. An app that stopped answering must not hold the
/// others up.
const CALL_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
pub(super) const ACTION: &str = "org.a11y.atspi.Action";
pub(super) const APPLICATION: &str = "org.a11y.atspi.Application";
pub(super) const COMPONENT: &str = "org.a11y.atspi.Component";
pub(super) const EDITABLE: &str = "org.a11y.atspi.EditableText";
pub(super) const SELECTION: &str = "org.a11y.atspi.Selection";
pub(super) const TEXT: &str = "org.a11y.atspi.Text";
pub(super) const VALUE: &str = "org.a11y.atspi.Value";

/// The program that knows which apps are on the bus.
pub(super) const REGISTRY: &str = "org.a11y.atspi.Registry";

/// One control: the app's connection and the control's path in it. A connection's name is
/// never given out again while the bus runs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Obj {
    pub(super) bus: String,
    pub(super) path: String,
}

impl Obj {
    pub(super) fn new(bus: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            bus: bus.into(),
            path: path.into(),
        }
    }

    /// Apps answer "none" with this path.
    pub(super) fn is_null(&self) -> bool {
        self.path == "/org/a11y/atspi/null"
    }
}

impl From<(String, OwnedObjectPath)> for Obj {
    fn from((bus, path): (String, OwnedObjectPath)) -> Self {
        Self::new(bus, path.as_str())
    }
}

/// What a failed call means for the person.
fn failed(call: &'static str, error: &zbus::Error) -> Error {
    use zbus::fdo::Error as Fdo;
    match error {
        zbus::Error::InputOutput(io) if io.kind() == std::io::ErrorKind::TimedOut => {
            Error::DesktopTimeout
        }
        zbus::Error::FDO(fdo) => match **fdo {
            Fdo::ServiceUnknown(_) | Fdo::NameHasNoOwner(_) | Fdo::NoReply(_) => {
                Error::DesktopWindowGone
            }
            Fdo::UnknownObject(_) => Error::DesktopElementGone,
            _ => Error::DesktopOs { call, code: 0 },
        },
        _ => Error::DesktopOs { call, code: 0 },
    }
}

/// Whether the accessibility setting of the desktop is known to be off. Chromium, Electron and
/// Qt apps describe their controls only with it on. A desktop that cannot be asked counts as on.
pub(super) fn setting_off() -> bool {
    let on = zbus::block_on(async {
        let session = Builder::session()
            .method_timeout(CALL_TIMEOUT)
            .build()
            .await
            .ok()?;
        let reply = session
            .call_method(
                Some("org.a11y.Bus"),
                "/org/a11y/bus",
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &("org.a11y.Status", "IsEnabled"),
            )
            .await
            .ok()?;
        let value = reply.body().deserialize::<OwnedVariant>().ok()?;
        bool::try_from(value).ok()
    });
    on == Some(false)
}

/// A connection to the accessibility bus.
pub(super) struct Bus {
    pub(super) conn: Connection,
}

impl Bus {
    pub(super) async fn open() -> Result<Self, Error> {
        const OFF: Error = Error::DesktopPermission(
            "The accessibility service of this desktop is not running. Install at-spi2-core and sign in again.",
        );
        let address = match std::env::var("AT_SPI_BUS_ADDRESS") {
            Ok(address) if !address.is_empty() => address,
            _ => {
                let session = Builder::session()
                    .method_timeout(Duration::from_secs(3))
                    .build()
                    .await
                    .map_err(|_| OFF)?;
                let reply = session
                    .call_method(
                        Some("org.a11y.Bus"),
                        "/org/a11y/bus",
                        Some("org.a11y.Bus"),
                        "GetAddress",
                        &(),
                    )
                    .await
                    .map_err(|_| OFF)?;
                reply.body().deserialize::<String>().map_err(|_| OFF)?
            }
        };
        let conn = Builder::address(address.as_str())
            .method_timeout(CALL_TIMEOUT)
            .build()
            .await
            .map_err(|_| OFF)?;
        Ok(Self { conn })
    }

    /// Calls a method of a control.
    pub(super) async fn call<B, R>(
        &self,
        on: &Obj,
        interface: &'static str,
        method: &'static str,
        body: &B,
    ) -> Result<R, Error>
    where
        B: Serialize + DynamicType,
        R: for<'d> DynamicDeserialize<'d>,
    {
        let reply = self
            .conn
            .call_method(
                Some(on.bus.as_str()),
                on.path.as_str(),
                Some(interface),
                method,
                body,
            )
            .await
            .map_err(|e| failed(method, &e))?;
        reply.body().deserialize().map_err(|e| failed(method, &e))
    }

    /// Reads a property of a control.
    pub(super) async fn get<T>(
        &self,
        on: &Obj,
        interface: &'static str,
        name: &'static str,
    ) -> Result<T, Error>
    where
        T: TryFrom<OwnedVariant>,
    {
        let value: OwnedVariant = self
            .call(
                on,
                "org.freedesktop.DBus.Properties",
                "Get",
                &(interface, name),
            )
            .await?;
        T::try_from(value).map_err(|_| Error::DesktopOs {
            call: name,
            code: 0,
        })
    }

    /// Writes a number property of a control.
    pub(super) async fn set(
        &self,
        on: &Obj,
        interface: &'static str,
        name: &'static str,
        value: f64,
    ) -> Result<(), Error> {
        self.call(
            on,
            "org.freedesktop.DBus.Properties",
            "Set",
            &(interface, name, Variant::from(value)),
        )
        .await
    }

    /// The controls directly inside one.
    pub(super) async fn children(&self, on: &Obj) -> Result<Vec<Obj>, Error> {
        let found: Vec<(String, OwnedObjectPath)> =
            self.call(on, ACCESSIBLE, "GetChildren", &()).await?;
        Ok(found
            .into_iter()
            .map(Obj::from)
            .filter(|o| !o.is_null())
            .collect())
    }

    /// The process behind a connection.
    pub(super) async fn pid(&self, bus: &str) -> Option<u32> {
        self.conn
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetConnectionUnixProcessID",
                &(bus,),
            )
            .await
            .ok()?
            .body()
            .deserialize::<u32>()
            .ok()
    }

    /// Every app that describes itself on the bus.
    pub(super) async fn apps(&self) -> Result<Vec<Obj>, Error> {
        self.children(&Obj::new(REGISTRY, "/org/a11y/atspi/accessible/root"))
            .await
    }
}
