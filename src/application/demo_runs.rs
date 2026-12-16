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

//! The demo's states and scripted runs on the application's side (ui.md, "The states of the
//! review controls"): applying a state or a machine, which first lets the scripted run that plays
//! go and waits for its record's writer, then reseeds the history and starts the state's run; the
//! starts made in the demo, played as scripts; and what the review controls simulate.

use std::{
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
    time::Duration,
};

use adw::prelude::*;
use gtk::{
    gio,
    glib::{self, clone},
    subclass::prelude::*,
};

use engine::{
    record::WriterDone,
    session::{Request, SensorChoice},
};

use super::Application;
use crate::{
    config,
    demo::{
        self, Case, Machine, State,
        player::{Command, Control, DemoClock, Player, Playing},
        script::Scenario,
        seed,
        simulate::{self, Effect, Live, Simulated},
    },
    machine_source::MachineSource,
    run::Runner,
    sensor_settings::SensorSettings,
    settings, time,
    window::Window,
};

/// How often the demo looks whether the run that plays has ended.
const RUN_POLL: Duration = Duration::from_millis(20);

/// How long the interactive demo leaves its window hidden: no tray host serves its icon, so nothing
/// else leads back to it.
const HIDDEN_FOR: Duration = Duration::from_secs(5);

impl Application {
    /// The scripted run that plays, if any.
    pub(crate) fn demo_playing(&self) -> Option<Playing> {
        self.imp()
            .demo
            .get()
            .and_then(|demo| demo.playing.borrow().clone())
            .filter(|playing| playing.run == self.stress_run().number())
    }

    /// Lets the run that plays go at once, its record left without a result, and waits until its
    /// session returned and its record's writer has exited: the directory can then be removed.
    async fn let_run_go(&self) {
        let run = self.stress_run();
        if run.busy() {
            match self.demo_playing() {
                Some(playing) => playing.control.send(Command::Discard),
                None => run.stop(engine::session::StopRequest::User),
            }
        }
        while self.stress_run().busy() {
            glib::timeout_future(RUN_POLL).await;
        }
        self.keep_writer();
    }

    /// Moves the writer of the run that went, if no one took it yet, to the writers the next
    /// reseeding waits for: every choice that let the run go, stale or not, finds it there.
    fn keep_writer(&self) {
        if let Some(demo) = self.imp().demo.get()
            && let Some(writer) = self.stress_run().take_writer()
        {
            demo.writers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(writer);
        }
    }

    /// Waits, off the main thread and under the reseeding lock, for the writers of the runs let go.
    async fn wait_for_writers(&self) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let writers = Arc::clone(&demo.writers);
        let reseeding = Arc::clone(&demo.reseeding);
        let waited = gio::spawn_blocking(move || {
            let _writing = reseeding.lock().unwrap_or_else(PoisonError::into_inner);
            wait_writers(&writers);
        })
        .await;
        if waited.is_err() {
            tracing::error!("Demo: waiting for the record's writers panicked");
        }
    }

    /// Applies the state of the review controls on their machine (ui.md, "The states of the review
    /// controls"): the base every state starts from; then, off the main thread, once the run that
    /// plays has gone and its record is written, the history and the state's run.
    pub(super) fn apply_demo_state(&self) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let state = demo.controls.state_value();
        let case = demo.controls.case_value();
        demo.applied.set(None);
        let machine = state.machine(demo.controls.machine_value());
        let preferences = self.demo_base(state, machine, case);
        let ticket = demo.tickets.issue();
        demo.latest.store(ticket, Ordering::Release);
        glib::spawn_future_local(clone!(
            #[weak(rename_to = app)]
            self,
            async move {
                app.let_run_go().await;
                let Some(demo) = app.imp().demo.get() else {
                    return;
                };
                // A later choice was made meanwhile: it applies, this one does not.
                if demo.latest.load(Ordering::Acquire) != ticket {
                    return;
                }
                let latest = Arc::clone(&demo.latest);
                let reseeding = Arc::clone(&demo.reseeding);
                let writers = Arc::clone(&demo.writers);
                let recording = demo.session.recording(machine);
                let runs = app.paths().runs.clone();
                let now_ms = u64::try_from(time::now().as_millisecond()).unwrap_or_default();
                let speed = demo.controls.speed();
                let paused = demo.capture.is_some();
                // The pins and the derived pair of the sensor settings, once they are read; until
                // then the machine's default pins.
                let choice = app.sensor_settings().map(|settings| settings.choice());
                let seeded = gio::spawn_blocking(move || {
                    // One job at a time, and only the last chosen: an older one never removes or
                    // writes what a newer one wrote.
                    let _writing = reseeding.lock().unwrap_or_else(PoisonError::into_inner);
                    // Every writer of a run let go, whichever choice took it, has exited before
                    // the directory is removed.
                    wait_writers(&writers);
                    if latest.load(Ordering::Acquire) != ticket {
                        return Ok(None);
                    }
                    let root = demo::load(&recording)?;
                    let snapshot = machine::Snapshot::read(&root);
                    let choice = choice.unwrap_or_else(|| default_choice(machine, &snapshot));
                    let mut seeded = if state == State::FIRST_START {
                        Vec::new()
                    } else {
                        seed::history(machine, now_ms)
                    };
                    if state == State::INTERRUPTED {
                        seeded.insert(0, seed::interrupted(machine, now_ms));
                    }
                    let private = demo::private::private(machine, &snapshot);
                    seed::write_runs(&runs, machine, &snapshot, &seeded, &choice, &private)
                        .map_err(|error| format!("the history could not be written: {error}"))?;
                    let safety = preferences.resolve_on(&snapshot.sensors);
                    let player =
                        Scenario::of_state(state, machine, case, &snapshot, safety, choice, now_ms)
                            .map(|scenario| {
                                let clock = DemoClock::new(scenario.moment, speed, paused);
                                Player::new(
                                    scenario,
                                    machine,
                                    &snapshot,
                                    runs,
                                    Arc::new(Control::new(clock)),
                                )
                            });
                    Ok::<_, String>(Some((root, player)))
                })
                .await;
                if !demo.tickets.accept(ticket) {
                    return;
                }
                match seeded {
                    Ok(Ok(None)) => {}
                    Ok(Ok(Some((root, player)))) => {
                        app.reread_history();
                        if let Some(conditions) = app.conditions() {
                            conditions.set_source(Arc::new(MachineSource::demo(
                                root,
                                machine,
                                demo.session.switches(),
                            )));
                        }
                        // A start made meanwhile came later: it plays, this run does not.
                        if let Some(player) = player
                            && demo.latest.load(Ordering::Acquire) == ticket
                        {
                            app.play(player);
                        }
                        demo.applied.set(Some((machine, state)));
                        demo.applied_case.set(case);
                        app.open_state_page(state, machine);
                        if state.closes_window() {
                            app.close_when_stoppable(ticket);
                        }
                        tracing::debug!("Demo: “{}” applied on {}", state.title(), machine.title());
                        demo.controls.emit_by_name::<()>("applied", &[]);
                    }
                    Ok(Err(error)) => tracing::error!("Demo: {error}"),
                    Err(_) => tracing::error!("Demo: applying the state panicked"),
                }
            }
        ));
    }

    /// The base every state starts from: the window shown on the Test view's main page, no close
    /// attempt and no notification left, no warning condition but the state's, the desktop's
    /// switches on but state 17's tray, the close preference and the temperature stop at their
    /// defaults (the stop on at 90 °C for state 12 on A, ui.md 731), no card dismissed; the safety
    /// preferences then.
    fn demo_base(&self, state: State, machine: Machine, case: Case) -> crate::start::Preferences {
        self.call_off_close();
        if self
            .main_window()
            .is_some_and(|window| !window.is_visible())
        {
            self.show_window(super::Withdraw::KeepsTesting);
        }
        self.withdraw_notifications();
        // Before the state's run takes its pins and derived pair.
        self.apply_demo_sensors(case);
        if let Some(demo) = self.imp().demo.get() {
            // The switches of the state, "On Battery" among them, are not a switch to battery
            // in the run that is let go.
            demo.switching_battery.set(true);
            demo.controls.clear_switches();
            for switch in state.switches(machine) {
                demo.controls.turn_on(switch);
            }
            demo.switching_battery.set(false);
            demo.controls.set_tray_available(state.tray_available());
            demo.controls.set_background_allowed(true);
        }
        let settings = gio::Settings::new(config::APP_ID);
        settings.reset(settings::CLOSE_DURING_TEST);
        settings.reset(settings::DISMISSED_INTERRUPTED_RUN);
        settings.reset(settings::TEMPERATURE_STOP);
        settings.reset(settings::TEMPERATURE_LIMIT);
        if state.number() == 13 && machine == Machine::Desktop {
            let set = settings::set_temperature_stop(&settings, settings::TemperatureStop::On)
                .and_then(|()| settings::set_temperature_limit(&settings, 90.0));
            if let Err(error) = set {
                tracing::error!("Demo: the temperature stop could not be set: {error}");
            }
        }
        for window in self.windows() {
            if let Some(window) = window.downcast_ref::<Window>() {
                window.show_base();
                // The run of the state before leaves the view; the state's own run shows.
                window.test_view().dismiss_run();
            }
        }
        settings::preferences(&settings)
    }

    /// Sets the sensor settings of `case` (`Case::edits_sensors`): derived power set up on A, or
    /// A's "CPU Fan" hidden and "Show Hidden Sensors" on; what the case before set is undone
    /// first, by a reset to the initial pins and derived power turned off. Settings a reviewer
    /// changed by hand stay while no such case comes or goes. Before the sensor settings are read,
    /// nothing changes: they apply the case once read.
    pub(super) fn apply_demo_sensors(&self, case: Case) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let wanted = if case.edits_sensors() {
            case
        } else {
            Case::Plain
        };
        let current = demo.sensor_case.get();
        if current == wanted {
            return;
        }
        let cases = demo.sensor_cases.borrow().clone();
        if self.sensor_settings().is_none() || (wanted != Case::Plain && cases.is_none()) {
            return;
        }
        if current != Case::Plain {
            self.reset_sensor_settings();
            self.edit_sensor_settings(SensorSettings::turn_off_derived);
        }
        if let Some(cases) = cases {
            match wanted {
                Case::DerivedPower => {
                    self.edit_sensor_settings(|settings| settings.set_derived(cases.derived));
                }
                Case::HiddenFan => {
                    self.edit_sensor_settings(|settings| settings.hide(&cases.hidden));
                }
                Case::Plain | Case::MemoryErrors | Case::StartFailed | Case::LoadAndIdle => {}
            }
        }
        if current == Case::HiddenFan || wanted == Case::HiddenFan {
            for window in self.windows() {
                if let Some(window) = window.downcast_ref::<Window>() {
                    window.set_show_hidden(wanted == Case::HiddenFan);
                }
            }
        }
        demo.sensor_case.set(wanted);
    }

    /// Whether the sensor settings are those of the case chosen, for the capture.
    pub(crate) fn demo_sensors_applied(&self) -> bool {
        self.imp().demo.get().is_some_and(|demo| {
            let case = demo.controls.case_value();
            demo.sensor_case.get()
                == if case.edits_sensors() {
                    case
                } else {
                    Case::Plain
                }
        })
    }

    /// States 16 and 17 close the window once the run of `ticket` stands at its moment, where it
    /// can be stopped, as the reviewer would, so that "Cautes Keeps Testing" offers "Stop Test":
    /// hidden with a tray, the alert "A Test Is Running" without one. A later choice made meanwhile
    /// closes nothing.
    fn close_when_stoppable(&self, ticket: u64) {
        glib::spawn_future_local(clone!(
            #[weak(rename_to = app)]
            self,
            async move {
                let current = |app: &Self| {
                    app.imp()
                        .demo
                        .get()
                        .is_some_and(|demo| demo.latest.load(Ordering::Acquire) == ticket)
                };
                let ready = |app: &Self| {
                    app.stress_run().stoppable()
                        && app.demo_run_at_moment()
                        && app.main_window().is_some()
                };
                while current(&app) && app.stress_run().busy() && !ready(&app) {
                    glib::timeout_future(RUN_POLL).await;
                }
                if !current(&app) || !ready(&app) {
                    return;
                }
                if let Some(window) = app.main_window().filter(WidgetExt::is_visible) {
                    window.close();
                }
            }
        ));
    }

    /// "Window and Desktop": the desktop that the close decisions, the tray and Preferences see,
    /// and "Close the Window", the window's close button while it is shown.
    pub(super) fn setup_demo_desktop(&self, controls: &demo::controls::Demo) {
        self.demo_tray_changed(controls.tray_available());
        controls.connect_notify_local(
            Some("tray-available"),
            clone!(
                #[weak(rename_to = app)]
                self,
                move |controls, _| app.demo_tray_changed(controls.tray_available())
            ),
        );
        controls.connect_notify_local(
            Some("background-allowed"),
            clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| app.desktop_changed()
            ),
        );
        let close = gio::ActionEntry::builder("demo-close-window")
            .activate(|app: &Self, _, _| {
                if let Some(window) = app.main_window().filter(WidgetExt::is_visible) {
                    window.close();
                }
            })
            .build();
        self.add_action_entries([close]);
    }

    /// "Close the Window" is there while the window is shown (ui.md, "Window and Desktop").
    pub(super) fn follow_window_for_demo(&self, window: &Window) {
        if self.demo_controls().is_none() {
            return;
        }
        let follow = clone!(
            #[weak(rename_to = app)]
            self,
            move |window: &Window| {
                if let Some(action) = app
                    .lookup_action("demo-close-window")
                    .and_downcast::<gio::SimpleAction>()
                {
                    action.set_enabled(window.is_visible());
                }
            }
        );
        follow(window);
        window.connect_visible_notify(follow);
        // The interactive demo's tray is a model no host serves, and the demo is not the single
        // instance, so a second launch cannot reach it: a hidden window comes back by itself. The
        // capture and the checks drive the tray through the code.
        if cfg!(test) || self.capture().is_some() {
            return;
        }
        window.connect_visible_notify(clone!(
            #[weak(rename_to = app)]
            self,
            move |window| {
                if window.is_visible() {
                    return;
                }
                glib::timeout_add_local_once(
                    HIDDEN_FOR,
                    clone!(
                        #[weak]
                        app,
                        #[weak]
                        window,
                        move || {
                            if !window.is_visible() && app.main_window().as_ref() == Some(&window) {
                                app.show_window(super::Withdraw::KeepsTesting);
                                app.demo_note(
                                    "No tray serves the demo's icon, so the hidden window is shown again.",
                                );
                            }
                        }
                    ),
                );
            }
        ));
    }

    /// Shows the view of `--view` and opens the result page of `--result` and the dialog of
    /// `--dialog`, if any.
    fn open_demo_page(&self) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let args = demo.session.args();
        if args.view == demo::View::Test && args.result.is_none() && args.dialog.is_none() {
            return;
        }
        if let Some(window) = self.active_window().and_downcast::<Window>() {
            demo::pages::open(self, &window, args);
        }
    }

    /// The case `Case::StartFailed`: an installed engine failed to launch, as the session tells
    /// it (`StartError::Start`), so every window shows the alert "The test could not be
    /// started".
    pub(crate) fn demo_start_failed(&self) {
        let reason = std::io::Error::from(std::io::ErrorKind::PermissionDenied).to_string();
        let body = crate::words::run::verdict::start_failed_body(None, &reason);
        for window in self.windows() {
            if let Some(window) = window.downcast_ref::<Window>() {
                window.alert_start_failed(&body);
            }
        }
    }

    /// Plays `player` as the application's run.
    fn play(&self, player: Player) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let title = player.title().to_owned();
        let playing = player.playing();
        // The writer of the run before, if it still writes, is waited for by the next reseeding.
        self.keep_writer();
        if self
            .stress_run()
            .start_runner(&title, Runner::Player(Box::new(player)))
        {
            demo.playing.replace(Some(Playing {
                run: self.stress_run().number(),
                ..playing
            }));
        } else {
            tracing::error!("Demo: a run was still busy when “{title}” was to play");
        }
    }

    /// Opens the page a demo state shows over the main page on `machine`: a setup page, or the
    /// page of the user's "Curve Tuning"; and, after the first state, the view, the result page
    /// and the dialog of `--view`, `--result` and `--dialog`.
    fn open_state_page(&self, state: State, machine: Machine) {
        if let Some(demo) = self.imp().demo.get()
            && demo.capture.is_none()
            && !demo.page_opened.replace(true)
        {
            self.open_demo_page();
        }
        let sequence = state.shows_sequence().then(|| {
            crate::test_view_model::SequenceId::File(
                self.paths().sequences.join(seed::CURVE_TUNING_FILE),
            )
            .to_target()
        });
        for window in self.windows() {
            if let Some(window) = window.downcast_ref::<Window>() {
                if let Some(kind) = state.setup_kind_on(machine) {
                    window.test_view().open_test(kind);
                }
                if let Some(target) = &sequence {
                    window.test_view().open_sequence(target);
                }
            }
        }
        if self
            .imp()
            .demo
            .get()
            .is_some_and(|demo| demo.applied_case.get() == Case::StartFailed)
        {
            self.demo_start_failed();
        }
    }

    /// Starts `request`, a start made in the demo, as a script on the machine of `source`, from
    /// its beginning; false when a run is busy. The start is a choice like a state: it takes a
    /// ticket, so a later choice drops it and it drops an earlier one still being applied, and it
    /// is prepared after any reseeding already writing.
    pub(crate) fn start_demo_request(&self, request: Request, source: Arc<MachineSource>) -> bool {
        let Some(demo) = self.imp().demo.get() else {
            return false;
        };
        if self.stress_run().busy() {
            return false;
        }
        let Some((machine, _)) = source.demo_switches() else {
            return false;
        };
        let runs = self.paths().runs.clone();
        let speed = demo.controls.speed();
        let ticket = demo.tickets.issue();
        demo.latest.store(ticket, Ordering::Release);
        let latest = Arc::clone(&demo.latest);
        let reseeding = Arc::clone(&demo.reseeding);
        glib::spawn_future_local(clone!(
            #[weak(rename_to = app)]
            self,
            async move {
                let made = gio::spawn_blocking(move || {
                    let _writing = reseeding.lock().unwrap_or_else(PoisonError::into_inner);
                    if latest.load(Ordering::Acquire) != ticket {
                        return None;
                    }
                    let snapshot = source.facts().snapshot;
                    let scenario = Scenario::of_request(&request, &snapshot);
                    let clock = DemoClock::new(Duration::ZERO, speed, false);
                    Some(Player::new(
                        scenario,
                        machine,
                        &snapshot,
                        runs,
                        Arc::new(Control::new(clock)),
                    ))
                })
                .await;
                let Some(demo) = app.imp().demo.get() else {
                    return;
                };
                match made {
                    Ok(Some(player))
                        if demo.tickets.accept(ticket)
                            && demo.latest.load(Ordering::Acquire) == ticket
                            && !app.stress_run().busy() =>
                    {
                        app.play(player);
                    }
                    Ok(_) => tracing::info!("Demo: a later choice or a run came first"),
                    Err(_) => tracing::error!("Demo: preparing the scripted run panicked"),
                }
            }
        ));
        true
    }

    /// Changes the speed of the run that plays.
    pub(super) fn demo_speed_changed(&self) {
        let Some(speed) = self.demo_controls().map(demo::controls::Demo::speed) else {
            return;
        };
        if let Some(playing) = self.demo_playing() {
            playing.control.clock().set_speed(speed);
        }
    }

    /// "On Battery" was turned on: while a run lives, as a switch to battery (ui.md 848).
    pub(super) fn demo_on_battery_changed(&self) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        if demo.controls.on_battery() && !demo.switching_battery.get() && self.stress_run().busy() {
            self.simulate(Simulated::Battery);
        }
    }

    /// What the review controls simulate in the run of the shown machine (ui.md 820 to 863): the
    /// line that says why nothing happened, or what happened, as a toast.
    pub(crate) fn simulate(&self, simulated: Simulated) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let playing = self.demo_playing().filter(|_| self.stress_run().busy());
        let machine = playing
            .as_ref()
            .map_or_else(|| demo.controls.machine_value(), |playing| playing.machine);
        let checked = self.stress_run().with_state(|state| {
            let live = playing.as_ref().zip(state).map(|(playing, state)| Live {
                state,
                limit: playing.limit,
                stop_on_battery: playing.stop_on_battery,
            });
            let has_temperature = playing
                .as_ref()
                .is_some_and(|playing| playing.has_temperature);
            simulate::check(simulated, machine, has_temperature, live)
        });
        let (Ok(effect), Some(playing)) = (checked.clone(), playing) else {
            if let Err(note) = checked {
                self.demo_note(note);
            }
            return;
        };
        if simulated == Simulated::Battery && !demo.controls.on_battery() {
            demo.switching_battery.set(true);
            demo.controls.set_on_battery(true);
            demo.switching_battery.set(false);
        }
        playing.control.send(Command::Simulate(simulated));
        match effect {
            Effect::Event(engine::supervisor::EventKind::SwitchedToBattery) => {
                self.demo_note(simulate::BATTERY_GOES_ON);
            }
            Effect::Freeze => {
                glib::spawn_future_local(clone!(
                    #[weak(rename_to = app)]
                    self,
                    async move {
                        app.let_run_go().await;
                        app.wait_for_writers().await;
                        app.after_freeze();
                    }
                ));
            }
            Effect::Event(_) | Effect::Abort(_) => {}
        }
    }

    /// The machine froze and restarted: the window is shown, with the chooser and the card for the
    /// run that did not finish, no alert open and no notification left (ui.md, "Safety Stops and
    /// Failures").
    fn after_freeze(&self) {
        self.call_off_close();
        self.show_window(super::Withdraw::KeepsTesting);
        self.withdraw_notifications();
        for window in self.windows() {
            if let Some(window) = window.downcast_ref::<Window>() {
                window.close_dialog();
                window.show_base();
                window.present();
                window.test_view().refresh();
            }
        }
        self.demo_note(simulate::FROZEN);
    }

    /// The review panel's line, shown as a toast: the demo speaks English only.
    fn demo_note(&self, note: &str) {
        tracing::info!("Demo: {note}");
        for window in self.windows() {
            if let Some(window) = window.downcast_ref::<Window>() {
                window.toast(note);
            }
        }
    }

    /// Whether the run of a demo state stands at its moment: the scripted run that plays is the
    /// application's run, and the reducer has handed on every sample up to the moment (its end
    /// too, for a state that shows a finished run). The capture's readiness.
    pub(crate) fn demo_run_at_moment(&self) -> bool {
        let Some(playing) = self.demo_playing() else {
            return false;
        };
        let run = self.stress_run();
        let samples = run.snapshot().samples;
        let ended = run.lifecycle() == crate::run::Lifecycle::Ended;
        samples >= playing.samples_at_moment && (ended || !playing.ends_by_moment)
    }
}

/// Waits for every writer in `writers`: called under the reseeding lock, off the main thread.
fn wait_writers(writers: &Mutex<Vec<WriterDone>>) {
    let waiting = std::mem::take(&mut *writers.lock().unwrap_or_else(PoisonError::into_inner));
    for writer in waiting {
        writer.wait();
    }
}

/// The pins of `machine`'s recording `snapshot`, without derived power: what the demo starts with
/// until the sensor settings are read.
fn default_choice(machine: Machine, snapshot: &machine::Snapshot) -> SensorChoice {
    SensorChoice {
        pinned: demo::pins::pins_of(machine, snapshot),
        derived: None,
    }
}
