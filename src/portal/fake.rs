// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! A fake portal served on a peer-to-peer connection over a socket pair, so no session bus is
//! needed. It replies with the expected path and withholds the `Response` signal unless a test
//! sends it; it exports a request object only when it replies, so an earlier `Close` fails with
//! `UnknownObject`.

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

use futures_lite::future;
use gtk::glib;
use zbus::{fdo, zvariant};

use super::{Call, DESKTOP, Portal, REQUEST, SUSPEND_AND_IDLE};

/// The sender the tests' requests carry in their paths.
pub(crate) const SENDER: &str = "test";
/// A deadline short enough for a test.
pub(crate) const DEADLINE: Duration = Duration::from_millis(200);

/// What the fake does and saw.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// Holds the method reply until the test sends on it.
    pub(crate) gate: Option<async_channel::Receiver<()>>,
    /// Returns a path other than the precomputed one.
    pub(crate) other_path: bool,
    /// Answers each background request at once with this code (and the right for 0).
    pub(crate) respond: Option<u32>,
    /// Refuses `Close` on an exported request until its `Response` was sent.
    pub(crate) close_after_response: bool,
    /// Requests received and not ended (closed, or answered for good).
    pub(crate) live: BTreeSet<String>,
    /// The most requests live at once.
    pub(crate) most_live: usize,
    /// Requests whose `Response` was sent.
    pub(crate) responded: BTreeSet<String>,
    /// Every `Close` that reached an exported request, with whether it was accepted.
    pub(crate) closes: Vec<(String, bool)>,
    /// Method calls received.
    pub(crate) calls: usize,
}

pub(crate) type Shared = Arc<Mutex<State>>;

pub(crate) fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state.lock().expect("the fake's state")
}

/// The path of the request `options` names.
fn path_of(options: &HashMap<String, zvariant::OwnedValue>) -> String {
    let token = options
        .get("handle_token")
        .and_then(|token| <&str>::try_from(token).ok())
        .unwrap_or_default();
    format!("{DESKTOP}/request/{SENDER}/{token}")
}

/// A method call: recorded, held at the gate, then the request exported and its path returned.
async fn received(
    state: &Shared,
    server: &zbus::ObjectServer,
    connection: &zbus::Connection,
    options: &HashMap<String, zvariant::OwnedValue>,
    call: Call,
) -> fdo::Result<zvariant::OwnedObjectPath> {
    let precomputed = path_of(options);
    let gate = {
        let mut state = lock(state);
        state.calls += 1;
        let path = if state.other_path {
            format!("{precomputed}_other")
        } else {
            precomputed
        };
        state.live.insert(path);
        state.most_live = state.most_live.max(state.live.len());
        state.gate.clone()
    };
    if let Some(gate) = gate {
        gate.recv().await.ok();
    }
    let (path, respond) = {
        let state = lock(state);
        let path = state.live.last().cloned().unwrap_or_default();
        (path, state.respond.filter(|_| call == Call::Background))
    };
    server
        .at(
            path.as_str(),
            FakeRequest {
                state: Arc::clone(state),
                path: path.clone(),
            },
        )
        .await?;
    if let Some(code) = respond {
        respond_on(state, connection, &path, code).await;
    }
    zvariant::OwnedObjectPath::try_from(path).map_err(|error| fdo::Error::Failed(error.to_string()))
}

/// Sends `code` as the `Response` of `path`; a failure, or a background answer, ends it.
async fn respond_on(state: &Shared, connection: &zbus::Connection, path: &str, code: u32) {
    let mut results: HashMap<&str, zvariant::Value<'_>> = HashMap::new();
    results.insert("background", (code == 0).into());
    {
        let mut state = lock(state);
        state.responded.insert(path.to_owned());
    }
    connection
        .emit_signal(None::<&str>, path, REQUEST, "Response", &(code, results))
        .await
        .expect("the fake sends a response");
}

pub(crate) struct FakeBackground(pub(crate) Shared);

#[zbus::interface(name = "org.freedesktop.portal.Background")]
impl FakeBackground {
    async fn request_background(
        &self,
        #[zbus(object_server)] server: &zbus::ObjectServer,
        #[zbus(connection)] connection: &zbus::Connection,
        parent_window: String,
        options: HashMap<String, zvariant::OwnedValue>,
    ) -> fdo::Result<zvariant::OwnedObjectPath> {
        assert_eq!(parent_window, "", "Cautes names no window");
        assert_eq!(
            options
                .get("autostart")
                .and_then(|autostart| bool::try_from(autostart).ok()),
            Some(false),
            "Cautes never asks to autostart"
        );
        let path = received(&self.0, server, connection, &options, Call::Background).await?;
        // A background answer ends the request.
        if lock(&self.0).responded.contains(path.as_str()) {
            lock(&self.0).live.remove(path.as_str());
        }
        Ok(path)
    }
}

pub(crate) struct FakeInhibit(pub(crate) Shared);

#[zbus::interface(name = "org.freedesktop.portal.Inhibit")]
impl FakeInhibit {
    async fn inhibit(
        &self,
        #[zbus(object_server)] server: &zbus::ObjectServer,
        #[zbus(connection)] connection: &zbus::Connection,
        window: String,
        flags: u32,
        options: HashMap<String, zvariant::OwnedValue>,
    ) -> fdo::Result<zvariant::OwnedObjectPath> {
        assert_eq!(window, "", "Cautes names no window");
        assert_eq!(flags, SUSPEND_AND_IDLE, "suspend and idle");
        received(&self.0, server, connection, &options, Call::Inhibit).await
    }
}

struct FakeRequest {
    state: Shared,
    path: String,
}

#[zbus::interface(name = "org.freedesktop.portal.Request")]
impl FakeRequest {
    fn close(&self) -> fdo::Result<()> {
        let mut state = lock(&self.state);
        let accepted = !state.close_after_response || state.responded.contains(&self.path);
        state.closes.push((self.path.clone(), accepted));
        if !accepted {
            return Err(fdo::Error::UnknownObject(self.path.clone()));
        }
        state.live.remove(&self.path);
        Ok(())
    }
}

/// The fake's side, for the test to drive and read.
pub(crate) struct Fake {
    pub(crate) state: Shared,
    pub(crate) connection: zbus::Connection,
}

impl Fake {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Holds every method reply until the returned sender sends.
    pub(crate) fn hold_replies(&self) -> async_channel::Sender<()> {
        let (sender, receiver) = async_channel::unbounded();
        self.state().gate = Some(receiver);
        sender
    }

    pub(crate) async fn respond(&self, path: &str, code: u32) {
        respond_on(&self.state, &self.connection, path, code).await;
        if code != 0 {
            self.state().live.remove(path);
        }
    }

    /// Whether a `Close` on `path` was accepted.
    pub(crate) fn closed(&self, path: &str) -> bool {
        self.state()
            .closes
            .iter()
            .any(|(closed, accepted)| closed == path && *accepted)
    }
}

/// The interfaces the fake serves.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Serve {
    /// `org.freedesktop.portal.Background`.
    pub(crate) background: bool,
    /// `org.freedesktop.portal.Inhibit`.
    pub(crate) inhibit: bool,
}

/// Both interfaces.
pub(crate) const BOTH: Serve = Serve {
    background: true,
    inhibit: true,
};

/// Runs `test` on a main context of its own, with a portal on a fake that serves `background`
/// or not.
pub(crate) fn with_fake<F: Future<Output = ()>>(
    serve: Serve,
    test: impl FnOnce(Portal, Fake) -> F,
) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                let (portal, fake) = connect(serve).await;
                test(portal, fake).await;
            });
        })
        .expect("the context is the thread's");
}

pub(crate) async fn connect(serve: Serve) -> (Portal, Fake) {
    connect_with(serve, |builder| builder).await
}

/// The same with more for the fake's end to serve, added by `extra` before it connects.
pub(crate) async fn connect_with(
    serve: Serve,
    extra: impl FnOnce(zbus::connection::Builder<'static>) -> zbus::connection::Builder<'static>,
) -> (Portal, Fake) {
    let state = Shared::default();
    let (server, client) = pair(|mut builder| {
        if serve.inhibit {
            builder = builder
                .serve_at(DESKTOP, FakeInhibit(Arc::clone(&state)))
                .expect("the inhibit interface");
        }
        if serve.background {
            builder = builder
                .serve_at(DESKTOP, FakeBackground(Arc::clone(&state)))
                .expect("the background interface");
        }
        extra(builder)
    })
    .await;
    let fake = Fake {
        state,
        connection: server,
    };
    (Portal::on(client, SENDER.to_owned(), None), fake)
}

/// Two ends of a peer-to-peer connection over a socket pair, the server's serving what `serve`
/// adds before it connects: the server's end, then the client's.
pub(crate) async fn pair(
    serve: impl FnOnce(zbus::connection::Builder<'static>) -> zbus::connection::Builder<'static>,
) -> (zbus::Connection, zbus::Connection) {
    let (left, right) = UnixStream::pair().expect("a socket pair");
    let server = serve(
        zbus::connection::Builder::async_io_unix_stream(right)
            .server(zbus::Guid::generate())
            .expect("a server")
            .p2p(),
    )
    .build();
    let client = zbus::connection::Builder::async_io_unix_stream(left)
        .p2p()
        .build();
    let (server, client) = future::zip(server, client).await;
    (
        server.expect("the fake connects"),
        client.expect("Cautes connects"),
    )
}

/// Waits until `done`, failing after five seconds.
pub(crate) async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        glib::timeout_future(Duration::from_millis(10)).await;
    }
    panic!("{what} not within 5 s");
}
