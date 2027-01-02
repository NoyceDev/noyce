//! Notices that a window changed. Only a hint: a read never relies on having heard of a change,
//! because not every app tells.

use std::sync::Arc;
use std::thread::JoinHandle;

use futures_util::future::{Either, join_all, select};
use futures_util::stream::StreamExt as _;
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
/// One rule for all of them. With a rule each, the first fills up with what a new window says
/// about itself before anybody reads it, the connection stops reading to wait for room, and
/// the next rule then waits for the connection for good.
const RULE: &str = "type='signal',path_namespace='/org/a11y/atspi'";

/// Listens on a connection of its own until dropped, so a burst of events never delays a read.
/// The registry forgets what was asked for when the connection closes, and apps then stop
/// sending.
pub(super) struct Listener {
    conn: Connection,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    pub(super) fn start(shared: Arc<Shared>) -> Result<Self, Error> {
        let (conn, mut events) = zbus::block_on(async {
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
            let events = MessageStream::for_match_rule(RULE, &conn, None)
                .await
                .map_err(|_| Error::DesktopOs {
                    call: "AddMatch",
                    code: 0,
                })?;
            Ok::<_, Error>((conn, events))
        })?;
        let ends = conn.clone();
        let thread = std::thread::Builder::new()
            .name("noyce-desktop-events".into())
            .spawn(move || {
                zbus::block_on(async {
                    loop {
                        let closed = std::pin::pin!(ends.closed());
                        let Either::Left((Some(Ok(event)), _)) =
                            select(events.next(), closed).await
                        else {
                            break;
                        };
                        let header = event.header();
                        let told = header
                            .interface()
                            .is_some_and(|i| INTERFACES.contains(&i.as_str()));
                        if let Some(sender) = header.sender().filter(|_| told) {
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
