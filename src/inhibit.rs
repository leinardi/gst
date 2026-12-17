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

//! Suspend and idle inhibited while a run lives, also with the window hidden (ui.md 462;
//! architecture.md, "Desktop integration").
//!
//! Not `gtk::Application::inhibit`: GTK's portal backend calls `Inhibit` synchronously with no
//! bound on the wait, which a stalled portal would turn into a frozen window as the run starts, and
//! its Wayland path can return a cookie when the call underneath failed. The request goes to the
//! Inhibit portal through [`crate::portal`], from the run's start, and belongs to that run: a grant
//! that comes after the run ended is released at once, however late. On a host without the portal,
//! the same rules hold for `org.freedesktop.login1` and `org.freedesktop.ScreenSaver`.

use std::{
    cell::{Cell, RefCell},
    fmt,
    future::Future,
    pin::Pin,
    rc::Rc,
    time::Duration,
};

use gtk::glib::{self, clone};

use crate::{portal, run::RunToken};

/// How long a request may take before the ring records that the run is not inhibited yet; the
/// run goes on regardless.
pub(crate) const DIAGNOSTIC: Duration = Duration::from_secs(10);

/// A future of the main thread.
pub(crate) type LocalFuture<T> = Pin<Box<dyn Future<Output = T>>>;

/// Something that inhibits suspend and idle.
pub(crate) trait Inhibitor: fmt::Debug {
    /// Asks to inhibit suspend and idle for `reason`: the request is in flight at once.
    fn inhibit(&self, reason: &str) -> Rc<dyn Held>;
}

/// An inhibition asked for.
pub(crate) trait Held: fmt::Debug {
    /// Whether it was acquired, once that is known.
    fn acquired(&self) -> LocalFuture<bool>;

    /// Releases it, now or as soon as it exists: one granted after this is released at once.
    fn release(&self);
}

/// The inhibition of the application's runs.
#[derive(Debug)]
pub(crate) struct Inhibition {
    inhibitor: Rc<dyn Inhibitor>,
    /// The run that holds one, and what it holds.
    current: RefCell<Option<(RunToken, Rc<dyn Held>)>>,
    /// How long before the diagnostic.
    diagnostic: Duration,
}

impl Inhibition {
    /// The inhibition through `inhibitor`.
    pub(crate) fn new(inhibitor: Rc<dyn Inhibitor>) -> Self {
        Self::with_diagnostic(inhibitor, DIAGNOSTIC)
    }

    /// The same with the diagnostic after `diagnostic`, for the tests.
    pub(crate) fn with_diagnostic(inhibitor: Rc<dyn Inhibitor>, diagnostic: Duration) -> Self {
        Self {
            inhibitor,
            current: RefCell::new(None),
            diagnostic,
        }
    }

    /// The run `token` starts: suspend and idle are inhibited for it, released when it ends.
    pub(crate) fn run_starting(&self, token: RunToken, reason: &str) {
        self.run_over();
        let held = self.inhibitor.inhibit(reason);
        self.current.replace(Some((token, Rc::clone(&held))));
        let diagnostic = self.diagnostic;
        glib::spawn_future_local(async move {
            let acquired = held.acquired();
            let late = futures_lite::future::or(
                async {
                    acquired.await;
                    false
                },
                async {
                    glib::timeout_future(diagnostic).await;
                    true
                },
            )
            .await;
            if late {
                tracing::warn!(
                    "Suspend and idle are not inhibited yet, {} s into run {token}; the run goes on",
                    diagnostic.as_secs()
                );
            }
        });
    }

    /// The run ended, or its start was refused: what it holds is released, now or once granted.
    pub(crate) fn run_over(&self) {
        if let Some((token, held)) = self.current.take() {
            tracing::debug!("Releasing the inhibition of run {token}");
            held.release();
        }
    }
}

/// The inhibitor of the session: the Inhibit portal, or the host's own services where there is no
/// portal.
#[derive(Debug)]
pub(crate) struct Session {
    /// The application's one connection to the portal.
    portal: portal::Connector,
    /// The system bus, for login1, connected on first use.
    system: Rc<RefCell<Option<zbus::Connection>>>,
}

impl Session {
    /// The inhibitor that asks through `portal`.
    pub(crate) fn new(portal: portal::Connector) -> Self {
        Self {
            portal,
            system: Rc::default(),
        }
    }

    /// The inhibitor that asks through `portal`, with login1 on `system`, for the tests.
    #[cfg(test)]
    pub(crate) fn on(portal: portal::Connector, system: zbus::Connection) -> Self {
        Self {
            portal,
            system: Rc::new(RefCell::new(Some(system))),
        }
    }
}

impl Inhibitor for Session {
    fn inhibit(&self, reason: &str) -> Rc<dyn Held> {
        let held = Rc::new(SessionHeld::default());
        let portal = self.portal.clone();
        let system = Rc::clone(&self.system);
        let reason = reason.to_owned();
        glib::spawn_future_local(clone!(
            #[strong]
            held,
            async move { held.acquire(&portal, &system, &reason).await }
        ));
        held
    }
}

/// The system bus, connected once.
async fn system_bus(system: &RefCell<Option<zbus::Connection>>) -> Option<zbus::Connection> {
    let connected = system.borrow().clone();
    if connected.is_some() {
        return connected;
    }
    let connected = zbus::Connection::system()
        .await
        .inspect_err(|error| tracing::warn!(%error, "No system bus: sleep is not inhibited"))
        .ok();
    system.replace(connected.clone());
    connected
}

/// What a session inhibition holds.
struct SessionHeld {
    released: Cell<bool>,
    /// The portal's request.
    request: RefCell<Option<portal::Request>>,
    /// The host's: login1's file descriptor and the screen saver's cookie, with the session
    /// connection that releases the cookie.
    host: RefCell<Option<(Host, zbus::Connection)>>,
    /// Whether it was acquired, once known; shared with the futures that wait for it.
    acquired: Rc<Cell<Option<bool>>>,
    known: async_channel::Sender<bool>,
    answer: async_channel::Receiver<bool>,
}

impl fmt::Debug for SessionHeld {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionHeld")
            .field("released", &self.released.get())
            .field("acquired", &self.acquired.get())
            .finish_non_exhaustive()
    }
}

impl Default for SessionHeld {
    fn default() -> Self {
        let (known, answer) = async_channel::bounded(1);
        Self {
            released: Cell::new(false),
            request: RefCell::new(None),
            host: RefCell::new(None),
            acquired: Rc::default(),
            known,
            answer,
        }
    }
}

impl SessionHeld {
    fn settle(&self, acquired: bool) {
        self.acquired.set(Some(acquired));
        self.known.close();
    }

    async fn acquire(
        &self,
        portal: &portal::Connector,
        system: &RefCell<Option<zbus::Connection>>,
        reason: &str,
    ) {
        let Some(connected) = portal.portal().await else {
            tracing::warn!("No session bus: suspend and idle are not inhibited");
            self.settle(false);
            return;
        };
        if self.released.get() {
            self.settle(false);
            return;
        }
        let request = connected.inhibit(reason);
        self.request.replace(Some(request.clone()));
        match request.answer().await {
            portal::Answer::Granted => self.settle(true),
            portal::Answer::Unsupported => {
                tracing::info!("No Inhibit portal: inhibiting through the host's services");
                let system = system_bus(system).await;
                let host = Host::acquire(system.as_ref(), connected.connection(), reason).await;
                let acquired = host.holds();
                if self.released.get() {
                    // Granted after the run ended: released at once.
                    host.release(connected.connection()).await;
                } else {
                    self.host
                        .replace(Some((host, connected.connection().clone())));
                }
                self.settle(acquired);
            }
            portal::Answer::Withdrawn => self.settle(false),
            portal::Answer::Refused | portal::Answer::Failed => {
                tracing::warn!("The Inhibit portal refused: suspend and idle are not inhibited");
                self.settle(false);
            }
        }
    }
}

impl Held for SessionHeld {
    fn acquired(&self) -> LocalFuture<bool> {
        let acquired = Rc::clone(&self.acquired);
        let answer = self.answer.clone();
        Box::pin(async move {
            if acquired.get().is_none() {
                // Only the channel's closing ends the wait: nothing is ever sent.
                answer.recv().await.ok();
            }
            acquired.get().unwrap_or(false)
        })
    }

    fn release(&self) {
        self.released.set(true);
        if let Some(request) = self.request.borrow().as_ref() {
            request.cancel();
        }
        if let Some((host, connection)) = self.host.take() {
            glib::spawn_future_local(async move { host.release(&connection).await });
        }
    }
}

/// What the host's services hold: login1's inhibitor lock and the screen saver's cookie.
#[derive(Debug, Default)]
struct Host {
    lock: Option<zbus::zvariant::OwnedFd>,
    cookie: Option<u32>,
}

impl Host {
    /// Asks login1 on `system` for a lock of sleep and idle, and the screen saver on `session` for
    /// its inhibition.
    async fn acquire(
        system: Option<&zbus::Connection>,
        session: &zbus::Connection,
        reason: &str,
    ) -> Self {
        let lock = match system {
            Some(system) => system
                .call_method(
                    Some("org.freedesktop.login1"),
                    "/org/freedesktop/login1",
                    Some("org.freedesktop.login1.Manager"),
                    "Inhibit",
                    &("sleep:idle", "Cautes", reason, "block"),
                )
                .await
                .and_then(|reply| reply.body().deserialize::<zbus::zvariant::OwnedFd>())
                .inspect_err(|error| tracing::warn!(%error, "login1 does not inhibit sleep"))
                .ok(),
            None => None,
        };
        let cookie = session
            .call_method(
                Some("org.freedesktop.ScreenSaver"),
                "/org/freedesktop/ScreenSaver",
                Some("org.freedesktop.ScreenSaver"),
                "Inhibit",
                &("Cautes", reason),
            )
            .await
            .and_then(|reply| reply.body().deserialize::<u32>())
            .inspect_err(|error| tracing::warn!(%error, "The screen saver is not inhibited"))
            .ok();
        Self { lock, cookie }
    }

    const fn holds(&self) -> bool {
        self.lock.is_some() || self.cookie.is_some()
    }

    /// Releases both: the lock by closing its descriptor, the cookie by `UnInhibit`.
    async fn release(self, session: &zbus::Connection) {
        drop(self.lock);
        if let Some(cookie) = self.cookie
            && let Err(error) = session
                .call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "UnInhibit",
                    &(cookie,),
                )
                .await
        {
            tracing::warn!(%error, "The screen saver's inhibition could not be released");
        }
    }
}

/// An inhibitor that holds nothing: the demo, whose runs are scripts on a private bus.
#[derive(Debug, Default)]
pub(crate) struct Nothing;

#[derive(Debug)]
struct NothingHeld;

impl Held for NothingHeld {
    fn acquired(&self) -> LocalFuture<bool> {
        Box::pin(async { false })
    }

    fn release(&self) {}
}

impl Inhibitor for Nothing {
    fn inhibit(&self, _reason: &str) -> Rc<dyn Held> {
        Rc::new(NothingHeld)
    }
}

#[cfg(test)]
mod tests;
