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

//! The bridge from `engine::session` to the window (architecture.md, "State in the application"):
//! `StressRun`, owned by the application, the one place a run lives. A start takes a new run
//! number, builds what runs off the main thread and moves it to a thread "cautes-run"; a reducer
//! thread sends the main loop every event that changes state at once and the reduced samples at
//! most once a second ([`reduce`]); the main side applies them to a `RunState` and keeps the
//! latest snapshot, and drops a message of an earlier run. The run ends when the session returns,
//! not at its last event.

mod end;
mod outline;
mod reduce;
mod replay;
mod runner;
#[cfg(test)]
mod tests;
mod token;

use std::sync::Arc;

use engine::{
    inventory::Inventory,
    record::WriterDone,
    safety,
    session::{Environment, Planned, Request, Stop, StopRequest},
    state::{ErrorEntry, RunState, Setup},
    supervisor::{Bounds, RunEvent},
};
use gtk::{
    gio,
    glib::{self, clone},
    prelude::*,
    subclass::prelude::*,
};
use machine::time::SystemClock;

pub(crate) use end::{End, of as end_of};
pub(crate) use outline::{Outline, StepOutline};
#[cfg(test)]
pub(crate) use reduce::CpuLatest;
#[cfg(test)]
pub(crate) use reduce::Reducer;
#[cfg(test)]
pub(crate) use reduce::Throttled;
pub(crate) use reduce::{Band, BandLabel, Line, Series, Snapshot, Statistic};
pub(crate) use replay::{Notes, Past, replay};
pub(crate) use runner::{Play, Returned, Runner};
pub(crate) use token::RunToken;

use crate::{
    machine_source::MachineSource, paths::Paths, run_view_model::map::MapFrame, start,
    words::run::verdict,
};

/// Where a run is in its life, apart from its phase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, glib::Enum)]
#[enum_type(name = "StressRunLifecycle")]
pub enum Lifecycle {
    /// No run, or one that was refused.
    #[default]
    Idle,
    /// A start is being prepared.
    Starting,
    /// The session runs.
    Live,
    /// The run is over or stopping and the session has not returned yet: it stops its engines,
    /// saves its record, releases its lock.
    Ending,
    /// The session returned.
    Ended,
}

impl Lifecycle {
    /// From a start until the session returned: nothing else may start (rule 20).
    pub(crate) const fn busy(self) -> bool {
        matches!(self, Self::Starting | Self::Live | Self::Ending)
    }
}

// The derive of glib::Properties names its generated values with one letter.
#[expect(
    clippy::min_ident_chars,
    reason = "glib::Properties generates single-letter bindings that no attribute here can rename"
)]
mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        sync::{Arc, LazyLock},
    };

    use engine::{record::WriterDone, session::Stop, state::RunState};
    use gtk::{
        gio, glib,
        glib::{prelude::*, subclass::Signal},
        subclass::prelude::*,
    };

    use super::{End, Lifecycle, Snapshot};

    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::StressRun)]
    pub struct StressRun {
        /// Where the run is in its life.
        #[property(get, builder(Lifecycle::default()))]
        pub(super) lifecycle: Cell<Lifecycle>,
        /// The run's title: the test's or the sequence's.
        #[property(get)]
        pub(super) title: RefCell<String>,
        /// The time into the run, in whole seconds.
        #[property(get)]
        pub(super) elapsed: Cell<u64>,
        /// The errors found so far.
        #[property(get)]
        pub(super) errors: Cell<u64>,
        /// The application's number of the current run, from 1.
        pub(super) number: Cell<u64>,
        /// The current run's stop.
        pub(super) stop: RefCell<Option<Arc<Stop>>>,
        /// The current run's state.
        pub(super) state: RefCell<Option<RunState>>,
        /// The latest reduced data.
        pub(super) snapshot: RefCell<Snapshot>,
        /// How the last run ended.
        pub(super) end: RefCell<Option<End>>,
        /// The last record's writer.
        pub(super) writer: RefCell<Option<WriterDone>>,
        /// The errors kept with their details, oldest first, as `glib::BoxedAnyObject`s of
        /// `ErrorEntry`.
        pub(super) error_list: OnceCell<gio::ListStore>,
        /// The event log, oldest first, as `glib::BoxedAnyObject`s of `LogEntry`.
        pub(super) event_list: OnceCell<gio::ListStore>,
        /// The log lines the list shows: kept and dropped.
        pub(super) logged: Cell<(usize, u64)>,
        /// The step a live sequence is in, for a start that fails after it went live.
        pub(super) titles: RefCell<Vec<String>>,
        /// What the window tells about the current run beyond its setup.
        pub(super) outline: RefCell<super::Outline>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StressRun {
        const NAME: &'static str = "StressRun";
        type Type = super::StressRun;
    }

    #[glib::derived_properties]
    impl ObjectImpl for StressRun {
        fn signals() -> &'static [Signal] {
            static SIGNALS: LazyLock<Vec<Signal>> = LazyLock::new(|| {
                vec![
                    // The state or the snapshot changed.
                    Signal::builder("changed").build(),
                    // The session returned: `end` tells how.
                    Signal::builder("ended").build(),
                    // The run's first error, once a run, its lists brought up to it: a
                    // `glib::BoxedAnyObject` of its `ErrorEntry`.
                    Signal::builder("first-error")
                        .param_types([glib::BoxedAnyObject::static_type()])
                        .build(),
                ]
            });
            SIGNALS.as_ref()
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.error_list
                .set(gio::ListStore::new::<glib::BoxedAnyObject>())
                .ok();
            self.event_list
                .set(gio::ListStore::new::<glib::BoxedAnyObject>())
                .ok();
        }
    }
}

glib::wrapper! {
    /// The run of the application.
    pub struct StressRun(ObjectSubclass<imp::StressRun>);
}

impl Default for StressRun {
    fn default() -> Self {
        Self::new()
    }
}

impl StressRun {
    /// No run yet.
    pub(crate) fn new() -> Self {
        glib::Object::new()
    }

    /// Whether a run is starting, live or ending.
    pub(crate) fn busy(&self) -> bool {
        self.lifecycle().busy()
    }

    /// Takes the last record's writer, to wait for it before its directory is reused or deleted;
    /// none when it was taken, or no run returned one.
    pub(crate) fn take_writer(&self) -> Option<WriterDone> {
        self.imp().writer.take()
    }

    /// The current run's number; 0 before the first.
    pub(crate) fn number(&self) -> u64 {
        self.imp().number.get()
    }

    /// The current run's identity across processes; none before the first run.
    pub(crate) fn token(&self) -> Option<RunToken> {
        let number = self.number();
        (number > 0).then(|| RunToken::of(number))
    }

    /// The errors, a list of `glib::BoxedAnyObject`s of `engine::state::ErrorEntry`.
    pub(crate) fn error_list(&self) -> gio::ListStore {
        self.imp()
            .error_list
            .get()
            .cloned()
            .unwrap_or_else(gio::ListStore::new::<glib::BoxedAnyObject>)
    }

    /// The event log, a list of `glib::BoxedAnyObject`s of `engine::state::LogEntry`.
    pub(crate) fn event_list(&self) -> gio::ListStore {
        self.imp()
            .event_list
            .get()
            .cloned()
            .unwrap_or_else(gio::ListStore::new::<glib::BoxedAnyObject>)
    }

    /// Reads the current run's state.
    pub(crate) fn with_state<T>(&self, read: impl FnOnce(Option<&RunState>) -> T) -> T {
        read(self.imp().state.borrow().as_ref())
    }

    /// The latest reduced data.
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.imp().snapshot.borrow().clone()
    }

    /// Reads the latest reduced data without copying it.
    pub(crate) fn with_snapshot<T>(&self, read: impl FnOnce(&Snapshot) -> T) -> T {
        read(&self.imp().snapshot.borrow())
    }

    /// Reads what the window tells about the current run.
    pub(crate) fn with_outline<T>(&self, read: impl FnOnce(&Outline) -> T) -> T {
        read(&self.imp().outline.borrow())
    }

    /// How the last run ended.
    pub(crate) fn end(&self) -> Option<End> {
        self.imp().end.borrow().clone()
    }

    /// Asks the current run to stop; the first request is the one it logs.
    pub(crate) fn stop(&self, request: StopRequest) {
        if let Some(stop) = self.imp().stop.borrow().as_ref() {
            stop.request(request);
        }
    }

    /// Starts `request` on the machine of `source`, with the files of `paths`: the plan and the
    /// environment are made off the main thread. Refused, touching nothing, while a run is busy.
    pub(crate) fn start(&self, request: Request, source: Arc<MachineSource>, paths: Paths) -> bool {
        if self.busy() {
            return false;
        }
        self.begin(&request.title);
        let number = self.number();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = run)]
            self,
            async move {
                let made =
                    gio::spawn_blocking(move || session_runner(&request, &source, &paths)).await;
                if run.number() != number {
                    return;
                }
                match made {
                    Ok(Ok(runner)) => run.go(runner),
                    Ok(Err(reason)) => run.finish(End::Failed(reason)),
                    Err(_) => {
                        tracing::error!("Preparing the run panicked");
                        run.finish(End::Lost);
                    }
                }
            }
        ));
        true
    }

    /// Starts `runner` as it is: the demo's scripts and the tests. Refused, touching nothing,
    /// while a run is busy.
    pub(crate) fn start_runner(&self, title: &str, runner: Runner) -> bool {
        if self.busy() {
            return false;
        }
        self.begin(title);
        self.go(runner);
        true
    }

    /// A new run number, a new stop and a run that is starting.
    fn begin(&self, title: &str) {
        let imp = self.imp();
        imp.number.set(imp.number.get() + 1);
        imp.stop.replace(Some(Arc::new(Stop::new())));
        imp.state.replace(None);
        imp.snapshot.replace(Snapshot::default());
        imp.end.replace(None);
        imp.title.replace(title.to_owned());
        imp.titles.replace(Vec::new());
        imp.outline.replace(Outline::default());
        imp.logged.set((0, 0));
        imp.elapsed.set(0);
        imp.errors.set(0);
        self.error_list().remove_all();
        self.event_list().remove_all();
        self.set_lifecycle(Lifecycle::Starting);
        self.notify_title();
        self.notify_elapsed();
        self.notify_errors();
    }

    /// Runs `runner` as the current run, its messages read on the main loop.
    fn go(&self, runner: Runner) {
        let imp = self.imp();
        let number = self.number();
        let setup = runner.setup();
        let outline = runner.outline();
        let efficiency = outline
            .map
            .as_deref()
            .map(MapFrame::efficiency)
            .unwrap_or_default();
        let sensors = outline.sensors.clone();
        imp.outline.replace(outline);
        imp.titles.replace(
            setup
                .steps
                .iter()
                .map(|step| crate::words::kinds::title(step.kind))
                .collect(),
        );
        imp.state.replace(Some(RunState::new(setup)));
        let Some(stop) = imp.stop.borrow().clone() else {
            return;
        };
        let (sender, receiver) = async_channel::unbounded();
        let started = runner::start(
            number,
            runner,
            efficiency,
            sensors.as_ref(),
            stop,
            move |message| sender.send_blocking(message).is_ok(),
        );
        if let Err(error) = started {
            tracing::error!("The run's threads could not be started: {error}");
            self.finish(End::Failed(verdict::start_failed_body(
                None,
                &error.to_string(),
            )));
            return;
        }
        self.listen(number, receiver);
    }

    /// Reads the messages of run `number` on the main loop. A channel that closes before the end
    /// (the reducer panicked) ends the run as lost, so nothing waits for it for ever.
    fn listen(&self, number: u64, receiver: async_channel::Receiver<reduce::Message>) {
        glib::spawn_future_local(clone!(
            #[weak(rename_to = run)]
            self,
            async move {
                while let Ok(message) = receiver.recv().await {
                    if !run.receive(message) {
                        return;
                    }
                }
                if run.number() == number && run.busy() {
                    tracing::error!("The run's messages ended before its end");
                    run.finish(End::Lost);
                }
            }
        ));
    }

    /// Takes one message; false once the run has ended. A message of an earlier run is dropped.
    pub(crate) fn receive(&self, message: reduce::Message) -> bool {
        if message.run != self.number() {
            return message.run > self.number();
        }
        match message.body {
            reduce::Body::Event(event) => {
                self.apply(&event);
                true
            }
            reduce::Body::Snapshot(snapshot) => {
                self.take_snapshot(*snapshot);
                true
            }
            reduce::Body::Ended(snapshot, returned) => {
                self.take_snapshot(*snapshot);
                let end = if let Some(returned) = returned {
                    match *returned {
                        Returned::Session(returned) => {
                            let step = self.live_step();
                            let step = step.as_ref().map(|(i, n, title)| (*i, *n, title.as_str()));
                            let end = end::of(returned.as_ref(), step);
                            if let Ok(ended) = returned {
                                self.imp().writer.replace(Some(ended.writer));
                            }
                            end
                        }
                        Returned::Frozen { directory, writer } => {
                            self.imp().writer.replace(Some(writer));
                            End::Frozen { directory }
                        }
                    }
                } else {
                    tracing::error!("The run's thread ended without returning");
                    End::Lost
                };
                self.finish(end);
                false
            }
        }
    }

    /// The step a live run of more than one step is in: its number from 1, the steps, its title.
    fn live_step(&self) -> Option<(usize, usize, String)> {
        let imp = self.imp();
        let titles = imp.titles.borrow();
        if titles.len() < 2 {
            return None;
        }
        let step = self.with_state(|state| state.and_then(RunState::next_step))?;
        titles
            .get(step)
            .map(|title| (step + 1, titles.len(), title.clone()))
    }

    /// Applies one event to the state.
    fn apply(&self, event: &RunEvent) {
        let imp = self.imp();
        let (phase, errors) = {
            let mut state = imp.state.borrow_mut();
            let Some(state) = state.as_mut() else {
                return;
            };
            state.apply(event);
            let counts = state.counts();
            (
                state.phase(),
                counts.processor + counts.memory + counts.kernel,
            )
        };
        match (self.lifecycle(), phase) {
            (
                Lifecycle::Starting,
                engine::state::Phase::Preparing | engine::state::Phase::Running,
            ) => {
                self.set_lifecycle(Lifecycle::Live);
            }
            (
                Lifecycle::Starting | Lifecycle::Live,
                engine::state::Phase::Stopping | engine::state::Phase::Done,
            ) => {
                self.set_lifecycle(Lifecycle::Ending);
            }
            _ => {}
        }
        let before = imp.errors.replace(errors);
        if before != errors {
            self.notify_errors();
        }
        self.sync_lists();
        if before == 0 && errors > 0 {
            self.emit_first_error();
        }
        self.emit_by_name::<()>("changed", &[]);
    }

    /// Whether the run can be stopped: it is preparing or running, not stopping or done.
    pub(crate) fn stoppable(&self) -> bool {
        matches!(self.lifecycle(), Lifecycle::Live | Lifecycle::Ending)
            && self.with_state(|state| {
                state.is_some_and(|state| {
                    matches!(
                        state.phase(),
                        engine::state::Phase::Preparing | engine::state::Phase::Running
                    )
                })
            })
    }

    /// Tells the run's first error. The count is notified before the lists follow it, so its
    /// handlers would find the list still empty: this comes after them.
    fn emit_first_error(&self) {
        let first =
            self.with_state(|state| state.and_then(|state| state.errors().0.first().cloned()));
        if let Some(entry) = first {
            self.emit_by_name::<()>("first-error", &[&glib::BoxedAnyObject::new(entry)]);
        }
    }

    /// Calls `found` with the first error of each run.
    pub(crate) fn connect_first_error(
        &self,
        found: impl Fn(&Self, &ErrorEntry) + 'static,
    ) -> glib::SignalHandlerId {
        self.connect_local("first-error", false, move |values| {
            let run = values.first()?.get::<Self>().ok()?;
            let entry = values.get(1)?.get::<glib::BoxedAnyObject>().ok()?;
            found(&run, &entry.borrow::<ErrorEntry>());
            None
        })
    }

    /// Brings the lists up to the state: new errors appended, the log replaced when it moved.
    fn sync_lists(&self) {
        let imp = self.imp();
        let state = imp.state.borrow();
        let Some(state) = state.as_ref() else {
            return;
        };
        let errors = self.error_list();
        let (kept, _) = state.errors();
        let shown = usize::try_from(errors.n_items()).unwrap_or(usize::MAX);
        if kept.len() > shown {
            let new: Vec<glib::BoxedAnyObject> = kept[shown..]
                .iter()
                .cloned()
                .map(glib::BoxedAnyObject::new)
                .collect();
            errors.splice(errors.n_items(), 0, &new);
        }
        let (log, dropped) = state.log();
        let log: Vec<_> = log.collect();
        if imp.logged.replace((log.len(), dropped)) != (log.len(), dropped) {
            let entries: Vec<glib::BoxedAnyObject> = log
                .into_iter()
                .cloned()
                .map(glib::BoxedAnyObject::new)
                .collect();
            let events = self.event_list();
            events.splice(0, events.n_items(), &entries);
        }
    }

    /// Keeps `snapshot`, the elapsed time with it.
    fn take_snapshot(&self, snapshot: Snapshot) {
        let imp = self.imp();
        let elapsed = snapshot.elapsed.as_secs();
        imp.snapshot.replace(snapshot);
        if imp.elapsed.replace(elapsed) != elapsed {
            self.notify_elapsed();
        }
        self.emit_by_name::<()>("changed", &[]);
    }

    /// The run is over: `end` tells how. A refused run, and a run the demo froze, leave no run.
    fn finish(&self, end: End) {
        let imp = self.imp();
        let refused = matches!(end, End::Refused(_) | End::Frozen { .. });
        imp.end.replace(Some(end));
        imp.stop.replace(None);
        if refused {
            imp.state.replace(None);
            self.set_lifecycle(Lifecycle::Idle);
        } else {
            self.set_lifecycle(Lifecycle::Ended);
        }
        self.emit_by_name::<()>("ended", &[]);
    }

    /// Sets the lifecycle and tells its listeners.
    fn set_lifecycle(&self, lifecycle: Lifecycle) {
        if self.imp().lifecycle.replace(lifecycle) != lifecycle {
            self.notify_lifecycle();
        }
    }

    /// Calls `changed` whenever the state or the snapshot changed.
    pub(crate) fn connect_changed(
        &self,
        changed: impl Fn(&Self) + 'static,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "changed",
            false,
            glib::closure_local!(move |run: &Self| changed(run)),
        )
    }

    /// Calls `ended` when the session returned.
    pub(crate) fn connect_ended(&self, ended: impl Fn(&Self) + 'static) -> glib::SignalHandlerId {
        self.connect_closure(
            "ended",
            false,
            glib::closure_local!(move |run: &Self| ended(run)),
        )
    }
}

impl Runner {
    /// The setup of what runs.
    fn setup(&self) -> Setup {
        match self {
            Self::Session { planned, .. } => planned.info.setup.clone(),
            Self::Script(script) => script.setup.clone(),
            Self::Player(player) => player.setup(),
        }
    }

    /// What the window tells about what runs.
    fn outline(&self) -> Outline {
        match self {
            Self::Session { outline, .. } => (**outline).clone(),
            Self::Script(script) => Outline::of_setup(&script.setup, 0),
            Self::Player(player) => player.outline(),
        }
    }
}

/// The session's runner for `request` on the machine of `source`: blocking, it reads the machine
/// and the engines. Its error is the reason the run could not be prepared.
fn session_runner(
    request: &Request,
    source: &Arc<MachineSource>,
    paths: &Paths,
) -> Result<Runner, String> {
    let facts = source.facts();
    let mask = start::mask(&facts);
    let inventory = Inventory::probe(&paths.libexec);
    let planned = Planned::new(request, &facts.snapshot, &inventory, &mask);
    let temperature_limit =
        safety::reported_limit(&facts.snapshot.sensors, &planned.info.safety.temperatures);
    let runtime = paths
        .runtime
        .clone()
        .ok_or_else(|| verdict::start_failed_body(None, &verdict::no_runtime_dir()))?;
    let sources = Arc::clone(source);
    let outline = Box::new(Outline::new(request, &planned, &facts.snapshot));
    Ok(Runner::Session {
        planned: Box::new(planned),
        environment: Environment {
            guard: paths.libexec.join("cautes-engine-guard"),
            runtime,
            runs: paths.runs.clone(),
            bounds: Bounds::DEFAULT,
            clock: Arc::new(SystemClock::new()),
            sources: Box::new(move || sources.sampler_sources()),
            machine: source.machine_id(),
        },
        temperature_limit,
        outline,
    })
}
