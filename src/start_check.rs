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
//! The window's starts against the harness's dry run on this machine (task 11's live check), on
//! the real application and window with this machine's sampler, power profile and lock:
//! `scripts/demo-check.sh` runs it on a private headless weston, with a runtime directory of its
//! own, after the demo's check. The requests are compared exactly; the warnings by a controlled
//! condition each, since two windows of 10 s of load differ: busy loops on half of the logical
//! CPUs, a run lock taken, and neither.

use std::{
    cell::RefCell,
    env,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

use adw::prelude::*;
use engine::{inventory::Engine, lock::ActiveRun, record::Profile, sequence::Sequence, test::Kind};
use gtk::{gio, glib};
use serde_json::Value;

use crate::{
    application::Application, paths::Paths, start::SafetySettings, window::Window,
    words::warnings as words,
};

/// Iterates the default context until `done`, failing after `within`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's own deadline, not the code's time"
)]
fn until(within: Duration, what: &str, mut done: impl FnMut() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < deadline, "{what} not within {within:?}");
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Lets the main loop run for `time`: the sampler fills its window meanwhile.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's own wait, not the code's time"
)]
fn run_for(time: Duration) {
    let end = Instant::now() + time;
    let context = glib::MainContext::default();
    while Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Busy loops on half of the logical CPUs, killed when dropped.
struct Busy(Vec<Child>);

impl Busy {
    fn start() -> Self {
        let cpus = std::thread::available_parallelism().map_or(2, usize::from);
        Self(
            (0..cpus.div_ceil(2))
                .map(|_| {
                    Command::new("sh")
                        .args(["-c", "while :; do :; done"])
                        .spawn()
                        .expect("a busy loop starts")
                })
                .collect(),
        )
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _gone = child.kill();
            let _reaped = child.wait();
        }
    }
}

/// The harness of the check: the binary, its engines and the window's sensor settings.
struct Harness<'paths> {
    cautes: &'paths Path,
    libexec: &'paths Path,
    sensors: &'paths Path,
}

/// The line of the harness's dry run for `args` with the safety settings `safety`, with the
/// window's sensor settings.
fn dry_run(harness: &Harness<'_>, args: &[&str], safety: SafetySettings) -> Value {
    let mut command = Command::new(harness.cautes);
    command.args(["harness", "run"]).args(args).arg("--dry-run");
    command.arg("--libexec").arg(harness.libexec);
    command.arg("--sensors").arg(harness.sensors);
    if !safety.temperature.enabled {
        command.arg("--no-temperature-stop");
    }
    if let Some(limit) = safety.temperature.user_limit {
        command
            .arg("--temperature-limit")
            .arg(format!("{}.{}", limit / 1000, limit % 1000 / 100));
    }
    if safety.stop_on_battery {
        command.arg("--stop-on-battery");
    }
    if safety.first_error == engine::supervisor::FirstError::Stop {
        command.arg("--stop-at-first-error");
    }
    let output = command.output().expect("the harness runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).expect("the dry run prints JSON")
}

/// The window's next start, waited for, as the line of a dry run.
fn window_start(window: &Window) -> Value {
    let view = window.test_view();
    let prepared = RefCell::new(None);
    until(Duration::from_secs(20), "the start prepared", || {
        prepared.replace(view.take_prepared());
        prepared.borrow().is_some()
    });
    // The start goes ahead with engines that exit at once: wait for its end, and close the alert
    // its failure opens, so the next start is not refused and finds no dialog open.
    let app = window
        .application()
        .and_downcast::<Application>()
        .expect("the application");
    until(Duration::from_secs(30), "the run ended", || {
        !app.stress_run().busy()
    });
    close_alert(window);
    prepared.into_inner().expect("a start").json_line()
}

/// The safety settings of a prepared line.
fn safety(line: &Value) -> SafetySettings {
    let request = &line["prepared"]["request"];
    SafetySettings {
        temperature: serde_json::from_value(request["temperature"].clone())
            .expect("the temperature stop"),
        stop_on_battery: request["stop_on_battery"].as_bool().expect("a boolean"),
        first_error: serde_json::from_value(request["first_error"].clone())
            .expect("the first error"),
    }
}

/// The request of a prepared line without its start time and the versions, which differ between
/// this test binary and Meson's.
fn request(line: &Value) -> Value {
    let mut request = line["prepared"]["request"].clone();
    if let Some(fields) = request.as_object_mut() {
        fields.remove("started_unix_ms");
        fields.remove("versions");
    }
    request
}

/// Whether a prepared line warns of `name`.
fn warns(line: &Value, name: &str) -> bool {
    line["prepared"]["warnings"]
        .as_array()
        .expect("the warnings")
        .iter()
        .any(|warning| warning == name || warning.get(name).is_some())
}

/// The alert open on the window, waited for.
fn alert(window: &Window) -> adw::AlertDialog {
    until(Duration::from_secs(5), "the alert", || {
        window.visible_dialog().is_some()
    });
    window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the alert \"Start with warnings\"")
}

/// Closes the alert of the start `line`: a warning on this machine (memory short while other
/// programs hold it, say) makes the start ask first, in an alert that comes a turn of the main loop
/// after the start was prepared.
fn close_start_alert(window: &Window, line: &Value) {
    if line["prepared"]["warnings"]
        .as_array()
        .is_some_and(|warnings| !warnings.is_empty())
    {
        alert(window);
    }
    close_alert(window);
}

/// Closes the alert on the window, if one is open.
fn close_alert(window: &Window) {
    if let Some(dialog) = window.visible_dialog() {
        dialog.close();
        until(Duration::from_secs(5), "the alert closed", || {
            window.visible_dialog().is_none()
        });
    }
}

#[test]
#[ignore = "needs a display, this machine and the built binary: scripts/demo-check.sh runs it"]
fn the_window_and_the_dry_run_agree_on_this_machine() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let cautes =
        PathBuf::from(env::var_os("CAUTES_TEST_BINARY").expect("CAUTES_TEST_BINARY names cautes"));
    let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").expect("a runtime directory"));
    let root = tempfile::TempDir::new().expect("a temporary directory");
    // Every engine, as far as the inventory looks: present and executable.
    let libexec = root.path().join("libexec");
    std::fs::create_dir(&libexec).expect("the engines' directory");
    for engine in Engine::ALL {
        let program = libexec.join(engine.program());
        std::fs::write(&program, "#!/bin/sh\nexit 1\n").expect("an engine");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
    }
    let paths = Paths::under(
        &root.path().join("config"),
        &root.path().join("data"),
        Some(runtime.clone()),
        libexec.clone(),
        Profile::Development,
    );
    // A pin, which both requests carry: the window's from its settings, the harness's from
    // --sensors.
    let pin = machine::sensors::SensorId {
        driver: "cautes-check".to_owned(),
        device: "none".to_owned(),
        channel: "temp1".to_owned(),
    };
    std::fs::create_dir_all(paths.sensors.parent().expect("a directory")).expect("the directory");
    std::fs::write(
        &paths.sensors,
        crate::sensor_settings::to_toml(&crate::sensor_settings::SensorSettings::with_pins(&[pin]))
            .expect("the settings"),
    )
    .expect("the sensor settings");
    let sensors = paths.sensors.clone();
    let harness = Harness {
        cautes: &cautes,
        libexec: &libexec,
        sensors: &sensors,
    };
    let app = Application::new(paths);
    // The private bus has no notification server: the end of a run is recorded instead.
    app.record_notifications();
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    let view = window.test_view();
    // The sampler fills its window of 10 s.
    run_for(Duration::from_secs(11));
    let quick_check = ["--built-in", "quick-check"];

    // All Cores for 15 minutes, from its setup page: no warning of load or of a run.
    view.open_test(Kind::AllCores);
    until(Duration::from_secs(10), "the setup page", || {
        window.setup_page().is_some()
    });
    let page = window.setup_page().expect("the setup page");
    let run = page.run_row();
    let fifteen = (0..run.model().map_or(0, |model| model.n_items()))
        .find(|&index| {
            run.model()
                .and_then(|model| model.item(index))
                .and_downcast::<gtk::StringObject>()
                .is_some_and(|item| item.string() == "For 15 minutes")
        })
        .expect("\"For 15 minutes\"");
    run.set_selected(fifteen);
    WidgetExt::activate_action(&page, "setup.start", None).expect("Start");
    let all_cores = window_start(&window);
    let cli = dry_run(
        &harness,
        &["all-cores", "--minutes", "15"],
        safety(&all_cores),
    );
    assert_eq!(request(&all_cores), request(&cli));
    assert_eq!(
        request(&cli).pointer("/sensors/pinned/0/driver"),
        Some(&Value::from("cautes-check")),
        "the request carries the pin: {cli}"
    );
    for line in [&all_cores, &cli] {
        assert!(
            !warns(line, "busy") && !warns(line, "already_running"),
            "{line}"
        );
    }
    window.show_base();

    // The Quick Check, from Ctrl+Return.
    // Pressed twice: the second is ignored while the first is prepared, so one alert at most.
    WidgetExt::activate_action(&window, "win.start-quick-check", None).expect("Ctrl+Return");
    WidgetExt::activate_action(&window, "win.start-quick-check", None).expect("Ctrl+Return");
    let quick = window_start(&window);
    close_start_alert(&window, &quick);
    run_for(Duration::from_millis(500));
    assert!(window.visible_dialog().is_none(), "a second alert");
    let cli = dry_run(&harness, &quick_check, safety(&quick));
    assert_eq!(request(&quick), request(&cli));
    for line in [&quick, &cli] {
        assert!(
            !warns(line, "busy") && !warns(line, "already_running"),
            "{line}"
        );
    }

    a_loaded_machine_and_a_run_in_progress_warn_in_both(&window, &harness, &runtime, &quick);
    window.destroy();
}

/// Busy loops warn in both, a run lock taken while the alert is open refuses the start, and a run
/// in progress warns in both and leaves the alert without "Start Anyway".
fn a_loaded_machine_and_a_run_in_progress_warn_in_both(
    window: &Window,
    harness: &Harness<'_>,
    runtime: &Path,
    quick: &Value,
) {
    let view = window.test_view();
    let quick_check = ["--built-in", "quick-check"];
    // Other programs load the processor: both see it.
    let busy = Busy::start();
    run_for(Duration::from_secs(11));
    let cli = dry_run(harness, &quick_check, safety(quick));
    view.start_sequence(Sequence::quick_check());
    let loaded = window_start(window);
    assert!(
        warns(&loaded, "busy") && warns(&cli, "busy"),
        "{loaded} {cli}"
    );
    // A run that begins while the alert is open refuses the start.
    let alert_dialog = alert(window);
    let lock = ActiveRun::acquire(runtime).expect("the run lock");
    alert_dialog.emit_by_name::<()>("response", &[&"start"]);
    alert_dialog.close();
    until(Duration::from_secs(5), "the toast", || {
        window.last_toast().is_some_and(|toast| {
            toast.title().as_deref() == Some(words::already_running().as_str())
        })
    });
    drop(busy);

    // A run in progress: both see it, and the alert cannot start.
    let cli = dry_run(harness, &quick_check, safety(quick));
    view.start_sequence(Sequence::quick_check());
    let locked = window_start(window);
    assert!(
        warns(&locked, "already_running") && warns(&cli, "already_running"),
        "{locked} {cli}"
    );
    assert!(
        !alert(window).is_response_enabled("start"),
        "Start Anyway is disabled"
    );
    close_alert(window);
    drop(lock);
}
