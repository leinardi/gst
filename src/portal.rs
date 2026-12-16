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

//! The two calls Cautes makes to the desktop portal, `RequestBackground` and `Inhibit`, by the
//! portal's request protocol on one `zbus` connection (architecture.md, "Desktop integration").
//!
//! The request's path is computed before the call from the sender's unique name and a fresh
//! `handle_token`, and its `Response` signal is subscribed to before the method is called, so the
//! path is known while a prompt is still open and `org.freedesktop.portal.Request.Close` can be
//! called on it at any time. A path the call returns that differs is used and subscribed instead,
//! as the specification allows.
//!
//! Each request is a task that always finishes: it awaits its method reply whatever the deadline,
//! since dropping a call does not cancel it. A cancellation is a state, not a call: the portal
//! exports the request object only once its backend has answered, so an early `Close` can fail and
//! the method still return a path with an inhibitor in force. A cancellation therefore stays
//! pending until a `Close` succeeds, retried a second apart while Cautes runs, or the request is
//! known to have ended.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fmt,
    future::Future,
    pin::Pin,
    rc::Rc,
    time::Duration,
};

use futures_lite::{StreamExt as _, future};
use gtk::glib;
use zbus::{Connection, DBusError as _, MatchRule, MessageStream, message, zvariant};

/// The portal's bus name.
const DESTINATION: &str = "org.freedesktop.portal.Desktop";
/// The portal's object.
const DESKTOP: &str = "/org/freedesktop/portal/desktop";
/// The interface of a request object.
const REQUEST: &str = "org.freedesktop.portal.Request";
/// Cautes's deadline for a background request: a prompt still open then is withdrawn (Request.Close).
pub(crate) const BACKGROUND_DEADLINE: Duration = Duration::from_secs(120);
/// How long a pending cancellation waits before it tries `Close` again.
const CLOSE_RETRY: Duration = Duration::from_secs(1);
/// How many failed `Close`s, a second apart, make a pending cancellation worth a diagnostic.
const CLOSE_DIAGNOSTIC: u32 = 10;
/// The `Inhibit` flags of suspending (4) and of the session going idle (8).
const SUSPEND_AND_IDLE: u32 = 4 | 8;

/// Which call a request makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Call {
    /// `org.freedesktop.portal.Background.RequestBackground`, without autostart.
    Background,
    /// `org.freedesktop.portal.Inhibit.Inhibit` of suspend and idle.
    Inhibit,
}

impl Call {
    const fn interface(self) -> &'static str {
        match self {
            Self::Background => "org.freedesktop.portal.Background",
            Self::Inhibit => "org.freedesktop.portal.Inhibit",
        }
    }

    const fn method(self) -> &'static str {
        match self {
            Self::Background => "RequestBackground",
            Self::Inhibit => "Inhibit",
        }
    }

    /// Whether a `Response` with `code` ends the request. A background request ends with any
    /// response; an inhibition only with a failure (1 or 2): a success means the inhibitor is held
    /// until the request is closed.
    const fn ended_by(self, code: u32) -> bool {
        match self {
            Self::Background => true,
            Self::Inhibit => code != 0,
        }
    }
}

/// What a request came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The right was granted, or the inhibitor acquired.
    Granted,
    /// The user cancelled, or the right was refused.
    Refused,
    /// An error, or Cautes's deadline.
    Failed,
    /// The portal is not there, or has no such interface.
    Unsupported,
    /// Cautes withdrew the request before any answer: nothing was answered.
    Withdrawn,
}

/// A connection to the portal.
#[derive(Clone)]
pub(crate) struct Portal {
    connection: Connection,
    /// The sender's unique name as request paths carry it: without the colon, dots as
    /// underscores.
    sender: String,
    /// The bus name the calls go to; none on a peer-to-peer connection.
    destination: Option<&'static str>,
    /// The last `handle_token` drawn.
    tokens: Rc<Cell<u64>>,
}

impl fmt::Debug for Portal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Portal")
            .field("sender", &self.sender)
            .finish_non_exhaustive()
    }
}

impl Portal {
    /// The portal on the session bus.
    ///
    /// # Errors
    ///
    /// When the session bus cannot be reached.
    pub(crate) async fn session() -> zbus::Result<Self> {
        let connection = Connection::session().await?;
        let sender = connection
            .unique_name()
            .map(|name| sender_part(name.as_str()))
            .unwrap_or_default();
        Ok(Self::on(connection, sender, Some(DESTINATION)))
    }

    /// The portal reached over `connection` as `sender`, calls going to `destination`.
    pub(crate) fn on(
        connection: Connection,
        sender: String,
        destination: Option<&'static str>,
    ) -> Self {
        Self {
            connection,
            sender,
            destination,
            tokens: Rc::default(),
        }
    }

    /// The connection, for the calls Cautes makes outside the portal.
    pub(crate) const fn connection(&self) -> &Connection {
        &self.connection
    }

    /// Asks for the right to run in the background, with `reason` shown in a prompt; a prompt
    /// still open after `deadline` is withdrawn and the request fails. It is sent only once
    /// `after`, the request before it, is over, so at most one prompt is ever open.
    pub(crate) fn request_background(
        &self,
        reason: &str,
        deadline: Duration,
        after: Option<&Request>,
    ) -> Request {
        self.send(Call::Background, reason, Some(deadline), after)
    }

    /// Asks to inhibit suspend and idle, for `reason`, until the request is cancelled.
    pub(crate) fn inhibit(&self, reason: &str) -> Request {
        self.send(Call::Inhibit, reason, None, None)
    }

    /// Sends `call` as a request of its own, its task spawned on the main context.
    fn send(
        &self,
        call: Call,
        reason: &str,
        deadline: Option<Duration>,
        after: Option<&Request>,
    ) -> Request {
        let token = self.tokens.get() + 1;
        self.tokens.set(token);
        let handle_token = format!("cautes{token}");
        let path = format!(
            "{DESKTOP}/request/{}/{handle_token}",
            if self.sender.is_empty() {
                "_"
            } else {
                &self.sender
            }
        );
        let request = Request(Rc::new(Shared::new(path)));
        let portal = self.clone();
        let shared = Rc::clone(&request.0);
        let reason = reason.to_owned();
        let after = after.cloned();
        glib::spawn_future_local(async move {
            if let Some(after) = after {
                after.finished().await;
                // Withdrawn while it waited: never sent, so no prompt.
                if shared.cancelling.get() {
                    shared.finish();
                    return;
                }
            }
            portal
                .drive(call, &handle_token, &reason, deadline, &shared)
                .await;
            shared.finish();
        });
        request
    }

    /// Calls `Request.Close` on `path`.
    async fn close(&self, path: &str) -> zbus::Result<()> {
        self.connection
            .call_method(self.destination, path, Some(REQUEST), "Close", &())
            .await
            .map(drop)
    }

    /// The `Response` signals on `path`.
    async fn responses(&self, path: &str) -> zbus::Result<MessageStream> {
        let rule = MatchRule::builder()
            .msg_type(message::Type::Signal)
            .interface(REQUEST)?
            .member("Response")?
            .path(path.to_owned())?
            .build();
        MessageStream::for_match_rule(rule, &self.connection, Some(8)).await
    }

    /// The request's life: its method reply, its response, its deadline and its cancellation.
    async fn drive(
        &self,
        call: Call,
        handle_token: &str,
        reason: &str,
        deadline: Option<Duration>,
        shared: &Shared,
    ) {
        let path = shared.path();
        let responses = match self.responses(&path).await {
            Ok(responses) => responses,
            Err(error) => {
                tracing::warn!(%error, "The portal's responses cannot be followed");
                shared.answer(Answer::Failed);
                return;
            }
        };
        let mut deadline = deadline.map(glib::timeout_future);
        let reply = self
            .call(call, handle_token, reason, &mut deadline, shared)
            .await;
        let Some((path, responses)) = self.returned(call, reply, responses, shared).await else {
            return;
        };
        self.follow(call, &path, responses, &mut deadline, shared)
            .await;
    }

    /// Makes the call and awaits its reply whatever happens: a cancellation, or the deadline,
    /// tries `Close` once meanwhile, which may fail before the portal exported the request.
    async fn call(
        &self,
        call: Call,
        handle_token: &str,
        reason: &str,
        deadline: &mut Deadline,
        shared: &Shared,
    ) -> zbus::Result<zbus::Message> {
        let path = shared.path();
        let mut options: HashMap<&str, zvariant::Value<'_>> = HashMap::new();
        options.insert("handle_token", handle_token.into());
        options.insert("reason", reason.into());
        if call == Call::Background {
            options.insert("autostart", false.into());
        }
        let background_body = ("", &options);
        let inhibit_body = ("", SUSPEND_AND_IDLE, &options);
        let mut reply: Pin<Box<dyn Future<Output = zbus::Result<zbus::Message>> + '_>> = match call
        {
            Call::Background => Box::pin(self.connection.call_method(
                self.destination,
                DESKTOP,
                Some(call.interface()),
                call.method(),
                &background_body,
            )),
            Call::Inhibit => Box::pin(self.connection.call_method(
                self.destination,
                DESKTOP,
                Some(call.interface()),
                call.method(),
                &inhibit_body,
            )),
        };
        loop {
            let event = future::or(
                future::or(async { Event::Reply(reply.as_mut().await) }, async {
                    shared.woken().await
                }),
                async { fired(deadline).await },
            )
            .await;
            match event {
                Event::Reply(reply) => return reply,
                Event::Woken => {}
                Event::Deadline => {
                    *deadline = None;
                    tracing::warn!("The portal did not answer by Cautes's deadline");
                    shared.answer(Answer::Failed);
                    shared.cancelling.set(true);
                }
                Event::Response(_) | Event::Ended | Event::Tick => continue,
            }
            if let Err(error) = self.close(&path).await {
                tracing::debug!(%error, "An early Close of a portal request failed");
            }
        }
    }

    /// What the method returned: the request's path, followed anew when it differs from the one
    /// computed before; none when the call failed, which ends the request.
    async fn returned(
        &self,
        call: Call,
        reply: zbus::Result<zbus::Message>,
        responses: MessageStream,
        shared: &Shared,
    ) -> Option<(String, MessageStream)> {
        let path = shared.path();
        match reply.and_then(|reply| reply.body().deserialize::<zvariant::OwnedObjectPath>()) {
            Ok(returned) if returned.as_str() == path => Some((path, responses)),
            Ok(returned) => {
                tracing::debug!(%returned, "The portal returned another request path");
                let path = returned.as_str().to_owned();
                shared.path.replace(path.clone());
                match self.responses(&path).await {
                    Ok(stream) => Some((path, stream)),
                    Err(error) => {
                        tracing::warn!(%error, "The portal's responses cannot be followed");
                        Some((path, responses))
                    }
                }
            }
            Err(error) => {
                let unsupported = is_unsupported(&error);
                if unsupported {
                    tracing::info!(%error, "The portal does not offer {}", call.interface());
                } else {
                    tracing::warn!(%error, "A portal request failed");
                }
                shared.answer(if unsupported {
                    Answer::Unsupported
                } else {
                    Answer::Failed
                });
                None
            }
        }
    }

    /// Follows the request until it ends or is closed.
    async fn follow(
        &self,
        call: Call,
        path: &str,
        mut responses: MessageStream,
        deadline: &mut Deadline,
        shared: &Shared,
    ) {
        loop {
            if shared.cancelling.get() {
                self.close_until_done(call, path, &mut responses, shared)
                    .await;
                return;
            }
            let event = future::or(
                future::or(async { response(responses.next().await) }, async {
                    shared.woken().await
                }),
                async { fired(deadline).await },
            )
            .await;
            match event {
                Event::Response((code, results)) => {
                    shared.answer(answer_of(call, code, &results));
                    if call.ended_by(code) {
                        return;
                    }
                }
                Event::Deadline => {
                    *deadline = None;
                    tracing::warn!("The portal's prompt got no answer by Cautes's deadline");
                    shared.answer(Answer::Failed);
                    shared.cancelling.set(true);
                }
                Event::Ended => {
                    shared.answer(Answer::Failed);
                    return;
                }
                Event::Reply(_) | Event::Woken | Event::Tick => {}
            }
        }
    }

    /// A pending cancellation: `Close` a second apart until it succeeds, or a response ends the
    /// request. A late success of an inhibition only makes the `Close` necessary.
    async fn close_until_done(
        &self,
        call: Call,
        path: &str,
        responses: &mut MessageStream,
        shared: &Shared,
    ) {
        let mut failed_closes = 0;
        loop {
            match self.close(path).await {
                Ok(()) => return,
                Err(error) => {
                    failed_closes += 1;
                    if failed_closes == CLOSE_DIAGNOSTIC {
                        tracing::warn!(%error, %path, "A portal request could not be closed yet; still trying");
                    }
                }
            }
            let event = future::or(async { response(responses.next().await) }, async {
                glib::timeout_future(CLOSE_RETRY).await;
                Event::Tick
            })
            .await;
            match event {
                Event::Response((code, results)) => {
                    if call.ended_by(code) {
                        shared.answer(answer_of(call, code, &results));
                        return;
                    }
                    shared.answer(Answer::Granted);
                }
                Event::Ended => {
                    // The connection is gone: so is every request of this sender.
                    shared.answer(Answer::Failed);
                    return;
                }
                Event::Reply(_) | Event::Woken | Event::Deadline | Event::Tick => {}
            }
        }
    }
}

/// Cautes's deadline of a request, until it passes.
type Deadline = Option<Pin<Box<dyn Future<Output = ()> + Send + 'static>>>;

/// What a request's task waits for.
enum Event {
    /// The method returned.
    Reply(zbus::Result<zbus::Message>),
    /// A `Response`: its code and results.
    Response((u32, HashMap<String, zvariant::OwnedValue>)),
    /// The responses ended: the connection is gone.
    Ended,
    /// The request was asked to stop.
    Woken,
    /// Cautes's deadline passed.
    Deadline,
    /// The pause between two `Close`s.
    Tick,
}

/// The event of the next message of a response stream.
fn response(message: Option<zbus::Result<zbus::Message>>) -> Event {
    let Some(message) = message else {
        return Event::Ended;
    };
    match message.and_then(|message| message.body().deserialize()) {
        Ok(response) => Event::Response(response),
        Err(error) => {
            tracing::warn!(%error, "A portal response could not be read");
            // An unreadable response is a failure: the request ended with something.
            Event::Response((2, HashMap::new()))
        }
    }
}

/// The deadline's event once it passes; never without one.
async fn fired(deadline: &mut Deadline) -> Event {
    match deadline {
        Some(timer) => {
            timer.as_mut().await;
            Event::Deadline
        }
        None => future::pending().await,
    }
}

/// The answer of a `Response` with `code` and `results` to `call`.
fn answer_of(call: Call, code: u32, results: &HashMap<String, zvariant::OwnedValue>) -> Answer {
    match (code, call) {
        (0, Call::Inhibit) => Answer::Granted,
        (0, Call::Background) => {
            let granted = results
                .get("background")
                .and_then(|value| bool::try_from(value).ok())
                .unwrap_or(false);
            if granted {
                Answer::Granted
            } else {
                Answer::Refused
            }
        }
        (1, _) => Answer::Refused,
        _ => Answer::Failed,
    }
}

/// Whether `error` says the portal, or the interface, is not there.
fn is_unsupported(error: &zbus::Error) -> bool {
    const UNSUPPORTED: [&str; 4] = [
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.DBus.Error.UnknownInterface",
        "org.freedesktop.DBus.Error.UnknownMethod",
        "org.freedesktop.DBus.Error.NameHasNoOwner",
    ];
    let name = if let zbus::Error::MethodError(name, _, _) = error {
        name.as_str().to_owned()
    } else if let zbus::Error::FDO(error) = error {
        error.name().as_str().to_owned()
    } else {
        return false;
    };
    UNSUPPORTED.contains(&name.as_str())
}

/// A unique bus name as request paths carry it: `:1.234` is `1_234`.
fn sender_part(unique_name: &str) -> String {
    unique_name.trim_start_matches(':').replace('.', "_")
}

/// The session's portal, connected once on first use and shared by every request, so Cautes has one
/// connection to the session bus.
#[derive(Clone, Debug, Default)]
pub(crate) struct Connector(Rc<RefCell<Connecting>>);

/// Where the connection is.
#[derive(Debug, Default)]
enum Connecting {
    /// Not connected: the next use connects.
    #[default]
    Idle,
    /// Connecting: the uses meanwhile wait for it.
    Pending(Vec<async_channel::Sender<Option<Portal>>>),
    /// Connected.
    Ready(Portal),
}

impl Connector {
    /// A connector already connected to `portal`, for the tests.
    #[cfg(test)]
    pub(crate) fn ready(portal: Portal) -> Self {
        Self(Rc::new(RefCell::new(Connecting::Ready(portal))))
    }

    /// The portal, connected now if it is not yet; none when the session bus cannot be reached,
    /// and the next use tries again.
    pub(crate) async fn portal(&self) -> Option<Portal> {
        let waiting = {
            let mut state = self.0.borrow_mut();
            match &mut *state {
                Connecting::Ready(portal) => return Some(portal.clone()),
                Connecting::Pending(waiters) => {
                    let (sender, receiver) = async_channel::bounded(1);
                    waiters.push(sender);
                    Some(receiver)
                }
                Connecting::Idle => {
                    *state = Connecting::Pending(Vec::new());
                    None
                }
            }
        };
        if let Some(waiting) = waiting {
            return waiting.recv().await.ok().flatten();
        }
        let connected = Portal::session()
            .await
            .inspect_err(|error| tracing::warn!(%error, "The session bus cannot be reached"))
            .ok();
        let next = connected
            .clone()
            .map_or(Connecting::Idle, Connecting::Ready);
        let waiters = match self.0.replace(next) {
            Connecting::Pending(waiters) => waiters,
            Connecting::Idle | Connecting::Ready(_) => Vec::new(),
        };
        for waiter in waiters {
            waiter.try_send(connected.clone()).ok();
        }
        connected
    }
}

/// A request in flight, to await and to cancel.
#[derive(Clone, Debug)]
pub(crate) struct Request(Rc<Shared>);

impl Request {
    /// The request's path: the precomputed one, or the one the call returned.
    #[cfg(test)]
    pub(crate) fn path(&self) -> String {
        self.0.path()
    }

    /// Cancels the request: a prompt is withdrawn, an inhibitor released, now or as soon as the
    /// portal lets it be.
    pub(crate) fn cancel(&self) {
        self.0.cancelling.set(true);
        // Bounded to one: a wake already queued is enough.
        self.0.wake.0.try_send(()).ok();
    }

    /// What the request came to, once known.
    pub(crate) async fn answer(&self) -> Answer {
        self.0.answered.wait().await;
        self.0.answer.get().unwrap_or(Answer::Withdrawn)
    }

    /// Waits until the request is over: answered and ended, or closed. No prompt of it is left
    /// then.
    pub(crate) async fn finished(&self) {
        self.0.finished.wait().await;
    }

    /// Whether the request is over.
    #[cfg(test)]
    pub(crate) fn is_finished(&self) -> bool {
        self.0.finished.is_open()
    }
}

/// A flag that wakes every waiter once raised.
#[derive(Debug)]
struct Latch {
    open: Cell<bool>,
    sender: RefCell<Option<async_channel::Sender<()>>>,
    receiver: async_channel::Receiver<()>,
}

impl Latch {
    fn new() -> Self {
        let (sender, receiver) = async_channel::bounded(1);
        Self {
            open: Cell::new(false),
            sender: RefCell::new(Some(sender)),
            receiver,
        }
    }

    fn raise(&self) {
        self.open.set(true);
        // Closing the channel wakes every waiter.
        self.sender.take();
    }

    fn is_open(&self) -> bool {
        self.open.get()
    }

    async fn wait(&self) {
        if !self.is_open() {
            // Only a closed channel ends the wait: nothing is ever sent.
            self.receiver.recv().await.ok();
        }
    }
}

/// What a request's task and its handles share.
#[derive(Debug)]
struct Shared {
    path: RefCell<String>,
    /// A cancellation is pending.
    cancelling: Cell<bool>,
    /// Wakes the task for a cancellation.
    wake: (async_channel::Sender<()>, async_channel::Receiver<()>),
    answer: Cell<Option<Answer>>,
    answered: Latch,
    finished: Latch,
}

impl Shared {
    fn new(path: String) -> Self {
        Self {
            path: RefCell::new(path),
            cancelling: Cell::new(false),
            wake: async_channel::bounded(1),
            answer: Cell::new(None),
            answered: Latch::new(),
            finished: Latch::new(),
        }
    }

    fn path(&self) -> String {
        self.path.borrow().clone()
    }

    /// Records the first answer; later ones change nothing but an inhibitor's late grant.
    fn answer(&self, answer: Answer) {
        if self.answer.get().is_none() {
            self.answer.set(Some(answer));
            self.answered.raise();
        }
    }

    /// The request is over: one Cautes withdrew before any answer was answered nothing.
    fn finish(&self) {
        self.answer(if self.cancelling.get() {
            Answer::Withdrawn
        } else {
            Answer::Failed
        });
        self.finished.raise();
    }

    async fn woken(&self) -> Event {
        self.wake.1.recv().await.ok();
        Event::Woken
    }
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
