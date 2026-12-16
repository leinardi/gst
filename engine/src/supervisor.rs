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

//! The supervisor (docs/architecture.md, "The supervisor"): one thread per run that starts the
//! engines of a [`Plan`] under their guards, reads what they report, watches them, ends them, and
//! sends what happens as [`RunEvent`]s. It waits on every pipe, FIFO, status channel and guard at
//! once with `poll(2)` and reads a bounded number of bytes per stream per turn, so a flooding
//! engine cannot starve the others, the clock or a stop. Time comes from the injected clock.

pub mod event;
pub mod evidence;
pub mod judge;
mod proc;
mod rounds;
mod throttle;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use machine::Reading;
use machine::counters::Counters;
use machine::sampler::Sample;
use machine::time::Clock;

use crate::cooling::Settling;
use crate::lock::ActiveRun;
use crate::plan::{Memory, Mlucas, Plan, Span, Turn, Work};
use crate::process::Control;
use crate::safety::{Action, Safety, Watch};
use crate::test::LoadPattern;

pub use event::{
    Abort, CpuSelfTests, ErrorDetail, ErrorKind, EventKind, LoadIdle, RunError, RunEvent,
    SafetyStop, StopReason, Unit, UnitResult,
};
use evidence::Evidence;
use judge::{Asked, End};
use proc::{Proc, Role, TurnPattern};

/// How long one wait lasts at most before the clock and the commands are read again.
const SLICE: Duration = Duration::from_millis(50);

/// How many Mlucas processes may fail in a row on one CPU before it is left failed, not started
/// again: a binary that dies at its start would otherwise be started on every turn of the loop
/// for the whole run (docs/architecture.md, "Continuing after an error").
const RESTARTS: u32 = 3;

/// The bounds of a run (docs/architecture.md, "Watching the engines").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// How long a guard has for its `ready` line.
    pub startup: Duration,
    /// How long Mlucas and OpenDCDiag have between SIGTERM and SIGKILL.
    pub grace: Duration,
    /// How long the memory worker has between `stop` and SIGKILL.
    pub worker_stop: Duration,
    /// How long the memory worker may stay silent.
    pub worker_silence: Duration,
    /// How long OpenDCDiag may run past its `-T` duration.
    pub diagnostic_allowance: Duration,
    /// How long OpenDCDiag may go without a new test entry or result.
    pub diagnostic_test: Duration,
    /// The Mlucas watchdog of each computation size: the longest time without a valid report
    /// line (a hang), and without a verified radix set (nothing verified), by the largest length
    /// of the size (up to 32K, 256K, above).
    pub mlucas: [Duration; 3],
}

impl Bounds {
    /// The settled bounds.
    pub const DEFAULT: Self = Self {
        startup: crate::process::STARTUP_BOUND,
        grace: Duration::from_secs(5),
        worker_stop: Duration::from_secs(1),
        worker_silence: Duration::from_secs(5),
        diagnostic_allowance: Duration::from_secs(60),
        diagnostic_test: Duration::from_secs(360),
        mlucas: [
            Duration::from_secs(12),
            Duration::from_secs(30),
            Duration::from_secs(35),
        ],
    };

    /// The Mlucas watchdog for a rotation whose largest length is `kilo` K.
    #[must_use]
    pub const fn mlucas_watchdog(&self, kilo: u32) -> Duration {
        match kilo {
            0..=32 => self.mlucas[0],
            33..=256 => self.mlucas[1],
            _ => self.mlucas[2],
        }
    }
}

impl Default for Bounds {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// What the run does after an error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstError {
    /// It goes on, restarting the failed CPU's engine, to find every failing core.
    #[default]
    GoOn,
    /// It stops.
    Stop,
}

/// What a run needs.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The run's generation, on every event.
    pub generation: u64,
    /// What to run.
    pub plan: Plan,
    /// The guard program.
    pub guard: PathBuf,
    /// The run's temporary directory, which exists: every engine gets an empty directory below
    /// it.
    pub directory: PathBuf,
    /// What an error does.
    pub first_error: FirstError,
    /// The seed of the orders and of the memory worker.
    pub seed: u64,
    /// The bounds.
    pub bounds: Bounds,
    /// The safety stops in force, checked on every sample while the run prepares and runs.
    pub safety: Safety,
    /// Where the raw evidence of every engine process goes: the trial mode of the harness.
    pub evidence: Option<Sender<Evidence>>,
}

/// A request to a running run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Stop it now.
    Stop(StopReason),
    /// End it as scheduled now (Cooling, once the temperatures have settled).
    End,
}

/// A running run: commands in, events out.
#[derive(Debug)]
pub struct Handle {
    commands: Sender<Command>,
    events: Receiver<RunEvent>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    /// Sends a command; false once the run is over.
    #[must_use = "false means the run is over"]
    pub fn send(&self, command: Command) -> bool {
        self.commands.send(command).is_ok()
    }

    /// The run's events. The last is [`EventKind::Finished`].
    #[must_use]
    pub const fn events(&self) -> &Receiver<RunEvent> {
        &self.events
    }

    /// Waits for the run's thread to end.
    pub fn join(mut self) {
        if let Some(thread) = self.thread.take() {
            let _ended = thread.join();
        }
    }
}

/// Starts a run on a thread of its own, which starts every guard (the kernel ties a guard's
/// parent-death signal to that thread) and lives until every engine has ended. `lock` is held
/// until then; `samples` (from the sampler) become [`EventKind::Sample`] events and the kernel's
/// error counters are read from them.
///
/// # Errors
///
/// The thread cannot be started.
pub fn start(
    settings: Settings,
    lock: ActiveRun,
    clock: Arc<dyn Clock>,
    samples: Option<Receiver<Sample>>,
) -> io::Result<Handle> {
    let (commands, received) = mpsc::channel();
    let (sender, events) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("cautes-supervisor".to_owned())
        .spawn(move || {
            let runner = Runner::new(settings, lock, clock, samples, received, sender);
            runner.run();
        })?;
    Ok(Handle {
        commands,
        events,
        thread: Some(thread),
    })
}

/// The phase of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Its work runs and new engines start as planned.
    Running,
    /// Its scheduled end came: no new engine starts, the running ones end as scheduled.
    Ending,
    /// It is being stopped: every engine is asked to stop, none starts.
    Stopping,
}

/// What each unit did so far.
#[derive(Clone, Copy, Debug, Default)]
struct Tally {
    passed: u32,
    stopped: u32,
    nothing: u32,
    failed: bool,
    aborted: bool,
}

impl Tally {
    const fn result(self) -> UnitResult {
        if self.failed {
            UnitResult::Failed
        } else if self.aborted {
            UnitResult::Aborted
        } else if self.nothing > 0 && self.passed == 0 && self.stopped == 0 {
            UnitResult::NothingVerified
        } else if self.stopped > 0 || self.nothing > 0 || self.passed == 0 {
            UnitResult::NoErrorsBeforeStop
        } else {
            UnitResult::Passed
        }
    }
}

/// Core by Core: where the run is in its rounds.
#[derive(Clone, Debug)]
struct Turns {
    round: u64,
    rounds: Option<u64>,
    order: Vec<Turn>,
    next: usize,
    /// The end of the running turn.
    turn_end: Option<Duration>,
    time_on_each_core: Duration,
    /// "Load Pattern".
    load: LoadPattern,
    /// The running turn's schedule and epoch, under a load pattern.
    pattern: Option<TurnPattern>,
    /// The running turn's idle windows in which each CPU's engines were confirmed stopped.
    paused: BTreeMap<u32, BTreeSet<u64>>,
}

/// The run's thread.
struct Runner {
    settings: Settings,
    lock: ActiveRun,
    clock: Arc<dyn Clock>,
    samples: Option<Receiver<Sample>>,
    commands: Receiver<Command>,
    events: Sender<RunEvent>,
    procs: Vec<Proc>,
    units: BTreeMap<Unit, Tally>,
    phase: Phase,
    stop_reason: Option<StopReason>,
    deadline: Option<Duration>,
    turns: Option<Turns>,
    sequence: u64,
    counters: Option<Vec<(String, u64)>>,
    /// Failed Mlucas processes in a row on each CPU.
    failures: BTreeMap<u32, u32>,
    /// The Core by Core turn that runs, and its round.
    open_turn: Option<(u64, Turn)>,
    /// The safety checks of the samples.
    watch: Watch,
    /// The package temperature and the CPUs' clocks of the last sample, stamped on errors.
    temperature: Option<i64>,
    clocks: BTreeMap<u32, u64>,
    /// The kernel's throttle time, turned into episodes.
    throttling: throttle::Throttling,
    /// Whether the temperatures of a Cooling test have settled.
    settling: Option<Settling>,
}

impl Runner {
    fn new(
        settings: Settings,
        lock: ActiveRun,
        clock: Arc<dyn Clock>,
        samples: Option<Receiver<Sample>>,
        commands: Receiver<Command>,
        events: Sender<RunEvent>,
    ) -> Self {
        Self {
            settings,
            lock,
            clock,
            samples,
            commands,
            events,
            procs: Vec::new(),
            units: BTreeMap::new(),
            phase: Phase::Running,
            stop_reason: None,
            deadline: None,
            turns: None,
            sequence: 0,
            counters: None,
            failures: BTreeMap::new(),
            open_turn: None,
            watch: Watch::new(),
            temperature: None,
            clocks: BTreeMap::new(),
            throttling: throttle::Throttling::default(),
            settling: None,
        }
    }

    fn emit(&self, mut kind: EventKind) {
        if let EventKind::Error(error) = &mut kind {
            error.temperature = self.temperature;
            error.clock_khz = match error.unit {
                Unit::Cpu(cpu) => self.clocks.get(&cpu).copied(),
                Unit::Diagnostic | Unit::Memory | Unit::Machine => None,
            };
        }
        let _gone = self.events.send(RunEvent {
            generation: self.settings.generation,
            at: self.clock.now(),
            kind,
        });
    }

    fn run(mut self) {
        proc::raise_file_limit();
        self.emit(EventKind::Started);
        self.begin();
        loop {
            self.receive();
            self.service();
            self.watch();
            if self.procs.is_empty() && !self.advance() {
                break;
            }
            self.wait();
        }
        self.close_turn();
        if let Some(duration) = self.throttling.end() {
            self.emit(EventKind::Throttled { duration });
        }
        for (unit, tally) in &self.units {
            self.emit(EventKind::Ended {
                unit: *unit,
                result: tally.result(),
            });
        }
        self.emit(EventKind::Finished);
    }

    /// Starts the first engines and sets the scheduled end.
    fn begin(&mut self) {
        let now = self.clock.now();
        self.deadline = match &self.settings.plan.span {
            Span::Time(time) => Some(now.saturating_add(*time)),
            Span::Settle { maximum, .. } => Some(now.saturating_add(*maximum)),
            Span::Rounds(_) | Span::UntilStopped => None,
        };
        if let Span::Settle { sensor, .. } = &self.settings.plan.span {
            self.settling = Some(Settling::new(sensor.clone(), now));
        }
        match self.settings.plan.work.clone() {
            Work::Mlucas { mlucas, cpus } => {
                for cpu in cpus {
                    self.start_mlucas(&mlucas, cpu, 0);
                }
            }
            Work::CoreByCore {
                turns,
                time_on_each_core,
                load,
                ..
            } => {
                let rounds = match self.settings.plan.span {
                    Span::Rounds(rounds) => Some(u64::from(rounds)),
                    Span::Time(_) | Span::UntilStopped | Span::Settle { .. } => None,
                };
                self.turns = Some(Turns {
                    round: 0,
                    rounds,
                    order: self.settings.plan.round(0, self.settings.seed),
                    next: 0,
                    turn_end: None,
                    time_on_each_core,
                    load,
                    pattern: None,
                    paused: BTreeMap::new(),
                });
                drop(turns);
                self.next_turn();
            }
            Work::Diagnostic { program, cpus } => self.start_diagnostic(&program, &cpus),
            Work::Memory(memory) => self.start_memory(&memory),
            Work::ProcessorAndMemory {
                mlucas,
                cpus,
                memory,
            } => {
                for cpu in cpus {
                    self.start_mlucas(&mlucas, cpu, 0);
                }
                self.start_memory(&memory);
            }
        }
    }

    /// Starts the next Core by Core turn; false when there is none.
    fn next_turn(&mut self) -> bool {
        let Some(mlucas) = self.mlucas().cloned() else {
            return false;
        };
        let seed = self.settings.seed;
        let now = self.clock.now();
        let Some(turns) = &mut self.turns else {
            return false;
        };
        if turns.next == turns.order.len() {
            turns.round += 1;
            if turns.rounds.is_some_and(|rounds| turns.round >= rounds) {
                return false;
            }
            turns.order = self.settings.plan.round(turns.round, seed);
            turns.next = 0;
        }
        let Some(turn) = turns.order.get(turns.next).cloned() else {
            return false;
        };
        turns.next += 1;
        turns.turn_end = Some(now.saturating_add(turns.time_on_each_core));
        // One epoch for the turn: every engine of it, restarts included, follows one schedule.
        turns.pattern = turns.load.schedule().map(|schedule| TurnPattern {
            schedule,
            monotonic: crate::schedule::now(),
            clock: now,
        });
        turns.paused.clear();
        let round = turns.round;
        self.emit(EventKind::TurnStarted {
            round,
            core: turn.core,
            cpus: turn.cpus.clone(),
        });
        for &cpu in &turn.cpus {
            self.start_mlucas(&mlucas, cpu, 0);
        }
        self.open_turn = Some((round, turn));
        true
    }

    /// Reports the end of the running turn, if one runs: completed unless a stop or an abort cut
    /// it.
    fn close_turn(&mut self) {
        let Some((round, turn)) = self.open_turn.take() else {
            return;
        };
        let completed = match self.phase {
            Phase::Running => self.turn_over(),
            Phase::Ending => true,
            Phase::Stopping => false,
        };
        let load = self.turns.as_ref().and_then(|turns| {
            turns.pattern.map(|_| LoadIdle {
                pattern: turns.load,
                pauses: pauses(&turns.paused, &turn.cpus),
            })
        });
        self.emit(EventKind::TurnEnded {
            round,
            core: turn.core,
            cpus: turn.cpus,
            completed,
            load,
        });
    }

    fn mlucas(&self) -> Option<&Mlucas> {
        match &self.settings.plan.work {
            Work::Mlucas { mlucas, .. }
            | Work::CoreByCore { mlucas, .. }
            | Work::ProcessorAndMemory { mlucas, .. } => Some(mlucas),
            Work::Diagnostic { .. } | Work::Memory(_) => None,
        }
    }

    /// A new empty directory for an engine.
    fn workdir(&mut self, name: &str) -> io::Result<PathBuf> {
        self.sequence += 1;
        let directory = self
            .settings
            .directory
            .join(format!("{name}-{}", self.sequence));
        std::fs::create_dir(&directory)?;
        Ok(directory)
    }

    fn start_mlucas(&mut self, mlucas: &Mlucas, cpu: u32, index: usize) {
        let Some(length) = mlucas
            .lengths
            .get(index % mlucas.lengths.len().max(1))
            .copied()
        else {
            return;
        };
        let largest = mlucas
            .lengths
            .iter()
            .map(|length| length.kilo)
            .max()
            .unwrap_or(length.kilo);
        let watchdog = self.settings.bounds.mlucas_watchdog(largest);
        let role = Role::Mlucas {
            cpu,
            index,
            length,
            slice: mlucas.slice,
            watchdog,
        };
        let pattern = self.turns.as_ref().and_then(|turns| turns.pattern);
        let started = self
            .workdir(&format!("mlucas-{cpu}"))
            .and_then(|directory| {
                Proc::mlucas(
                    &self.settings.guard,
                    self.lock.engines(),
                    &directory,
                    &mlucas.program,
                    role,
                    pattern,
                    self.clock.now(),
                )
            });
        self.started(Unit::Cpu(cpu), started);
    }

    fn start_diagnostic(&mut self, program: &std::path::Path, cpus: &[u32]) {
        let seconds = match self.settings.plan.span {
            Span::Time(time) => time,
            // Until stopped: a month, ended by the stop.
            Span::Rounds(_) | Span::UntilStopped | Span::Settle { .. } => {
                Duration::from_hours(30 * 24)
            }
        };
        let deadline = self
            .clock
            .now()
            .saturating_add(seconds)
            .saturating_add(self.settings.bounds.diagnostic_allowance);
        let role = Role::Diagnostic {
            deadline,
            per_test: self.settings.bounds.diagnostic_test,
        };
        let started = self.workdir("opendcdiag").and_then(|directory| {
            Proc::diagnostic(
                &self.settings.guard,
                self.lock.engines(),
                &directory,
                program,
                cpus,
                seconds,
                role,
                self.clock.now(),
            )
        });
        self.started(Unit::Diagnostic, started);
    }

    fn start_memory(&mut self, memory: &Memory) {
        let span = self.settings.plan.span.clone();
        let role = Role::Memory {
            silence: self.settings.bounds.worker_silence,
        };
        let seed = self.settings.seed;
        let started = self.workdir("cautes-ramtest").and_then(|directory| {
            Proc::memory(
                &self.settings.guard,
                self.lock.engines(),
                &directory,
                memory,
                &span,
                seed,
                role,
                self.clock.now(),
            )
        });
        self.started(Unit::Memory, started);
    }

    fn started(&mut self, unit: Unit, started: io::Result<Proc>) {
        self.units.entry(unit).or_default();
        match started {
            Ok(mut proc) => {
                proc.witness(self.settings.evidence.clone());
                self.procs.push(proc);
            }
            Err(error) => {
                tracing::warn!(?unit, %error, "an engine could not be started");
                self.tally(unit, End::Aborted(Abort::NotStarted));
                self.abort(Abort::NotStarted);
            }
        }
    }

    /// Commands and samples.
    fn receive(&mut self) {
        loop {
            match self.commands.try_recv() {
                Ok(Command::Stop(reason)) => self.stop(reason),
                Ok(Command::End) => self.end(),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        let mut samples = Vec::new();
        if let Some(receiver) = &self.samples {
            while let Ok(sample) = receiver.try_recv() {
                samples.push(sample);
            }
        }
        for sample in samples {
            self.observe(&sample);
            self.kernel_errors(&sample.counters);
            let action = self.watch.check(&self.settings.safety, &sample);
            let throttled = self.throttling.sample(&sample.counters);
            let settled = self.settling.as_mut().and_then(|settling| {
                sample
                    .sensors
                    .value()
                    .and_then(|sensors| settling.observe(sample.at, sensors))
            });
            self.emit(EventKind::Sample(Box::new(sample)));
            // The temperatures settled: the scheduled end of a Cooling test.
            if let Some(settled) = settled
                && self.phase == Phase::Running
            {
                self.emit(EventKind::Settled(settled));
                self.end();
            }
            if let Some(duration) = throttled {
                self.emit(EventKind::Throttled { duration });
            }
            match action {
                // Once stopping, a safety stop changes nothing (stop() ignores it).
                Some(Action::Stop(stop)) => self.stop(StopReason::Safety(stop)),
                Some(Action::SwitchedToBattery) => self.emit(EventKind::SwitchedToBattery),
                None => {}
            }
        }
    }

    /// What an error is stamped with: the package temperature and the clocks of a sample.
    fn observe(&mut self, sample: &Sample) {
        if let Some(sensors) = sample.sensors.value() {
            self.temperature =
                crate::safety::package_temperature(sensors, &self.settings.safety.temperatures);
        }
        if let Some(cpus) = sample.clocks.value().and_then(|clocks| clocks.cpus.value()) {
            self.clocks = cpus
                .iter()
                .filter_map(|clock| clock.current.value().map(|current| (clock.id, current.khz)))
                .collect();
        }
    }

    /// Errors the kernel counted since the last sample: EDAC, machine checks, deferred errors.
    fn kernel_errors(&mut self, counters: &Reading<Counters>) {
        let Reading::Value(counters) = counters else {
            return;
        };
        let mut now: Vec<(String, u64)> = Vec::new();
        let mut rises: Vec<(String, u64)> = Vec::new();
        if let Reading::Value(controllers) = &counters.edac {
            for controller in controllers {
                if let Reading::Value(count) = controller.corrected {
                    now.push((format!("edac {} corrected", controller.name), count));
                }
                if let Reading::Value(count) = controller.uncorrected {
                    now.push((format!("edac {} uncorrected", controller.name), count));
                }
            }
        }
        if let Reading::Value(count) = counters.interrupts.machine_check {
            now.push(("machine check".to_owned(), count));
        }
        if let Reading::Value(count) = counters.interrupts.deferred_error {
            now.push(("deferred error".to_owned(), count));
        }
        if let Some(before) = &self.counters {
            for (counter, count) in &now {
                let earlier = before
                    .iter()
                    .find(|(name, _)| name == counter)
                    .map(|(_, count)| *count);
                if let Some(earlier) = earlier
                    && *count > earlier
                {
                    rises.push((counter.clone(), count - earlier));
                }
            }
        }
        self.counters = Some(now);
        for (counter, by) in rises {
            self.emit(EventKind::Error(RunError {
                kind: ErrorKind::ReportedByKernel,
                unit: Unit::Machine,
                detail: ErrorDetail::Kernel { counter, by },
                output: None,
                temperature: None,
                clock_khz: None,
            }));
            // The run cannot pass after the kernel counted an error.
            self.tally(Unit::Machine, End::Failed);
            self.on_error();
        }
    }

    /// Stops the run: every engine is asked to stop and none starts.
    fn stop(&mut self, reason: StopReason) {
        if self.phase == Phase::Stopping {
            return;
        }
        self.phase = Phase::Stopping;
        self.stop_reason = Some(reason);
        self.emit(EventKind::Stopping(reason));
        let now = self.clock.now();
        let bounds = self.settings.bounds;
        for proc in &mut self.procs {
            proc.ask(Asked::Stop, now, &bounds);
        }
    }

    fn abort(&mut self, abort: Abort) {
        if self.phase == Phase::Stopping {
            return;
        }
        self.emit(EventKind::Aborted(abort));
        self.phase = Phase::Stopping;
        let now = self.clock.now();
        let bounds = self.settings.bounds;
        for proc in &mut self.procs {
            proc.ask(Asked::Stop, now, &bounds);
        }
    }

    /// The scheduled end: no new engine; the running ones end as scheduled once they have
    /// verified work (the watchdog ends those that never do).
    fn end(&mut self) {
        if self.phase == Phase::Running {
            self.phase = Phase::Ending;
        }
    }

    /// Reads every engine, and judges those that have ended.
    fn service(&mut self) {
        let now = self.clock.now();
        let mut finished = Vec::new();
        let mut events = Vec::new();
        for (index, proc) in self.procs.iter_mut().enumerate() {
            if let Err(error) = proc.service(now, &mut events) {
                tracing::warn!(%error, "reading an engine failed");
            }
            if proc.is_finished() {
                finished.push(index);
            }
        }
        for event in events {
            if let EventKind::Error(_) = &event {
                self.on_error();
            }
            self.emit(event);
        }
        for index in finished.into_iter().rev() {
            let proc = self.procs.remove(index);
            self.finish(&proc);
        }
    }

    fn on_error(&mut self) {
        if self.settings.first_error == FirstError::Stop && self.phase != Phase::Stopping {
            self.stop(StopReason::FirstError);
        }
    }

    /// Judges an ended engine, reports it, and starts what follows it.
    fn finish(&mut self, proc: &Proc) {
        let unit = proc.unit();
        if let (Role::Mlucas { cpu, .. }, Some((first, last)), Some(turns)) =
            (proc.role(), proc.windows(), self.turns.as_mut())
        {
            turns.paused.entry(cpu).or_default().extend(first..=last);
        }
        let (judgement, output) = proc.judge();
        if let Some((kind, detail)) = judgement.error.clone() {
            self.emit(EventKind::Error(RunError {
                kind,
                unit,
                detail,
                output,
                temperature: None,
                clock_khz: None,
            }));
            self.on_error();
        }
        // A slice whose rotation met the scheduled end is that end; met by a stop, a stop.
        let end = match judgement.end {
            End::Slice if self.phase == Phase::Stopping => End::Stopped,
            End::Slice if self.phase == Phase::Ending || self.turn_over() => End::Pass,
            end @ (End::Slice
            | End::Pass
            | End::Stopped
            | End::NothingVerified
            | End::Failed
            | End::Aborted(_)) => end,
        };
        self.tally(unit, end);
        let restart = match proc.role() {
            Role::Mlucas { cpu, .. } => self.may_restart(cpu, end),
            Role::Diagnostic { .. } | Role::Memory { .. } => false,
        };
        match end {
            // The worker backed off (its status 3): the safety stop "Short of Memory".
            End::Aborted(Abort::ShortOfMemory) => {
                self.stop(StopReason::Safety(SafetyStop::ShortOfMemory));
            }
            End::Failed if proc.backed_off() => {
                self.stop(StopReason::Safety(SafetyStop::ShortOfMemory));
            }
            End::Aborted(abort) => self.abort(abort),
            End::Slice | End::Failed
                if restart && self.phase == Phase::Running && !self.turn_over() =>
            {
                if let (Role::Mlucas { cpu, index, .. }, Some(mlucas)) =
                    (proc.role(), self.mlucas().cloned())
                {
                    self.start_mlucas(&mlucas, cpu, index + 1);
                }
            }
            End::Pass | End::Stopped | End::NothingVerified | End::Slice | End::Failed => {}
        }
        if unit == Unit::Memory
            && matches!(self.settings.plan.work, Work::ProcessorAndMemory { .. })
        {
            // The memory worker sets the end of Processor and Memory.
            self.end();
        }
    }

    /// Counts the failures in a row on a CPU; whether it may start again after this end.
    fn may_restart(&mut self, cpu: u32, end: End) -> bool {
        let failures = self.failures.entry(cpu).or_default();
        if end == End::Failed {
            *failures += 1;
        } else {
            *failures = 0;
        }
        *failures < RESTARTS
    }

    /// Whether the running Core by Core turn has reached its end.
    fn turn_over(&self) -> bool {
        let now = self.clock.now();
        self.turns
            .as_ref()
            .and_then(|turns| turns.turn_end)
            .is_some_and(|end| now >= end)
    }

    fn tally(&mut self, unit: Unit, end: End) {
        let tally = self.units.entry(unit).or_default();
        match end {
            End::Pass => tally.passed += 1,
            End::Slice => {}
            End::Stopped => tally.stopped += 1,
            End::NothingVerified => tally.nothing += 1,
            End::Failed => tally.failed = true,
            End::Aborted(_) => tally.aborted = true,
        }
    }

    /// The clock: the scheduled end, the turns, rotations, watchdogs, deadlines, stop bounds.
    fn watch(&mut self) {
        let now = self.clock.now();
        if self.deadline.is_some_and(|deadline| now >= deadline) {
            self.end();
        }
        let turn_over = self
            .turns
            .as_ref()
            .and_then(|turns| turns.turn_end)
            .is_some_and(|end| now >= end);
        let bounds = self.settings.bounds;
        let phase = self.phase;
        for proc in &mut self.procs {
            proc.watch(now, phase == Phase::Ending || turn_over, &bounds);
        }
    }

    /// When no engine runs: starts the next turn, or says the run is over.
    fn advance(&mut self) -> bool {
        if self.phase != Phase::Running || self.turns.is_none() {
            return false;
        }
        self.close_turn();
        self.next_turn()
    }

    /// Waits for any engine to have something, at most a slice.
    fn wait(&self) {
        let fds: Vec<Option<BorrowedFd<'_>>> = self.procs.iter().flat_map(Proc::fds).collect();
        if let Err(error) = crate::process::poll_in(&fds, Some(SLICE)) {
            tracing::warn!(%error, "waiting on the engines failed");
            thread::sleep(SLICE);
        }
    }
}

/// The pauses of a core: the idle windows every one of its CPUs was confirmed stopped in, so two
/// threads that paused in different windows share no pause.
fn pauses(paused: &BTreeMap<u32, BTreeSet<u64>>, cpus: &[u32]) -> u64 {
    let Some((first, rest)) = cpus.split_first() else {
        return 0;
    };
    let Some(windows) = paused.get(first) else {
        return 0;
    };
    let shared = windows
        .iter()
        .filter(|window| {
            rest.iter()
                .all(|cpu| paused.get(cpu).is_some_and(|other| other.contains(window)))
        })
        .count();
    u64::try_from(shared).unwrap_or(u64::MAX)
}

/// Ends a guard: a request on its control channel.
fn control(guarded: &mut crate::process::Guarded, control: Control) {
    if let Err(error) = guarded.send(control) {
        tracing::warn!(%error, "a guard did not take a request");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_pauses_only_in_the_windows_every_thread_paused_in() {
        let paused = |entries: &[(u32, &[u64])]| -> BTreeMap<u32, BTreeSet<u64>> {
            entries
                .iter()
                .map(|(cpu, windows)| (*cpu, windows.iter().copied().collect()))
                .collect()
        };
        // Thread A confirmed only in window 1, thread B only in window 2: no pause of the core.
        assert_eq!(pauses(&paused(&[(0, &[1]), (16, &[2])]), &[0, 16]), 0);
        // A thread with no confirmed window leaves the core with none.
        assert_eq!(pauses(&paused(&[(0, &[1, 2])]), &[0, 16]), 0);
        // Shared windows count once each.
        assert_eq!(
            pauses(&paused(&[(0, &[0, 1, 2, 3]), (16, &[1, 2, 5])]), &[0, 16]),
            2
        );
        // One thread: every window it paused in, a restart's included (the union of the ranges).
        let mut restarted = paused(&[(3, &[0, 1, 2])]);
        restarted.entry(3).or_default().extend(4..=6);
        assert_eq!(pauses(&restarted, &[3]), 6);
        assert_eq!(pauses(&BTreeMap::new(), &[]), 0);
    }
}
