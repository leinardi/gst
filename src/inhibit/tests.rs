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

//! The inhibition follows the run, against a fake inhibitor that counts what it holds.

use std::{cell::Cell, future::Future, rc::Rc, time::Duration};

use std::{
    io::Read as _,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex},
};

use gtk::glib;
use zbus::{fdo, zvariant};

use super::*;
use crate::portal::fake::{self, BOTH, Serve, until};

/// A fake inhibitor: each inhibition is granted when the test says, or never.
#[derive(Debug, Default)]
struct Fake {
    /// Inhibitions asked for.
    asked: Cell<usize>,
    /// Inhibitions in force: granted and not released.
    open: Rc<Cell<usize>>,
    /// The inhibitions asked for, to grant.
    pending: RefCell<Vec<Rc<FakeHeld>>>,
}

#[derive(Debug)]
struct FakeHeld {
    open: Rc<Cell<usize>>,
    released: Cell<bool>,
    granted: Cell<bool>,
    known: async_channel::Sender<()>,
    answer: async_channel::Receiver<()>,
}

impl FakeHeld {
    /// The portal grants it: held, unless it was released before, which closes it at once.
    fn grant(&self) {
        if !self.released.get() {
            self.granted.set(true);
            self.open.set(self.open.get() + 1);
        }
        self.known.close();
    }
}

impl Held for FakeHeld {
    fn acquired(&self) -> LocalFuture<bool> {
        let answer = self.answer.clone();
        Box::pin(async move {
            answer.recv().await.ok();
            true
        })
    }

    fn release(&self) {
        self.released.set(true);
        if self.granted.replace(false) {
            self.open.set(self.open.get() - 1);
        }
    }
}

impl Inhibitor for Fake {
    fn inhibit(&self, _reason: &str) -> Rc<dyn Held> {
        self.asked.set(self.asked.get() + 1);
        let (known, answer) = async_channel::bounded(1);
        let held = Rc::new(FakeHeld {
            open: Rc::clone(&self.open),
            released: Cell::new(false),
            granted: Cell::new(false),
            known,
            answer,
        });
        self.pending.borrow_mut().push(Rc::clone(&held));
        held
    }
}

impl Fake {
    fn grant_last(&self) {
        if let Some(held) = self.pending.borrow().last() {
            held.grant();
        }
    }
}

/// Runs `test` on a main context of its own.
fn on_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| test(&context))
        .expect("the context is the thread's");
}

/// Iterates `context` for `time`.
fn spend(context: &glib::MainContext, time: Duration) {
    context.block_on(glib::timeout_future(time));
}

#[test]
fn held_from_the_start_to_the_end() {
    on_context(|context| {
        let fake = Rc::new(Fake::default());
        let inhibition = Inhibition::new(fake.clone());
        inhibition.run_starting(RunToken::for_tests(1), "test");
        fake.grant_last();
        spend(context, Duration::from_millis(10));
        assert_eq!(
            fake.open.get(),
            1,
            "held while the run lives, window hidden or not"
        );
        inhibition.run_over();
        assert_eq!(fake.open.get(), 0, "released at the end");
    });
}

#[test]
fn a_refused_start_releases_it() {
    on_context(|_| {
        let fake = Rc::new(Fake::default());
        let inhibition = Inhibition::new(fake.clone());
        inhibition.run_starting(RunToken::for_tests(1), "test");
        // Refused before the portal answered: the later grant is released at once.
        inhibition.run_over();
        fake.grant_last();
        assert_eq!(fake.open.get(), 0);
    });
}

#[test]
fn a_stalled_inhibitor_leaves_the_main_loop_free() {
    on_context(|context| {
        let fake = Rc::new(Fake::default());
        let inhibition = Inhibition::with_diagnostic(fake.clone(), Duration::from_millis(20));
        inhibition.run_starting(RunToken::for_tests(1), "test");
        let ticked = Rc::new(Cell::new(false));
        context.spawn_local({
            let ticked = Rc::clone(&ticked);
            async move {
                glib::timeout_future(Duration::from_millis(5)).await;
                ticked.set(true);
            }
        });
        spend(context, Duration::from_millis(50));
        assert!(ticked.get(), "the main loop went on past the diagnostic");
        inhibition.run_over();
        assert_eq!(fake.open.get(), 0);
    });
}

#[test]
fn a_grant_after_the_diagnostic_is_kept_then_released_at_the_end() {
    on_context(|context| {
        let fake = Rc::new(Fake::default());
        let inhibition = Inhibition::with_diagnostic(fake.clone(), Duration::from_millis(20));
        inhibition.run_starting(RunToken::for_tests(1), "test");
        spend(context, Duration::from_millis(50));
        fake.grant_last();
        assert_eq!(fake.open.get(), 1, "kept however late, the run still live");
        inhibition.run_over();
        assert_eq!(fake.open.get(), 0);
    });
}

#[test]
fn a_grant_after_the_end_is_released_at_once() {
    on_context(|context| {
        let fake = Rc::new(Fake::default());
        let inhibition = Inhibition::with_diagnostic(fake.clone(), Duration::from_millis(20));
        inhibition.run_starting(RunToken::for_tests(1), "test");
        spend(context, Duration::from_millis(30));
        inhibition.run_over();
        fake.grant_last();
        assert_eq!(fake.open.get(), 0, "nothing left once the run is over");
    });
}

#[test]
fn a_new_run_releases_the_one_before() {
    on_context(|_| {
        let fake = Rc::new(Fake::default());
        let inhibition = Inhibition::new(fake.clone());
        inhibition.run_starting(RunToken::for_tests(1), "test");
        fake.grant_last();
        inhibition.run_starting(RunToken::for_tests(2), "test");
        fake.grant_last();
        assert_eq!(fake.asked.get(), 2);
        assert_eq!(fake.open.get(), 1, "one run, one inhibition");
        inhibition.run_over();
        assert_eq!(fake.open.get(), 0);
    });
}

/// What the host's fake services saw: login1's lock, whose other end tells whether Cautes still holds
/// it, and the screen saver's cookies.
#[derive(Debug, Default)]
struct HostState {
    /// Holds each reply until the test sends on it.
    gate: Option<async_channel::Receiver<()>>,
    /// The other end of each lock handed out.
    locks: Vec<UnixStream>,
    /// Cookies handed out and not released.
    cookies: Vec<u32>,
}

type HostShared = Arc<Mutex<HostState>>;

struct FakeLogin(HostShared);

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl FakeLogin {
    async fn inhibit(
        &self,
        what: String,
        who: String,
        why: String,
        mode: String,
    ) -> fdo::Result<zvariant::OwnedFd> {
        assert_eq!((what.as_str(), mode.as_str()), ("sleep:idle", "block"));
        assert_eq!(who, "Cautes");
        assert!(!why.is_empty());
        let gate = self.0.lock().expect("the state").gate.clone();
        if let Some(gate) = gate {
            gate.recv().await.ok();
        }
        let (kept, given) = UnixStream::pair().expect("a socket pair");
        self.0.lock().expect("the state").locks.push(kept);
        Ok(zvariant::OwnedFd::from(std::os::fd::OwnedFd::from(given)))
    }
}

struct FakeScreenSaver(HostShared);

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl FakeScreenSaver {
    async fn inhibit(&self, application: String, reason: String) -> u32 {
        assert_eq!(application, "Cautes");
        assert!(!reason.is_empty());
        let gate = self.0.lock().expect("the state").gate.clone();
        if let Some(gate) = gate {
            gate.recv().await.ok();
        }
        let mut state = self.0.lock().expect("the state");
        let cookie = u32::try_from(state.cookies.len()).expect("few cookies") + 7;
        state.cookies.push(cookie);
        cookie
    }

    fn un_inhibit(&self, cookie: u32) {
        self.0
            .lock()
            .expect("the state")
            .cookies
            .retain(|held| *held != cookie);
    }
}

impl HostState {
    /// Locks Cautes still holds: their other end reads nothing yet, rather than the end of the file.
    fn held_locks(&mut self) -> usize {
        let mut held = 0;
        for lock in &mut self.locks {
            lock.set_nonblocking(true).expect("non-blocking");
            let mut byte = [0];
            if !matches!(lock.read(&mut byte), Ok(0)) {
                held += 1;
            }
        }
        held
    }
}

/// Runs `test` with a session inhibitor on a fake portal without the Inhibit interface, whose
/// connection serves the screen saver, and a fake login1.
fn with_host<F: Future<Output = ()>>(test: impl FnOnce(Session, HostShared) -> F) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                // The portal is there, without the Inhibit interface.
                let host = HostShared::default();
                let screen_saver = FakeScreenSaver(Arc::clone(&host));
                let (portal, fake) = fake::connect_with(
                    Serve {
                        background: true,
                        inhibit: false,
                    },
                    |builder| {
                        builder
                            .serve_at("/org/freedesktop/ScreenSaver", screen_saver)
                            .expect("the screen saver")
                    },
                )
                .await;
                let login = FakeLogin(Arc::clone(&host));
                let (system_server, system) = fake::pair(|builder| {
                    builder
                        .serve_at("/org/freedesktop/login1", login)
                        .expect("login1")
                })
                .await;
                let session = Session::on(portal::Connector::ready(portal), system);
                test(session, host).await;
                drop((fake, system_server));
            });
        })
        .expect("the context is the thread's");
}

#[test]
fn without_the_portal_the_hosts_services_are_held_until_the_run_is_over() {
    with_host(|session, host| async move {
        let held = session.inhibit("test");
        assert!(held.acquired().await, "login1 and the screen saver");
        {
            let mut state = host.lock().expect("the state");
            assert_eq!(state.held_locks(), 1);
            assert_eq!(state.cookies.len(), 1);
        }
        held.release();
        until("the cookie released", || {
            host.lock().expect("the state").cookies.is_empty()
        })
        .await;
        assert_eq!(
            host.lock().expect("the state").held_locks(),
            0,
            "the lock closed"
        );
    });
}

#[test]
fn a_late_grant_of_the_hosts_services_is_released_at_once() {
    with_host(|session, host| async move {
        let (gate, waiting) = async_channel::unbounded();
        host.lock().expect("the state").gate = Some(waiting);
        let held = session.inhibit("test");
        // The run ends before login1 and the screen saver answered.
        glib::timeout_future(Duration::from_millis(50)).await;
        held.release();
        gate.send(()).await.expect("login1 answers");
        gate.send(()).await.expect("the screen saver answers");
        held.acquired().await;
        until("the late cookie released", || {
            host.lock().expect("the state").cookies.is_empty()
        })
        .await;
        assert_eq!(host.lock().expect("the state").held_locks(), 0);
    });
}

#[test]
fn a_late_grant_of_the_portal_is_closed_at_once() {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| {
            context.block_on(async {
                let (portal, fake) = fake::connect(BOTH).await;
                let gate = fake.hold_replies();
                let session = Session::new(portal::Connector::ready(portal));
                let held = session.inhibit("test");
                until("the call", || fake.state().calls == 1).await;
                // The run ended before the portal answered.
                held.release();
                gate.send(()).await.expect("the gate opens");
                until("the request closed", || fake.state().live.is_empty()).await;
                assert!(!held.acquired().await, "nothing held for the run");
            });
        })
        .expect("the context is the thread's");
}
