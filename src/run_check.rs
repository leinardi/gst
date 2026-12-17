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
    path::{Path, PathBuf},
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
    background::ClosePreference,
    machine_source::MachineSource,
    notify::{self, Kind},
    paths::Paths,
    run::{End, Lifecycle, StressRun},
    settings,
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

/// The check's application on the fake engines, with its paths and its run.
struct Check {
    app: Application,
    paths: Paths,
    runtime: PathBuf,
    run: StressRun,
    settings: gio::Settings,
    /// Every file of the check, removed with it.
    root: tempfile::TempDir,
}

impl Check {
    fn new() -> Self {
        let resources =
            env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
        gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
        let libexec = PathBuf::from(env::var_os("CAUTES_TEST_LIBEXEC").expect("the fake engines"));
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
        app.record_notifications();
        app.register(None::<&gio::Cancellable>)
            .expect("the application registers");
        let run = app.stress_run().clone();
        let settings = app.settings().clone();
        Self {
            app,
            paths,
            runtime,
            run,
            settings,
            root,
        }
    }

    fn prefer(&self, preference: ClosePreference) {
        settings::set_close_preference(&self.settings, preference).expect("writable");
    }

    fn start(&self) {
        start(&self.app, &self.paths);
    }

    /// Starts the quick check without waiting for it to go live.
    fn start_starting(&self) {
        let request =
            StartInput::sequence(Sequence::quick_check(), SafetySettings::default()).request(0);
        let source = Arc::new(MachineSource::live(&self.paths));
        assert!(
            self.app
                .stress_run()
                .start(request, source, self.paths.clone())
        );
    }

    fn lock_free(&self) {
        drop(ActiveRun::acquire(&self.runtime).expect("the lock is free: no engine is left"));
    }

    /// The window of a new launch, after a quit closed the last one.
    fn relaunch(&self) -> Window {
        self.app.stay();
        self.app.activate();
        self.app.main_window().expect("the window of the launch")
    }
}

/// Answers `alert` with `response`, as a click would.
fn answer(alert: &adw::AlertDialog, response: &str) {
    alert.emit_by_name::<()>("response", &[&response]);
    alert.force_close();
}

/// Waits for the end of the run, or for its refusal.
fn ended(run: &StressRun, phase: &str) {
    until(Duration::from_secs(60), &format!("the end {phase}"), || {
        matches!(run.lifecycle(), Lifecycle::Ended | Lifecycle::Idle)
    });
}

/// The name of the record of the run's end.
fn saved_name(run: &StressRun) -> String {
    saved(run)
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a record's name")
        .to_owned()
}

#[test]
#[ignore = "needs a display, this machine and the fake engines: scripts/demo-check.sh runs it"]
fn a_real_session_starts_stops_and_ends_only_after_it_returned() {
    let check = Check::new();
    let run = &check.run;
    let window = Window::new(&check.app);
    window.present();
    check.start();
    run.stop(StopRequest::User);
    ended(run, "1");
    let directory = saved(run);
    let shown = run.with_state(|state| state.and_then(|state| state.outcome().cloned()));
    assert_eq!(
        shown.as_ref().map(|outcome| &outcome.verdict),
        Some(&Verdict::Stopped)
    );
    let loaded = record::load(&directory).expect("the record loads");
    assert_eq!(loaded.state.outcome(), shown.as_ref());
    assert!(logged(run, StopReason::User));

    closing_hides_or_asks(&check, &window);
    stopping_to_close_quits_and_reopens(&check, &window);
    stopping_while_starting_and_a_refused_start(&check);
    quitting_while_hidden(&check);
    stopping_a_failed_run_to_close(&check);
    a_failed_run_notifies(&check);
    names_that_are_not_runs(&check);
    notifications_follow_their_run(&check);
}

/// "Keep testing in the background" with a tray hides at once (unsandboxed, nothing is asked) and
/// "Show Cautes" brings back the same window on the live run; "Ask" asks, and its "Keep Testing in
/// the Background" hides.
fn closing_hides_or_asks(check: &Check, window: &Window) {
    let (app, run) = (&check.app, &check.run);
    app.set_tray_available(true);
    check.prefer(ClosePreference::KeepTesting);
    check.start();
    window.close();
    assert!(!window.is_visible(), "hidden, not asked");
    assert!(run.busy(), "the run goes on");
    app.show_window(crate::application::Withdraw::KeepsTesting);
    assert!(window.is_visible());
    run.stop(StopRequest::User);
    ended(run, "2");

    check.prefer(ClosePreference::Ask);
    check.start();
    window.close();
    assert!(window.is_visible());
    let alert = window.close_alert().expect("A Test Is Running");
    assert!(alert.has_response("background"));
    answer(&alert, "background");
    assert!(!window.is_visible());
    assert!(run.busy());
    app.show_window(crate::application::Withdraw::KeepsTesting);
    run.stop(StopRequest::User);
    ended(run, "3");
}

/// No tray: two responses; "Stop Test and Close" stops as a closed window and quits once the
/// session returned, and the next launch opens on its result (rule 56).
fn stopping_to_close_quits_and_reopens(check: &Check, window: &Window) {
    let (app, run) = (&check.app, &check.run);
    app.set_tray_available(false);
    check.prefer(ClosePreference::KeepTesting);
    check.start();
    window.close();
    let alert = window.close_alert().expect("A Test Is Running");
    assert!(!alert.has_response("background"), "no tray");
    answer(&alert, "stop");
    assert!(!window.is_visible(), "hidden while the run stops");
    ended(run, "4");
    assert!(logged(run, StopReason::WindowClosed));
    assert!(!logged(run, StopReason::Quit));
    assert!(app.windows().is_empty(), "Cautes quit");
    assert_eq!(settings::shown_run(&check.settings), saved_name(run));
    check.lock_free();
    check.relaunch();
    until(Duration::from_secs(10), "the result reopened", || {
        app.main_window()
            .is_some_and(|window| window.result_page().is_some())
    });
}

/// "Stop the test" asks nothing; during Starting, before the recorder exists, the record is still
/// the one the next start shows. A start refused after it quits and leaves the key alone.
fn stopping_while_starting_and_a_refused_start(check: &Check) {
    let (app, run) = (&check.app, &check.run);
    let window = app.main_window().expect("the window of the launch");
    check.prefer(ClosePreference::Stop);
    check.start_starting();
    assert_eq!(run.lifecycle(), Lifecycle::Starting);
    window.close();
    assert!(window.close_alert().is_none(), "no question");
    ended(run, "5");
    assert!(app.windows().is_empty(), "Cautes quit");
    assert_eq!(settings::shown_run(&check.settings), saved_name(run));
    check.lock_free();

    let before = settings::shown_run(&check.settings);
    let window = check.relaunch();
    let held = ActiveRun::acquire(&check.runtime).expect("the lock, so the start is refused");
    check.start_starting();
    window.close();
    ended(run, "6");
    drop(held);
    assert!(app.windows().is_empty(), "Cautes quit");
    assert_eq!(settings::shown_run(&check.settings), before);
}

/// Quit with the window hidden: shown, then asked; "Stop and Quit" logs a quit.
fn quitting_while_hidden(check: &Check) {
    let (app, run) = (&check.app, &check.run);
    check.prefer(ClosePreference::KeepTesting);
    app.set_tray_available(true);
    let window = check.relaunch();
    check.start();
    window.close();
    assert!(!window.is_visible());
    app.activate_action("quit", None);
    assert!(window.is_visible(), "shown first");
    let alert = window.quit_alert().expect("Quit and Stop the Test?");
    until(Duration::from_secs(5), "the alert shown", || {
        window.dialog_open()
    });
    answer(&alert, "stop");
    ended(run, "7");
    assert!(logged(run, StopReason::Quit));
    assert!(!logged(run, StopReason::WindowClosed));
    assert!(app.windows().is_empty(), "Cautes quit");
    check.lock_free();
}

/// "Ask" with a tray, then "Stop Test and Close" on a run that found an error: Failed, not Stopped,
/// logged as a closed window, and the result of the next start.
fn stopping_a_failed_run_to_close(check: &Check) {
    let (app, run) = (&check.app, &check.run);
    let window = check.relaunch();
    app.set_tray_available(true);
    check.prefer(ClosePreference::Ask);
    let failing = Paths {
        libexec: failing_libexec(&check.paths.libexec, check.root.path()),
        ..check.paths.clone()
    };
    let request =
        StartInput::sequence(Sequence::quick_check(), SafetySettings::default()).request(0);
    assert!(run.start(request, Arc::new(MachineSource::live(&failing)), failing));
    until(Duration::from_secs(30), "the error", || run.errors() > 0);
    window.close();
    let alert = window.close_alert().expect("A Test Is Running");
    assert!(alert.has_response("background"), "a tray, and \"Ask\"");
    answer(&alert, "stop");
    ended(run, "failed");
    let verdict = run.with_state(|state| {
        state.and_then(|state| state.outcome().map(|outcome| outcome.verdict.clone()))
    });
    assert_eq!(verdict, Some(Verdict::Failed));
    assert!(logged(run, StopReason::WindowClosed));
    assert!(app.windows().is_empty(), "Cautes quit");
    assert_eq!(settings::shown_run(&check.settings), saved_name(run));
    check.lock_free();
}

/// A libexec beside `libexec`, under `root`, whose engines report a failure at once and then go
/// on, ignoring a stop until they are killed: the fake engine, driven by name.
fn failing_libexec(libexec: &Path, root: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let failing = root.join("failing-libexec");
    if failing.join("cautes-engine-guard").exists() {
        return failing;
    }
    std::fs::create_dir_all(&failing).expect("a libexec");
    let guard = libexec.join("cautes-engine-guard");
    std::os::unix::fs::symlink(
        std::fs::canonicalize(&guard).expect("the engine guard"),
        failing.join("cautes-engine-guard"),
    )
    .expect("the guard linked");
    let fake = std::fs::canonicalize(libexec.join("opendcdiag")).expect("the fake engine");
    for (program, driver, script) in [
        ("mlucas-sse2", "mlucas", "fail-then-ignore-stop"),
        ("mlucas-avx2", "mlucas", "fail-then-ignore-stop"),
        ("mlucas-avx512", "mlucas", "fail-then-ignore-stop"),
        ("mlucas-asimd", "mlucas", "fail-then-ignore-stop"),
        ("opendcdiag", "opendcdiag", "fail"),
        ("cautes-ramtest", "ramtest", "fail-then-ignore-stop"),
    ] {
        let path = failing.join(program);
        std::fs::write(
            &path,
            format!(
                "#!/bin/sh\nexec '{}' --fake-driver {driver} --fake-script {script} \"$@\"\n",
                fake.display()
            ),
        )
        .expect("the wrapper written");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("the wrapper executable");
    }
    failing
}

/// A shown run whose name is not a run's opens nothing, and is forgotten.
fn names_that_are_not_runs(check: &Check) {
    for name in ["../x", "/etc", "foreign", "1764000000000/../x"] {
        settings::set_shown_run(&check.settings, name).expect("writable");
        let window = check.relaunch();
        assert_eq!(settings::shown_run(&check.settings), "", "{name}");
        assert!(window.result_page().is_none(), "{name}");
        window.destroy();
    }
}

/// The target of the notification of `kind` shown now, as its actions carry it.
fn target_of(app: &Application, kind: Kind) -> notify::Target {
    app.recorded_notification(kind)
        .unwrap_or_else(|| panic!("{kind:?} is shown"))
        .target
}

/// Activates the notification action `action` with `target`, as the desktop would.
fn activate(app: &Application, action: &str, target: &notify::Target) {
    app.activate_action(action, Some(&target.to_string().to_variant()));
}

/// Each hide during a run notifies "Cautes Keeps Testing", which a show withdraws; the end of a run
/// notifies with its record; run A's late actions leave run B's notification alone and do not stop
/// B; B's own "Stop Test" asks; a notification of an earlier process opens its record's result.
fn notifications_follow_their_run(check: &Check) {
    let (app, run) = (&check.app, &check.run);
    let window = &check.relaunch();
    app.set_tray_available(true);
    check.prefer(ClosePreference::KeepTesting);
    check.start();
    window.close();
    assert!(!window.is_visible());
    let first = target_of(app, Kind::KeepsTesting);
    assert_eq!(Some(first.token), run.token());
    app.show_window(crate::application::Withdraw::KeepsTesting);
    assert!(
        app.recorded_notification(Kind::KeepsTesting).is_none(),
        "a show withdraws it"
    );
    window.close();
    run.stop(StopRequest::User);
    ended(run, "of run A");
    let end = app
        .recorded_notification(Kind::End)
        .expect("the end of run A");
    assert_eq!(end.notification.title, "Test Stopped");
    assert_eq!(end.target.record.as_deref(), Some(saved_name(run).as_str()));
    let record_a = saved_name(run);

    // Run B goes live: run A's notifications go; B's hide notifies.
    check.start();
    assert!(
        app.recorded_notification(Kind::End).is_none(),
        "a new run withdraws them"
    );
    window.close();
    let second = target_of(app, Kind::KeepsTesting);
    assert_ne!(second.token, first.token);
    // Run A's queued "Show": the window shows, B's notification stays.
    activate(app, "show", &first);
    assert!(window.is_visible());
    assert_eq!(target_of(app, Kind::KeepsTesting), second, "B's stays");
    window.close();
    // Run A's queued "Stop Test": the window shows, nothing asks to stop B.
    activate(app, "stop-test", &first);
    assert!(window.is_visible());
    assert!(
        window.stop_alert().is_none(),
        "B is not stopped by A's action"
    );
    assert_eq!(target_of(app, Kind::KeepsTesting), second);
    // B's own "Stop Test" withdraws it and asks.
    window.close();
    activate(app, "stop-test", &second);
    assert!(window.is_visible());
    assert!(app.recorded_notification(Kind::KeepsTesting).is_none());
    let alert = window.stop_alert().expect("Stop the Test?");
    // Its future presents it: answered before, the answer would be lost.
    until(Duration::from_secs(10), "Stop the Test? shown", || {
        window.dialog_open()
    });
    answer(&alert, "stop");
    ended(run, "of run B");
    window.test_view().dismiss_run();

    // An earlier process's notification, of a kind this one has not sent: its record opens.
    let earlier = notify::Target {
        kind: Kind::FirstError,
        token: "00000000000000ff:1".parse().expect("a token"),
        record: Some("not a run".to_owned()),
    };
    activate(app, "show", &earlier);
    assert!(
        window.result_page().is_none(),
        "a name that is not a run's opens nothing"
    );
    let earlier = notify::Target {
        record: Some(record_a),
        ..earlier
    };
    activate(app, "show", &earlier);
    until(Duration::from_secs(10), "the result of run A", || {
        window.result_page().is_some()
    });
    window.show_main_page();
}

/// A failed run sends one first-error notification for all its errors, naming the first. "Show"
/// withdraws its own kind only; "Stop Test" of another process only shows the window. Once the run
/// stops (its engines ignore the stop for a while), its notifications lose "Stop Test", and its own
/// "Stop Test" only shows the window. Its end names its record, which a "Show" of an earlier
/// process opens.
fn a_failed_run_notifies(check: &Check) {
    let (app, run) = (&check.app, &check.run);
    let window = check.relaunch();
    app.set_tray_available(true);
    check.prefer(ClosePreference::KeepTesting);
    let failing = Paths {
        libexec: failing_libexec(&check.paths.libexec, check.root.path()),
        ..check.paths.clone()
    };
    let request =
        StartInput::sequence(Sequence::quick_check(), SafetySettings::default()).request(0);
    let sent_before = app.recorded_sends(Kind::FirstError);
    assert!(run.start(request, Arc::new(MachineSource::live(&failing)), failing));
    until(Duration::from_secs(30), "a second error", || {
        run.errors() > 1
    });
    assert_eq!(
        app.recorded_sends(Kind::FirstError) - sent_before,
        1,
        "one for every error"
    );
    let expected = run.with_state(|state| {
        let state = state.expect("a state");
        let entry = state.errors().0.first().expect("the first error");
        notify::first_error(entry, state, false)
    });
    let first_error = target_of(app, Kind::FirstError);
    assert_eq!(
        app.recorded_notification(Kind::FirstError)
            .map(|shown| shown.notification),
        Some(expected),
        "the first error's CPU and kind"
    );
    window.close();
    let keeps = target_of(app, Kind::KeepsTesting);
    // "Show" withdraws the notification it names, and no other.
    activate(app, "show", &keeps);
    assert!(window.is_visible());
    assert!(app.recorded_notification(Kind::KeepsTesting).is_none());
    assert_eq!(target_of(app, Kind::FirstError), first_error);
    // Another process's "Stop Test" only shows the window.
    window.close();
    let keeps = target_of(app, Kind::KeepsTesting);
    let foreign = notify::Target {
        token: format!("{:016x}:{}", !keeps.token.nonce(), keeps.token.number())
            .parse()
            .expect("a token"),
        ..keeps.clone()
    };
    activate(app, "stop-test", &foreign);
    assert!(window.is_visible());
    assert!(window.stop_alert().is_none());
    assert_eq!(target_of(app, Kind::KeepsTesting), keeps);
    // Stopping: "Stop Test" goes from both, and the run's own only shows the window.
    window.close();
    run.stop(StopRequest::User);
    until(Duration::from_secs(30), "Stop Test gone", || {
        [Kind::KeepsTesting, Kind::FirstError].iter().all(|kind| {
            app.recorded_notification(*kind)
                .is_some_and(|shown| !shown.notification.stop_test)
        })
    });
    let keeps = target_of(app, Kind::KeepsTesting);
    activate(app, "stop-test", &keeps);
    assert!(window.is_visible());
    assert!(window.stop_alert().is_none(), "the run already stops");
    assert_eq!(target_of(app, Kind::KeepsTesting), keeps);
    ended(run, "failed and stopped");
    let end = app.recorded_notification(Kind::End).expect("the end");
    assert_eq!(
        end.notification.title,
        format!("Test Failed: {} Errors", run.errors())
    );
    let record = saved_name(run);
    assert_eq!(end.target.record.as_deref(), Some(record.as_str()));
    activate(app, "show", &end.target);
    assert!(app.recorded_notification(Kind::End).is_none());
    window.test_view().dismiss_run();
    // An earlier process's end notification opens its record.
    let earlier = notify::Target {
        token: "00000000000000ff:1".parse().expect("a token"),
        ..end.target
    };
    activate(app, "show", &earlier);
    until(Duration::from_secs(10), "the failed run's result", || {
        window.result_page().is_some()
    });
    window.show_main_page();
    check.lock_free();
    // The next check starts from a quit, as after the one before.
    app.quit_now();
    assert_eq!(app.windows(), [] as [gtk::Window; 0]);
}
