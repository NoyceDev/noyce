//! Notices that a window changed. Only a hint: a read never relies on having heard of a change,
//! because not every app tells.

use std::sync::Arc;
use std::thread::JoinHandle;

use futures_util::future::{Either, join_all, select};
use futures_util::stream::{StreamExt as _, select_all};
use zbus::{Connection, MessageStream};

use super::Shared;
use super::bus::{Bus, REGISTRY};
use crate::Error;

/// What apps are asked to tell about.
const EVENTS: &[&str] = &[
    "object:state-changed",
    "object:children-changed",
    "object:property-change",
    "object:selection-changed",
    "object:text-changed",
    "window:create",
    "window:destroy",
    "window:activate",
    "window:deactivate",
];
const INTERFACES: &[&str] = &[
    "org.a11y.atspi.Event.Object",
    "org.a11y.atspi.Event.Window",
    "org.a11y.atspi.Event.Focus",
];

/// Listens on a connection of its own until dropped, so a burst of events never delays a read.
/// The registry forgets what was asked for when the connection closes, and apps then stop
/// sending.
pub(super) struct Listener {
    conn: Connection,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    pub(super) fn start(shared: Arc<Shared>) -> Result<Self, Error> {
        let (conn, streams) = zbus::block_on(async {
            let conn = Bus::open().await?.conn;
            let asked = EVENTS.iter().map(|event| async {
                conn.call_method(
                    Some(REGISTRY),
                    "/org/a11y/atspi/registry",
                    Some("org.a11y.atspi.Registry"),
                    "RegisterEvent",
                    &(*event, Vec::<String>::new()),
                )
                .await
            });
            for answer in join_all(asked).await {
                answer.map_err(|_| Error::DesktopOs {
                    call: "RegisterEvent",
                    code: 0,
                })?;
            }
            let mut streams = Vec::new();
            for interface in INTERFACES {
                let rule = format!("type='signal',interface='{interface}'");
                let stream = MessageStream::for_match_rule(rule.as_str(), &conn, None)
                    .await
                    .map_err(|_| Error::DesktopOs {
                        call: "AddMatch",
                        code: 0,
                    })?;
                streams.push(stream);
            }
            Ok::<_, Error>((conn, streams))
        })?;
        let ends = conn.clone();
        let thread = std::thread::Builder::new()
            .name("noyce-desktop-events".into())
            .spawn(move || {
                zbus::block_on(async {
                    let mut events = select_all(streams);
                    loop {
                        let closed = std::pin::pin!(ends.closed());
                        let Either::Left((Some(Ok(event)), _)) =
                            select(events.next(), closed).await
                        else {
                            break;
                        };
                        if let Some(sender) = event.header().sender() {
                            shared.bump_app(sender.as_str());
                        }
                    }
                });
            })
            .map_err(Error::Io)?;
        Ok(Self {
            conn,
            thread: Some(thread),
        })
    }

    /// Whether it still hears anything: the bus may have ended.
    pub(super) fn alive(&self) -> bool {
        !self.conn.is_closed()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = zbus::block_on(self.conn.clone().close());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
