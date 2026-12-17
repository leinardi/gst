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

//! The player of the demo's scripted runs, without GTK: it plays a [`Scenario`] on the demo's
//! clock, which the speed control makes faster and the capture pauses, as the run's thread of the
//! bridge (`crate::run::Play`), so the window cannot tell it from a session. Every event and
//! sample goes through `engine::record::Recorder` into the demo's history, so the run's record
//! replays; a state is reached by playing everything up to its moment at once, then the run goes
//! on live. The review controls reach it through its [`Control`]: what they simulate becomes
//! events at the time it is played, and the freeze leaves the record as a machine that froze
//! leaves it (`Recorder::abandon`).

use std::{
    collections::VecDeque,
    io,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicBool},
    thread,
    time::Duration,
};

use engine::{
    record::{Recorder, SAVE_BOUND},
    safety,
    session::{Ended, LastStepCooling, StartError, Stop},
    state::{CpuState, Phase, RunState, Setup},
    supervisor::{EventKind, RunEvent, StopReason, Unit, UnitResult},
};
use machine::{
    Snapshot,
    sampler::Sample,
    time::{Clock, SystemClock},
};

use super::{
    Machine,
    script::{ABORT_TAKES, Samples, Scenario, Scheduled, USER_STOP_TAKES},
    simulate::{self, Effect, Live, Simulated},
};
use crate::run::{Play, Returned};

/// How often a waiting player looks at its stop and its commands, in real time.
const POLL: Duration = Duration::from_millis(20);

/// A sample a second, as the sampler takes them.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);

/// Where the demo's clock is.
#[derive(Debug)]
struct Pace {
    /// The real time of the last change.
    real: Duration,
    /// The demo's time then.
    at: Duration,
    /// How many times faster than real time.
    speed: u32,
    /// Whether it stands still: the capture pins it.
    paused: bool,
}

/// The demo's clock: it starts at a state's moment and runs `speed` times faster than real time
/// (ui.md, "Simulation": 1×, 10×, 60×, 600×), or stands still.
#[derive(Debug)]
pub(crate) struct DemoClock {
    real: SystemClock,
    pace: Mutex<Pace>,
    /// Whether the player waits on the paused clock for a moment it will not reach: the tests'
    /// sign that a run has played everything up to its moment, which a pause in real time is not
    /// on a busy machine.
    #[cfg(test)]
    holding: std::sync::atomic::AtomicBool,
}

impl DemoClock {
    /// A clock at `at`, running at `speed`, or paused there.
    pub(crate) fn new(at: Duration, speed: u32, paused: bool) -> Self {
        let real = SystemClock::new();
        Self {
            pace: Mutex::new(Pace {
                real: real.now(),
                at,
                speed: speed.max(1),
                paused,
            }),
            real,
            #[cfg(test)]
            holding: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Whether a run on this clock has nothing more to play until it is told something: the
    /// clock runs (then only time tells), or it is paused and the player waits on it.
    #[cfg(test)]
    pub(crate) fn settled(&self) -> bool {
        !self.pace().paused || self.holding.load(std::sync::atomic::Ordering::Acquire)
    }

    fn pace(&self) -> std::sync::MutexGuard<'_, Pace> {
        self.pace.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self, pace: &Pace) -> Duration {
        if pace.paused {
            return pace.at;
        }
        let real = self.real.now().saturating_sub(pace.real);
        pace.at + real.checked_mul(pace.speed).unwrap_or(Duration::MAX)
    }

    /// Runs `speed` times faster than real time from now.
    pub(crate) fn set_speed(&self, speed: u32) {
        let mut pace = self.pace();
        pace.at = self.read(&pace);
        pace.real = self.real.now();
        pace.speed = speed.max(1);
    }

    /// Waits until the clock reads `deadline`, at most [`POLL`] of real time.
    fn wait_toward(&self, deadline: Duration) {
        let (now, speed, paused) = {
            let pace = self.pace();
            (self.read(&pace), pace.speed, pace.paused)
        };
        if paused {
            #[cfg(test)]
            if now < deadline {
                self.holding
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            thread::sleep(POLL);
        } else if now < deadline {
            thread::sleep((deadline.saturating_sub(now) / speed).min(POLL));
        }
    }
}

impl Clock for DemoClock {
    fn now(&self) -> Duration {
        let pace = self.pace();
        self.read(&pace)
    }

    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) -> bool {
        let reached = loop {
            if stop.load(std::sync::atomic::Ordering::Acquire) {
                break false;
            }
            if self.now() >= deadline {
                break true;
            }
            self.wait_toward(deadline);
        };
        #[cfg(test)]
        self.holding
            .store(false, std::sync::atomic::Ordering::Release);
        reached
    }
}

/// What the main loop tells a playing run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Something the review controls simulate.
    Simulate(Simulated),
    /// The demo applies another state: the run goes at once, its record left without a result
    /// for the reseeding to remove.
    Discard,
}

/// The main loop's side of a playing run: its clock and its commands.
#[derive(Debug)]
pub(crate) struct Control {
    clock: Arc<DemoClock>,
    commands: Mutex<VecDeque<Command>>,
}

impl Control {
    /// The control of a run whose clock is `clock`.
    pub(crate) fn new(clock: DemoClock) -> Self {
        Self {
            clock: Arc::new(clock),
            commands: Mutex::default(),
        }
    }

    /// The run's clock.
    pub(crate) fn clock(&self) -> &DemoClock {
        &self.clock
    }

    /// Tells the run `command`.
    pub(crate) fn send(&self, command: Command) {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(command);
    }

    fn take(&self) -> Vec<Command> {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }
}

/// The scripted run that plays, as the main loop keeps it for the review controls.
#[derive(Clone, Debug)]
pub(crate) struct Playing {
    /// Its control.
    pub(crate) control: Arc<Control>,
    /// The application's number of its run.
    pub(crate) run: u64,
    /// The machine it plays on.
    pub(crate) machine: Machine,
    /// The samples it has taken at its state's moment.
    pub(crate) samples_at_moment: u64,
    /// Whether it has ended by its state's moment.
    pub(crate) ends_by_moment: bool,
    /// The temperature limit in force.
    pub(crate) limit: Option<engine::safety::Limit>,
    /// "Stop When Switched to Battery".
    pub(crate) stop_on_battery: bool,
    /// Whether the machine has a temperature sensor of its processor.
    pub(crate) has_temperature: bool,
}

/// Makes the record's writer slower than the save bound (tests).
#[cfg(test)]
pub(crate) static SLOW_WRITER: AtomicBool = AtomicBool::new(false);

/// A scripted run of the demo.
pub(crate) struct Player {
    scenario: Scenario,
    machine: Machine,
    runs: PathBuf,
    samples: Samples,
    control: Arc<Control>,
    has_temperature: bool,
    cooling: Option<LastStepCooling>,
    /// The processor's reported temperature limit, for the cooling analysis of the record.
    reported_limit: Option<i64>,
    /// What the record keeps in `private.json`.
    private: engine::record::RunPrivate,
    /// Whether the machine freezes once the run has caught up with its clock, which stands still:
    /// a seeded run that was interrupted.
    freezes: bool,
    /// A run of the seeded history, written while the demo reseeds: never through the slow writer
    /// of the tests, which is meant for the run that plays.
    seeded: bool,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Player")
            .field("title", &self.scenario.planned.info.title)
            .field("machine", &self.machine)
            .field("seeded", &self.seeded)
            .finish_non_exhaustive()
    }
}

impl Player {
    /// Plays `scenario` on `machine`, whose recording is `snapshot`, recording it below `runs`,
    /// told by `control`.
    pub(crate) fn new(
        scenario: Scenario,
        machine: Machine,
        snapshot: &Snapshot,
        runs: PathBuf,
        control: Arc<Control>,
    ) -> Self {
        let processor = &scenario.planned.info.safety.temperatures;
        let reported_limit = safety::reported_limit(&snapshot.sensors, processor);
        let cooling = LastStepCooling::of(&scenario.planned, reported_limit);
        Self {
            samples: Samples::new(snapshot, &scenario),
            has_temperature: !processor.is_empty(),
            scenario,
            machine,
            runs,
            control,
            cooling,
            reported_limit,
            private: super::private::private(machine, snapshot),
            freezes: false,
            seeded: false,
        }
    }

    /// The same run, written as a run of the seeded history, its record keeping the caller's
    /// `private` values.
    pub(crate) fn seeded(self, private: &engine::record::RunPrivate) -> Self {
        Self {
            seeded: true,
            private: private.clone(),
            ..self
        }
    }

    /// The same run, the machine freezing once it has played everything up to its clock's time.
    pub(crate) fn freezing(self) -> Self {
        Self {
            freezes: true,
            ..self
        }
    }

    /// The run's title: the test's or the sequence's.
    pub(crate) fn title(&self) -> &str {
        &self.scenario.planned.info.title
    }

    /// What the main loop keeps of it; its run number is the application's to fill.
    pub(crate) fn playing(&self) -> Playing {
        let ends = self.scenario.ends_at();
        let moment = self.scenario.moment;
        let safety = &self.scenario.planned.info.safety;
        Playing {
            control: Arc::clone(&self.control),
            run: 0,
            machine: self.machine,
            samples_at_moment: moment.min(ends).as_secs(),
            ends_by_moment: ends <= moment,
            limit: safety.limit,
            stop_on_battery: safety.stop_on_battery,
            has_temperature: self.has_temperature,
        }
    }

    /// The run's recorder, with the cooling analysis a session gives its own.
    fn recorder(&self) -> io::Result<Recorder> {
        let mut recorder = self.new_recorder()?;
        recorder.lossless();
        if let Some(cooling) = LastStepCooling::of(&self.scenario.planned, self.reported_limit) {
            recorder.analyse_cooling(cooling);
        }
        Ok(recorder)
    }

    fn new_recorder(&self) -> io::Result<Recorder> {
        #[cfg(test)]
        if !self.seeded && SLOW_WRITER.load(std::sync::atomic::Ordering::Acquire) {
            return Recorder::create_with(
                &self.runs,
                &self.scenario.planned.info,
                &self.private,
                |directory| Ok(Box::new(Slow(engine::record::FileSink::open(directory)?))),
            );
        }
        Recorder::create(&self.runs, &self.scenario.planned.info, &self.private)
    }
}

/// A writer that publishes the result well past the save bound (tests).
#[cfg(test)]
struct Slow(engine::record::FileSink);

#[cfg(test)]
impl engine::record::Sink for Slow {
    fn journal(&mut self, line: &[u8], sync: bool) -> io::Result<()> {
        self.0.journal(line, sync)
    }

    fn samples(&mut self, line: &[u8], flush: bool) -> io::Result<()> {
        self.0.samples(line, flush)
    }

    fn result(&mut self, bytes: &[u8]) -> io::Result<()> {
        thread::sleep(SAVE_BOUND + Duration::from_secs(2));
        self.0.result(bytes)
    }
}

/// What a play hands on: the state it keeps, the record and the bridge's callback.
struct Out<'play> {
    state: RunState,
    recorder: Recorder,
    on_event: &'play mut dyn FnMut(&RunEvent),
    generation: u64,
    /// The processor's temperature sensors, which stamp an error.
    temperatures: Vec<machine::sensors::SensorId>,
    last: Option<Sample>,
}

impl Out<'_> {
    /// Hands `kind` on at `at`: an error is stamped with the last sample's values, as the
    /// supervisor stamps it.
    fn emit(&mut self, at: Duration, kind: EventKind) {
        let kind = if let EventKind::Error(mut error) = kind {
            if let Some(sample) = &self.last {
                if error.temperature.is_none() {
                    error.temperature = sample.sensors.value().and_then(|sensors| {
                        safety::package_temperature(sensors, &self.temperatures)
                    });
                }
                if let (None, Unit::Cpu(cpu)) = (error.clock_khz, error.unit) {
                    error.clock_khz = sample
                        .clocks
                        .value()
                        .and_then(|clocks| clocks.cpus.value())
                        .and_then(|cpus| cpus.iter().find(|clock| clock.id == cpu))
                        .and_then(|clock| clock.current.value().map(|current| current.khz));
                }
            }
            EventKind::Error(error)
        } else if let EventKind::Ended {
            unit,
            result: UnitResult::Passed,
        } = kind
            && self.unit_failed(unit)
        {
            EventKind::Ended {
                unit,
                result: UnitResult::Failed,
            }
        } else {
            kind
        };
        if kind == EventKind::Started {
            self.generation += 1;
        }
        if let EventKind::Sample(sample) = &kind {
            self.last = Some((**sample).clone());
        }
        let event = RunEvent {
            generation: self.generation,
            at,
            kind,
        };
        self.state.apply(&event);
        self.recorder.record(&event);
        (self.on_event)(&event);
    }

    /// Whether `unit` had an error in the step that runs.
    fn unit_failed(&self, unit: Unit) -> bool {
        let step = self.state.step();
        match unit {
            Unit::Cpu(cpu) => self.state.cpu_state(cpu) == CpuState::Failed,
            Unit::Diagnostic | Unit::Memory | Unit::Machine => self
                .state
                .errors()
                .0
                .iter()
                .any(|entry| entry.error.unit == unit && Some(entry.step) == step),
        }
    }

    /// The step's units end, by their errors and whether it completed, then it finishes.
    fn end_step(&mut self, at: Duration, units: &[Unit]) {
        let completed = self.state.phase() != Phase::Stopping;
        for unit in units {
            let result = if self.unit_failed(*unit) {
                UnitResult::Failed
            } else if completed {
                UnitResult::Passed
            } else {
                UnitResult::NoErrorsBeforeStop
            };
            self.emit(
                at,
                EventKind::Ended {
                    unit: *unit,
                    result,
                },
            );
        }
        self.emit(at, EventKind::Finished);
    }

    /// Plays `scheduled`, the units of each step being `units`; whether it was a stop, which
    /// replaces what `queue` still holds with the end of the step.
    fn play(
        &mut self,
        scheduled: Scheduled,
        units: &std::collections::BTreeMap<u64, Vec<Unit>>,
        queue: &mut VecDeque<Scheduled>,
    ) -> bool {
        match scheduled {
            Scheduled::Event(event) => self.emit(event.at, event.kind),
            Scheduled::EndStep {
                at,
                generation,
                settled,
            } => {
                if let Some(settled) = settled {
                    self.emit(at, EventKind::Settled(settled));
                }
                let units = units.get(&generation).cloned().unwrap_or_default();
                self.end_step(at, &units);
            }
            Scheduled::Stop { at, reason, takes } => {
                self.stop(at, reason);
                queue.clear();
                queue.push_back(Scheduled::EndStep {
                    at: at + takes,
                    generation: self.generation,
                    settled: None,
                });
                return true;
            }
        }
        false
    }

    /// "Stopping" for `reason`: a Core by Core turn that runs ends there, not completed.
    fn stop(&mut self, at: Duration, reason: StopReason) {
        self.emit(at, EventKind::Stopping(reason));
        if let Some(turn) = self.state.turn() {
            self.emit(
                at,
                EventKind::TurnEnded {
                    round: turn.round,
                    core: turn.core,
                    cpus: turn.cpus.clone(),
                    completed: false,
                    load: None,
                },
            );
            for cpu in turn.cpus {
                let result = if self.unit_failed(Unit::Cpu(cpu)) {
                    UnitResult::Failed
                } else {
                    UnitResult::NoErrorsBeforeStop
                };
                self.emit(
                    at,
                    EventKind::Ended {
                        unit: Unit::Cpu(cpu),
                        result,
                    },
                );
            }
        }
    }
}

/// What the player does next.
enum Next {
    /// Waits for the clock.
    Wait(Duration),
    /// Takes a sample.
    Sample(Duration),
    /// Plays the next scheduled thing.
    Scheduled,
}

impl Play for Player {
    fn setup(&self) -> Setup {
        self.scenario.planned.info.setup.clone()
    }

    fn clock(&self) -> Arc<dyn Clock> {
        Arc::clone(&self.control.clock) as Arc<dyn Clock>
    }

    fn take_cooling(&mut self) -> Option<LastStepCooling> {
        self.cooling.take()
    }

    fn outline(&self) -> crate::run::Outline {
        self.scenario.outline.clone()
    }

    fn play(self: Box<Self>, stop: &Stop, on_event: &mut dyn FnMut(&RunEvent)) -> Returned {
        let recorder = match self.recorder() {
            Ok(recorder) => recorder,
            Err(error) => return Returned::Session(Err(StartError::Record(error))),
        };
        let Self {
            scenario,
            machine,
            mut samples,
            control,
            has_temperature,
            freezes,
            ..
        } = *self;
        let info = &scenario.planned.info;
        let mut out = Out {
            state: RunState::new(info.setup.clone()),
            recorder,
            on_event,
            generation: 0,
            temperatures: info.safety.temperatures.clone(),
            last: None,
        };
        let clock = &control.clock;
        let mut queue: VecDeque<Scheduled> = scenario.schedule.into();
        let mut next_sample = SAMPLE_EVERY;
        let mut stopping = false;
        loop {
            let now = clock.now();
            if !stopping && let Some(request) = stop.requested() {
                stopping = true;
                schedule_stop(&mut queue, now, request.into(), USER_STOP_TAKES);
            }
            for command in control.take() {
                let simulated = match command {
                    Command::Discard => return abandon(out.recorder),
                    Command::Simulate(simulated) => simulated,
                };
                let live = Live {
                    state: &out.state,
                    limit: info.safety.limit,
                    stop_on_battery: info.safety.stop_on_battery,
                };
                match simulate::check(simulated, machine, has_temperature, Some(live)) {
                    Ok(Effect::Event(kind)) => out.emit(now, kind),
                    Ok(Effect::Abort(reason)) if !stopping => {
                        stopping = true;
                        let reason = StopReason::Safety(reason);
                        schedule_stop(&mut queue, now, reason, ABORT_TAKES);
                    }
                    Ok(Effect::Freeze) => return abandon(out.recorder),
                    Ok(Effect::Abort(_)) | Err(_) => {}
                }
            }
            if out.state.phase() == Phase::Done {
                break;
            }
            let next = match queue.front().map(Scheduled::at) {
                Some(at) if at < next_sample => {
                    if at <= now {
                        Next::Scheduled
                    } else {
                        Next::Wait(at)
                    }
                }
                Some(_) | None if next_sample <= now => Next::Sample(next_sample),
                Some(_) | None => Next::Wait(next_sample),
            };
            match next {
                Next::Wait(_) if freezes => return abandon(out.recorder),
                Next::Wait(deadline) => clock.wait_toward(deadline),
                Next::Sample(at) => {
                    next_sample += SAMPLE_EVERY;
                    let sample = samples.sample(at, &out.state);
                    out.emit(at, EventKind::Sample(Box::new(sample)));
                }
                Next::Scheduled => {
                    if let Some(scheduled) = queue.pop_front() {
                        stopping |= out.play(scheduled, &scenario.units, &mut queue);
                    }
                }
            }
        }
        let directory = out.recorder.directory().to_path_buf();
        let outcome = out.state.outcome().cloned();
        let finished = out.recorder.finish(SAVE_BOUND);
        Returned::Session(Ok(Ended {
            directory,
            outcome,
            saved: finished.saved,
            writer: finished.writer,
        }))
    }
}

/// Replaces what is still scheduled with a stop at `at` for `reason` that takes `takes`.
fn schedule_stop(
    queue: &mut VecDeque<Scheduled>,
    at: Duration,
    reason: StopReason,
    takes: Duration,
) {
    queue.clear();
    queue.push_back(Scheduled::Stop { at, reason, takes });
}

/// The run goes at once: its record is left as a machine that froze leaves it.
fn abandon(recorder: Recorder) -> Returned {
    let directory = recorder.directory().to_path_buf();
    Returned::Frozen {
        directory,
        writer: recorder.abandon(),
    }
}
