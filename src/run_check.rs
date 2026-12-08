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

//! The run's bridge with a real session, on this machine and the real window, with the fake
//! engines of `engine`'s `test-util` in a libexec of their own: a start, a stop and the record
//! that replays to the verdict shown; a window closed and a quit during a run, each logged as
//! itself, which end only after the session returned, the lock free. Run by
//! `scripts/demo-check.sh`.

use std::{
    env,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use adw::prelude::*;
use engine::{
    lock::ActiveRun,
    record::{self, Profile},
    sequence::Sequence,
    session::StopRequest,
    state::{LogKind, Verdict},
    supervisor::StopReason,
};
use gtk::{gio, glib};

use crate::{
    application::Application,
    machine_source::MachineSource,
    paths::Paths,
    run::{End, Lifecycle, StressRun},
    start::{SafetySettings, StartInput},
    window::Window,
};

/// Iterates the default context until `done`, failing after `within`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's own deadline, not the code's time"
)]
fn until(within: Duration, what: &str, done: impl Fn() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < deadline, "{what} not within {within:?}");
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether the run's log has the stop `reason`.
fn logged(run: &StressRun, reason: StopReason) -> bool {
    run.with_state(|state| {
        state.is_some_and(|state| {
            state
                .log()
                .0
                .any(|entry| entry.kind == LogKind::Stop(reason))
        })
    })
}

/// Starts the quick check and waits for it to go live.
fn start(app: &Application, paths: &Paths) {
    let request =
        StartInput::sequence(Sequence::quick_check(), SafetySettings::default()).request(0);
    let source = Arc::new(MachineSource::live(paths));
    assert!(app.stress_run().start(request, source, paths.clone()));
    until(Duration::from_secs(30), "the run going live", || {
        app.stress_run().lifecycle() == Lifecycle::Live
    });
}

/// The record's directory of the run's end, which saved its record.
fn saved(run: &StressRun) -> PathBuf {
    match run.end() {
        Some(End::Finished {
            directory,
            not_saved: None,
            ..
        }) => directory,
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "needs a display, this machine and the fake engines: scripts/demo-check.sh runs it"]
fn a_real_session_starts_stops_and_ends_only_after_it_returned() {
    let resources = env::var_os("GST_TEST_RESOURCES").expect("GST_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let libexec = PathBuf::from(env::var_os("GST_TEST_LIBEXEC").expect("the fake engines"));
    let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").expect("a runtime directory"));
    let root = tempfile::TempDir::new().expect("a temporary directory");
    let paths = Paths::under(
        &root.path().join("config"),
        &root.path().join("data"),
        Some(runtime.clone()),
        libexec,
        Profile::Development,
    );
    let app = Application::new(paths.clone());
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let run = app.stress_run().clone();

    // Start and stop: the record replays to the verdict the window has.
    let window = Window::new(&app);
    window.present();
    start(&app, &paths);
    run.stop(StopRequest::User);
    until(Duration::from_secs(60), "the end", || {
        run.lifecycle() == Lifecycle::Ended
    });
    let directory = saved(&run);
    let shown = run.with_state(|state| state.and_then(|state| state.outcome().cloned()));
    assert_eq!(
        shown.as_ref().map(|outcome| &outcome.verdict),
        Some(&Verdict::Stopped)
    );
    let loaded = record::load(&directory).expect("the record loads");
    assert_eq!(loaded.state.outcome(), shown.as_ref());
    assert!(logged(&run, StopReason::User));

    // The window closed during a run: hidden at once, closed once the session returned.
    start(&app, &paths);
    window.close();
    assert!(!window.is_visible(), "the window hides at once");
    assert!(run.busy());
    until(Duration::from_secs(60), "the end", || {
        run.lifecycle() == Lifecycle::Ended
    });
    saved(&run);
    assert!(logged(&run, StopReason::WindowClosed));
    assert!(!logged(&run, StopReason::Quit));
    drop(ActiveRun::acquire(&runtime).expect("the lock is free: no engine is left"));

    // A quit during a run: logged as a quit, never as a closed window.
    let window = Window::new(&app);
    window.present();
    start(&app, &paths);
    app.activate_action("quit", None);
    assert!(!window.is_visible(), "the window hides at once");
    until(Duration::from_secs(60), "the end", || {
        run.lifecycle() == Lifecycle::Ended
    });
    saved(&run);
    assert!(logged(&run, StopReason::Quit));
    assert!(!logged(&run, StopReason::WindowClosed));
    drop(ActiveRun::acquire(&runtime).expect("the lock is free: no engine is left"));
}
