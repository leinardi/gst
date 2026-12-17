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

//! A run from its first step to the end of its record, as the harness and the application start
//! it (docs/architecture.md, "A run"): the steps planned on this machine, then for each step the
//! lock, the sampler and the supervisor, every event recorded and handed on, and the record ended
//! within the save bound. A sequence is several starts of the supervisor and one record.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    os::fd::AsFd,
    path::PathBuf,
    process,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::RecvTimeoutError,
    },
    time::Duration,
};

use machine::{
    Snapshot,
    sampler::{Sampler, Source},
    sensors::SensorId,
    time::Clock,
};

use crate::{
    cooling::{Analysis, CoolingResult},
    inventory::{CpuMask, Inventory},
    lock::{self, AcquireError, ActiveRun},
    plan::{self, Plan, Span, Unavailable},
    record::{
        self, Definition, Origin, Recorder, RunInfo, RunPrivate, RunSensors, SaveError, WriterDone,
    },
    safety::{self, Safety, TemperaturePreference},
    sequence::OnFailure,
    state::{Layout, Outcome, Setup, StepSetup},
    supervisor::{self, Bounds, Command, EventKind, FirstError, RunEvent, Settings, StopReason},
    terminal::TerminalKeys,
    test::{CoreRef, Options, Test},
};

/// How often a run looks at its stop flag while it waits for the next event.
const POLL: Duration = Duration::from_millis(100);

/// How long the sampler's workers have to end after a step.
const SAMPLER_STOP: Duration = Duration::from_secs(1);

/// What to run.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Request {
    /// The test's title or the sequence's name.
    pub title: String,
    /// The steps: one test, or a sequence's runs.
    pub tests: Vec<Test>,
    /// What a failed step does to a sequence.
    pub on_failure: OnFailure,
    /// What an error does.
    pub first_error: FirstError,
    /// The temperature stop of Preferences.
    pub temperature: TemperaturePreference,
    /// "Stop When Switched to Battery".
    pub stop_on_battery: bool,
    /// Every step runs for this instead of its own length: the harness's short runs. A Cooling
    /// test still ends when its temperatures settle, and a `Time` is then its maximum.
    pub span: Option<Span>,
    /// The start, in milliseconds since the Unix epoch: the record's name.
    pub started_unix_ms: u64,
    /// Cautes and the engines, by name.
    pub versions: BTreeMap<String, String>,
    /// Where the run came from, kept in its record.
    pub origin: Origin,
    /// The user's pinned sensors and derived pair; the run's sensors are decided from them on
    /// the snapshot it is planned on ([`RunSensors::decide`]) and kept in its record. Left out of
    /// the serialised request when empty.
    #[serde(skip_serializing_if = "SensorChoice::is_empty")]
    pub sensors: SensorChoice,
}

/// The sensor settings a run starts with: the user's pins and derived pair.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct SensorChoice {
    /// The pinned sensors, in the order they were pinned.
    pub pinned: Vec<SensorId>,
    /// The derived power pair, while derived power is set up.
    pub derived: Option<machine::derived::Pair>,
}

impl SensorChoice {
    /// Whether nothing is pinned and no pair is set up.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pinned.is_empty() && self.derived.is_none()
    }
}

/// A run planned on this machine.
#[derive(Clone, Debug)]
pub struct Planned {
    /// What `run.json` holds.
    pub info: RunInfo,
    /// What `private.json` holds.
    pub private: RunPrivate,
    /// The processor's reported temperature limit ([`safety::reported_limit`]), for the cooling
    /// analysis of a run that ends with a Cooling test.
    pub reported_limit: Option<i64>,
    /// Each step's plan, or why it cannot run here: then it is skipped.
    pub plans: Vec<Result<Plan, Unavailable>>,
}

impl Planned {
    /// Plans `request` on the machine of `snapshot`, with the engines of `inventory`, on the CPUs
    /// of `mask`; the safety stops are settled here, before the start (rule 4).
    #[must_use]
    pub fn new(
        request: &Request,
        snapshot: &Snapshot,
        inventory: &Inventory,
        mask: &CpuMask,
    ) -> Self {
        let plans: Vec<Result<Plan, Unavailable>> = request
            .tests
            .iter()
            .map(|test| {
                Plan::new(test, snapshot, inventory, mask).map(|mut plan| {
                    plan.span = match (&request.span, plan.span) {
                        (Some(Span::Time(maximum)), Span::Settle { sensor, .. }) => Span::Settle {
                            maximum: *maximum,
                            sensor,
                        },
                        (Some(span), _) => span.clone(),
                        (None, span) => span,
                    };
                    plan
                })
            })
            .collect();
        let cores = cores_of(snapshot);
        let steps = request
            .tests
            .iter()
            .zip(&plans)
            .map(|(test, plan)| StepSetup {
                kind: test.kind(),
                layout: plan
                    .as_ref()
                    .ok()
                    .map(|plan| Layout::of(plan, skipped_cpus(test, &cores))),
            })
            .collect();
        let temperatures = plan::processor_temperatures(&snapshot.sensors);
        let reported = safety::reported_limit(&snapshot.sensors, &temperatures);
        let info = RunInfo {
            format: record::FORMAT,
            title: request.title.clone(),
            setup: Setup {
                steps,
                on_failure: request.on_failure,
                cpus: snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect(),
                cores,
            },
            safety: Safety {
                limit: safety::limit_in_force(request.temperature, reported),
                stop_on_battery: request.stop_on_battery,
                temperatures,
            },
            first_error: request.first_error,
            started_unix_ms: request.started_unix_ms,
            versions: request.versions.clone(),
            origin: Some(request.origin),
            sensors: Some(RunSensors::decide(
                snapshot,
                &request.sensors.pinned,
                request.sensors.derived.as_ref(),
            )),
            snapshot: serde_json::to_value(snapshot).unwrap_or_else(|error| {
                tracing::warn!(%error, "the snapshot could not be serialised for the record");
                serde_json::Value::Null
            }),
            definition: Some(Definition {
                tests: request.tests.clone(),
                on_failure: request.on_failure,
            }),
        };
        Self {
            info,
            private: RunPrivate::of(snapshot),
            reported_limit: reported,
            plans,
        }
    }

    /// Why nothing of it can run here: the reason of its first step, when no step can.
    #[must_use]
    pub fn refused(&self) -> Option<&Unavailable> {
        if self.plans.iter().any(Result::is_ok) {
            return None;
        }
        self.plans.iter().find_map(|plan| plan.as_ref().err())
    }
}

/// The core of each logical CPU, in the order the plans walk them.
fn cores_of(snapshot: &Snapshot) -> BTreeMap<u32, CoreRef> {
    plan::cores_in_sequence(&snapshot.topology)
        .into_iter()
        .flat_map(|core| {
            let reference = CoreRef {
                package: core.package,
                core: core.id,
            };
            core.cpus
                .iter()
                .map(move |cpu| (cpu, reference))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The CPUs of the cores Core by Core skips.
fn skipped_cpus(test: &Test, cores: &BTreeMap<u32, CoreRef>) -> BTreeSet<u32> {
    let skip = match test.options() {
        Options::CoreByCore { cores, .. } => &cores.skip,
        Options::AllCores(_)
        | Options::ProcessorDiagnostic { .. }
        | Options::Memory(_)
        | Options::Cooling { .. }
        | Options::ProcessorAndMemory { .. } => return BTreeSet::new(),
    };
    cores
        .iter()
        .filter(|(_, core)| skip.contains(core))
        .map(|(cpu, _)| *cpu)
        .collect()
}

/// Where a run finds its programs and puts its files, and what it runs on.
pub struct Environment {
    /// The guard program, `cautes-engine-guard`.
    pub guard: PathBuf,
    /// The runtime directory (`$XDG_RUNTIME_DIR`): the locks, and each step's directory.
    pub runtime: PathBuf,
    /// The records' directory (`record::runs_dir`).
    pub runs: PathBuf,
    /// The bounds.
    pub bounds: Bounds,
    /// The run's clock: every event's time.
    pub clock: Arc<dyn Clock>,
    /// The sampler's sources, made anew for each step. `Send`, so that an environment built on
    /// one thread can be moved to the thread that runs the session.
    pub sources: Box<dyn Fn() -> Vec<Source> + Send>,
    /// The machine's app-specific ID ([`crate::retest::machine_id`]), kept in `private.json` so
    /// that a retest can tell its records; none when it could not be read.
    pub machine: Option<String>,
}

/// How a run ended.
#[derive(Debug)]
pub struct Ended {
    /// The record's directory.
    pub directory: PathBuf,
    /// The verdict; none when the run ended without one (a step could not start).
    pub outcome: Option<Outcome>,
    /// Whether the record was saved within the save bound, with its verdict.
    pub saved: Result<Outcome, SaveError>,
    /// Resolves when the record's writer thread has exited: after a save that passed its bound
    /// the writer may still publish `result.json`, so a caller that reuses or deletes the
    /// record's directory waits for it.
    pub writer: WriterDone,
}

/// Why a run could not start or go on.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// No step can run here.
    #[error("{0}")]
    Refused(Unavailable),
    /// The record could not be started.
    #[error("the run record could not be started: {0}")]
    Record(io::Error),
    /// The lock was refused or could not be taken.
    #[error("{0}")]
    Lock(AcquireError),
    /// The step's directory, the sampler or the supervisor could not be started.
    #[error("the run could not be started: {0}")]
    Start(io::Error),
}

/// How a stop was asked for from outside the run: by the user, by closing the window, by quitting
/// Cautes. The safety stops and "stop at the first error" are the supervisor's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopRequest {
    /// "Stop" in the window, or a signal to the harness: "Stop requested by you".
    User,
    /// The window was closed during the run: "Stopped: the window was closed".
    WindowClosed,
    /// Cautes was quit during the run: "Stopped: Cautes was quit".
    Quit,
}

impl StopRequest {
    const fn code(self) -> u8 {
        match self {
            Self::User => 1,
            Self::WindowClosed => 2,
            Self::Quit => 3,
        }
    }

    const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::User),
            2 => Some(Self::WindowClosed),
            3 => Some(Self::Quit),
            _ => None,
        }
    }
}

impl From<StopRequest> for StopReason {
    fn from(request: StopRequest) -> Self {
        match request {
            StopRequest::User => Self::User,
            StopRequest::WindowClosed => Self::WindowClosed,
            StopRequest::Quit => Self::Quit,
        }
    }
}

/// A run's stop: no request yet, or one [`StopRequest`]. The first request wins and is the one
/// the run logs; a later one changes nothing. Shared between the run's thread and whoever stops
/// it (the window, a signal handler).
#[derive(Debug, Default)]
pub struct Stop {
    requested: AtomicU8,
    /// Set by SIGINT or SIGTERM when [`stop_on_signals`] installed the handlers: read as a
    /// [`StopRequest::User`] unless another request came first. A flag of its own, because a
    /// signal handler can only store, never compare.
    signalled: Arc<AtomicBool>,
}

impl Stop {
    /// A stop with no request.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the run to stop for `request`; whether this was the first request (only the first
    /// is kept).
    pub fn request(&self, request: StopRequest) -> bool {
        self.requested
            .compare_exchange(0, request.code(), Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Reads the keys of `terminal` while the returned [`TerminalKeys`] lives: its interrupt key
    /// (Ctrl+C) is read as SIGINT is by [`stop_on_signals`], a [`StopRequest::User`]. None when
    /// `terminal` is not a terminal in the foreground.
    ///
    /// # Errors
    ///
    /// See [`TerminalKeys::start`].
    pub fn on_terminal_keys(&self, terminal: impl AsFd) -> io::Result<Option<TerminalKeys>> {
        TerminalKeys::start(terminal, Arc::clone(&self.signalled))
    }

    /// The request, once there is one.
    #[must_use]
    pub fn requested(&self) -> Option<StopRequest> {
        if let Some(request) = StopRequest::from_code(self.requested.load(Ordering::Acquire)) {
            return Some(request);
        }
        if self.signalled.load(Ordering::Acquire) {
            self.request(StopRequest::User);
            return StopRequest::from_code(self.requested.load(Ordering::Acquire));
        }
        None
    }
}

/// Runs `planned` step after step until its state has no next step, handing every event to
/// `on_event` once it is recorded; once `stop` has a request, the run stops for that reason. The
/// active-run lock is taken before the record is made and held until the record has ended, across
/// every step, so that no other run starts between two steps of a sequence. The record is ended
/// within [`record::SAVE_BOUND`] whatever happens to it.
///
/// # Errors
///
/// [`StartError`] when nothing can run here, the lock is refused or the record cannot be started,
/// before any record exists; when a step cannot start after that, the record is left without a
/// verdict (it loads as interrupted) and its error is returned.
pub fn run(
    planned: &Planned,
    environment: &Environment,
    stop: &Stop,
    mut on_event: impl FnMut(&RunEvent),
) -> Result<Ended, StartError> {
    if let Some(reason) = planned.refused() {
        return Err(StartError::Refused(reason.clone()));
    }
    let lock = ActiveRun::acquire(&environment.runtime).map_err(StartError::Lock)?;
    let private = RunPrivate {
        machine: environment.machine.clone(),
        ..planned.private.clone()
    };
    let mut recorder =
        Recorder::create(&environment.runs, &planned.info, &private).map_err(StartError::Record)?;
    if let Some(cooling) = LastStepCooling::of(planned, planned.reported_limit) {
        recorder.analyse_cooling(cooling);
    }
    let mut generation = 0;
    while let Some(step) = recorder.state().next_step() {
        let Some(Ok(plan)) = planned.plans.get(step) else {
            break;
        };
        generation += 1;
        if let Some(request) = stop.requested() {
            stopped_before(
                generation,
                request.into(),
                environment,
                &mut recorder,
                &mut on_event,
            );
            continue;
        }
        let started = lock.share().map_err(StartError::Start).and_then(|share| {
            run_step(
                plan,
                &planned.info,
                (generation, share),
                environment,
                stop,
                &mut recorder,
                &mut on_event,
            )
        });
        if let Err(error) = started {
            // Whatever the record holds stays; without a verdict it loads as interrupted.
            let _unsaved = recorder.finish(record::SAVE_BOUND);
            return Err(error);
        }
    }
    let directory = recorder.directory().to_path_buf();
    let outcome = recorder.state().outcome().cloned();
    let finished = recorder.finish(record::SAVE_BOUND);
    drop(lock);
    Ok(Ended {
        directory,
        outcome,
        saved: finished.saved,
        writer: finished.writer,
    })
}

/// A stop that came before a step started (between two steps, or before the first): the step is
/// recorded as started and stopped at once, with no engine started, so the run ends Stopped as it
/// would had the stop come a moment later, and its record is saved with that verdict.
fn stopped_before(
    generation: u64,
    reason: StopReason,
    environment: &Environment,
    recorder: &mut Recorder,
    on_event: &mut impl FnMut(&RunEvent),
) {
    for kind in [
        EventKind::Started,
        EventKind::Stopping(reason),
        EventKind::Finished,
    ] {
        let event = RunEvent {
            generation,
            at: environment.clock.now(),
            kind,
        };
        recorder.record(&event);
        on_event(&event);
    }
}

/// One start of the supervisor, with its generation and a share of the run's lock: the step's
/// directory, the sampler, then every event up to `Finished`.
fn run_step(
    plan: &Plan,
    info: &RunInfo,
    (generation, lock): (u64, ActiveRun),
    environment: &Environment,
    stop: &Stop,
    recorder: &mut Recorder,
    on_event: &mut impl FnMut(&RunEvent),
) -> Result<(), StartError> {
    let parent = environment.runtime.join(lock::DIRECTORY);
    remove_stale(&parent);
    let directory = parent.join(format!("run-{}-{generation}", process::id()));
    fs::create_dir_all(&directory).map_err(StartError::Start)?;
    let started = Sampler::start((environment.sources)(), Arc::clone(&environment.clock)).and_then(
        |(sampler, readings)| {
            let settings = Settings {
                generation,
                plan: plan.clone(),
                guard: environment.guard.clone(),
                directory: directory.clone(),
                first_error: info.first_error,
                seed: info.started_unix_ms.wrapping_add(generation),
                bounds: environment.bounds,
                safety: info.safety.clone(),
                evidence: None,
            };
            supervisor::start(
                settings,
                lock,
                Arc::clone(&environment.clock),
                Some(readings),
            )
            .map(|handle| (sampler, handle))
        },
    );
    let (sampler, handle) = match started {
        Ok(started) => started,
        Err(error) => {
            remove(&directory);
            return Err(StartError::Start(error));
        }
    };
    let mut asked = false;
    loop {
        if !asked && let Some(request) = stop.requested() {
            asked = true;
            let _over = handle.send(Command::Stop(request.into()));
        }
        match handle.events().recv_timeout(POLL) {
            Ok(event) => {
                recorder.record(&event);
                on_event(&event);
                if event.kind == EventKind::Finished {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    handle.join();
    let stopped = sampler.stop(SAMPLER_STOP);
    if stopped.detached > 0 {
        tracing::warn!(
            detached = stopped.detached,
            "sampler workers left in a read"
        );
    }
    remove(&directory);
    Ok(())
}

/// Removes the steps' directories that a run killed before its end left in `parent`. The caller
/// holds the active-run lock, so no other run is live and every `run-*` directory is stale. They
/// have to go: in a Flatpak sandbox Cautes's process ID is the same from one start to the next, so a
/// leftover named after it would be the directory of this step, and its engines' directories in it
/// would already exist, aborting the step as not started.
fn remove_stale(parent: &std::path::Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with("run-")
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            remove(&entry.path());
        }
    }
}

/// Removes a step's directory; one that cannot be removed stays, and is logged.
fn remove(directory: &std::path::Path) {
    if let Err(error) = fs::remove_dir_all(directory) {
        tracing::warn!(%error, directory = %directory.display(), "the step's directory stays");
    }
}

/// A stop that SIGINT and SIGTERM request, for a run started from a terminal: the run stops as
/// the user would stop it ([`StopRequest::User`]), its record ends, and the process exits. The
/// guards run in process groups of their own, so a Ctrl+C reaches the run only.
///
/// # Errors
///
/// A handler could not be installed.
pub fn stop_on_signals() -> io::Result<Stop> {
    let stop = Stop::new();
    for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(signal, Arc::clone(&stop.signalled))?;
    }
    Ok(stop)
}

/// The cooling analysis of a run whose last step is a Cooling test that can run here (the
/// harness and the window feed it the run's events): it takes only the events of that step, so a
/// sequence that ends with Cooling gives the same result as a Cooling test on its own.
#[derive(Debug)]
pub struct LastStepCooling {
    generation: u64,
    analysis: Analysis,
}

impl LastStepCooling {
    /// The analysis of `planned`'s last step, when it is a Cooling test that can run here, on a
    /// processor whose reported temperature limit is `temperature_limit`
    /// ([`safety::reported_limit`] of the machine's sensors).
    #[must_use]
    pub fn of(planned: &Planned, temperature_limit: Option<i64>) -> Option<Self> {
        let Some(Ok(plan)) = planned.plans.last() else {
            return None;
        };
        let Span::Settle { maximum, .. } = plan.span else {
            return None;
        };
        // Each step that can run is one start of the supervisor, in order: the last one is the
        // start numbered by their count.
        let generation = u64::try_from(planned.plans.iter().filter(|plan| plan.is_ok()).count())
            .unwrap_or(u64::MAX);
        let processor: Vec<SensorId> = planned.info.safety.temperatures.clone();
        Some(Self {
            generation,
            analysis: Analysis::new(processor, temperature_limit, maximum),
        })
    }

    /// Takes one event of the run; those of other steps are ignored.
    pub fn observe(&mut self, event: &RunEvent) {
        if event.generation == self.generation {
            self.analysis.observe(event);
        }
    }

    /// The result, once the step has ended; none for a step stopped or aborted, or not reached.
    #[must_use]
    pub fn result(&self) -> Option<CoolingResult> {
        self.analysis.result()
    }
}
