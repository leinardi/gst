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

//! The state of a run (docs/architecture.md, "Verdicts and state"): a plain value changed only by
//! [`RunState::apply`], so the supervisor, the window and the history (replaying a record) read
//! the same run the same way. It holds the phase, the state of every logical CPU, the errors with
//! the temperature and clock at their moment, the event log, the steps of a sequence with a verdict
//! each, and the run's outcome: its verdict and the "then …" that followed an error. It holds no
//! text: the window words it (docs/internal/ui.md, "Verdict card", "Events").

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::Duration,
};

use machine::{
    Reading,
    counters::Counters,
    sampler::Sample,
    sensors::{ChannelKind, SensorId},
};

use crate::{
    plan::{Plan, Span, Turn, Work},
    sequence::OnFailure,
    supervisor::{
        Abort, ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, SafetyStop, StopReason, Unit,
        UnitResult,
    },
    test::{CoreRef, Kind},
};

/// How many errors are kept with their details; past it they are only counted.
pub const ERROR_CAP: usize = 1000;

/// How many lines of the event log are kept, the newest: ui.md shows up to 400.
pub const LOG_CAP: usize = 400;

/// What the CPU map shows for one step: which CPUs it tests and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    /// All Cores, Processor Diagnostic, Cooling, Processor and Memory: these CPUs, all at once.
    Selected {
        /// The CPUs under test.
        cpus: BTreeSet<u32>,
    },
    /// Core by Core: one turn after another.
    CoreByCore {
        /// The turns of a round.
        turns: Vec<Turn>,
        /// The CPUs of the cores to skip.
        skipped: BTreeSet<u32>,
        /// The rounds, when the test runs a number of them.
        rounds: Option<u64>,
    },
    /// The memory test: its result is not per CPU.
    Memory {
        /// The worker's threads: the first this many CPUs show "Running".
        threads: u32,
    },
}

impl Layout {
    /// The layout of a plan; `skipped` are the CPUs of the cores Core by Core skips, which the
    /// plan leaves out.
    #[must_use]
    pub fn of(plan: &Plan, skipped: BTreeSet<u32>) -> Self {
        match &plan.work {
            Work::Mlucas { cpus, .. }
            | Work::Diagnostic { cpus, .. }
            | Work::ProcessorAndMemory { cpus, .. } => Self::Selected {
                cpus: cpus.iter().copied().collect(),
            },
            Work::CoreByCore { turns, .. } => Self::CoreByCore {
                turns: turns.clone(),
                skipped,
                rounds: match plan.span {
                    Span::Rounds(rounds) => Some(u64::from(rounds)),
                    Span::Time(_) | Span::UntilStopped | Span::Settle { .. } => None,
                },
            },
            Work::Memory(memory) => Self::Memory {
                threads: memory.threads,
            },
        }
    }
}

/// One step of a run: a single test is a run of one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepSetup {
    /// Its test.
    pub kind: Kind,
    /// What it tests; none when its test is not available on this machine, so it is skipped.
    pub layout: Option<Layout>,
}

/// What a run is, as far as its state needs to know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    /// The steps, in order (a sequence's repeats spelled out).
    pub steps: Vec<StepSetup>,
    /// What a failed step does to the sequence (rule 17).
    pub on_failure: OnFailure,
    /// Every logical CPU of the machine, in order.
    pub cpus: Vec<u32>,
    /// The core of each logical CPU; a CPU missing here counts as a core of its own.
    pub cores: BTreeMap<u32, CoreRef>,
    /// The processor's temperature sensors: an error records the hottest of them.
    pub temperatures: Vec<SensorId>,
}

/// The phase of a run (ui.md, "Phases").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// A Memory or Processor and Memory step takes its memory.
    Preparing,
    /// The work runs (also between two steps of a sequence).
    Running,
    /// Every engine is being stopped.
    Stopping,
    /// The run is over.
    Done,
}

/// The state of one logical CPU (ui.md, "States").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuState {
    /// "Not yet tested".
    NotYetTested,
    /// "Waiting".
    Waiting,
    /// "Running".
    Running,
    /// "Passed".
    Passed,
    /// "Failed".
    Failed,
    /// "Skipped".
    Skipped,
    /// "Not part of this test".
    NotPartOfTest,
    /// "Not selected".
    NotSelected,
    /// "No errors before the stop".
    NoErrorsBeforeStop,
    /// No word: a CPU the memory test does not run on.
    Idle,
}

/// Why a run or a step was aborted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbortReason {
    /// A safety stop.
    Safety(SafetyStop),
    /// The supervisor could not go on.
    Engine(Abort),
    /// It reached its scheduled end with an engine that proved nothing (every diagnostic test
    /// skipped, a Mlucas that verified no radix set): never a pass.
    NothingVerified,
}

/// Where a run was when the machine froze or restarted (ui.md, the "where" of an interrupted run).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The step, from 0, in a run of more than one step.
    pub step: Option<usize>,
    /// The Core by Core turn that ran.
    pub turn: Option<TurnPlace>,
}

/// A Core by Core turn and how far into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnPlace {
    /// The core.
    pub core: CoreRef,
    /// Its CPUs under test.
    pub cpus: Vec<u32>,
    /// The round, from 0.
    pub round: u64,
    /// Which turn of its round, from 0.
    pub index: usize,
    /// The time into the turn.
    pub into_turn: Duration,
}

/// A run the machine's freeze or restart cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interruption {
    /// The time into the run of its record's last line.
    pub after: Duration,
    /// Where it was.
    pub place: Place,
}

/// A verdict (docs/architecture.md, "Verdicts and state").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every step ran to its end, verified, with no error.
    Passed,
    /// An error was found: whatever happened after it.
    Failed,
    /// The user stopped it.
    Stopped,
    /// It could not go on, or a safety stop ended it.
    Aborted(AbortReason),
    /// The machine froze or restarted.
    Interrupted(Interruption),
}

/// What happened after the first error of a failed run: the "then …" of its sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    /// The user stopped it this long into the run.
    Stopped {
        /// How: "Stop", the window closed, GST quit.
        by: StopReason,
        /// The time into the run.
        after: Duration,
    },
    /// It was aborted.
    Aborted(AbortReason),
    /// "Stop at the first error" ended it this long into the run.
    FirstError {
        /// The time into the run.
        after: Duration,
    },
    /// The machine froze or restarted.
    Interrupted(Interruption),
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The verdict.
    pub verdict: Verdict,
    /// For a failed run, what ended it, if not its scheduled end.
    pub then: Option<Then>,
    /// How long it ran.
    pub duration: Duration,
    /// The steps that ran.
    pub steps_ran: usize,
    /// The steps skipped because their test is not available here.
    pub steps_skipped: usize,
}

/// The state of a step in the steps strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepState {
    /// Not reached (yet).
    Waiting,
    /// It runs.
    Running,
    /// Its test is not available on this machine.
    Skipped,
    /// It ended, with this verdict: also where a run stopped, was aborted or was interrupted
    /// (rule 24).
    Ended(Verdict),
}

/// An error and its moment.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorEntry {
    /// The error.
    pub error: RunError,
    /// The time into the run.
    pub at: Duration,
    /// The step, from 0.
    pub step: usize,
    /// The logical CPUs it concerns; none for memory and the kernel.
    pub cpus: Vec<u32>,
    /// The hottest processor temperature of the last sample, in millidegrees Celsius.
    pub temperature: Option<i64>,
    /// The clock of its CPU in the last sample, in kHz, for an error on one CPU.
    pub clock_khz: Option<u64>,
}

/// The errors so far, counted as the sentences count them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Processor errors: Mlucas and OpenDCDiag.
    pub processor: u64,
    /// Memory errors: wrong words.
    pub memory: u64,
    /// Errors the kernel counted, summed.
    pub kernel: u64,
}

/// A line of the event log (ui.md, "Events").
#[derive(Clone, Debug, PartialEq)]
pub enum LogKind {
    /// "Started {run title}".
    Started,
    /// "Core {n} finished its turn[ in round {r}]: no errors" or "…: error found".
    TurnEnded {
        /// The core.
        core: CoreRef,
        /// The round, from 0.
        round: u64,
        /// Whether it had an error.
        failed: bool,
    },
    /// "Took {size} of memory; {x} GiB of it could be locked in place".
    MemoryTaken {
        /// Bytes taken.
        bytes: u64,
        /// Bytes locked.
        locked_bytes: u64,
    },
    /// "Step {i} finished: {test title}".
    StepFinished {
        /// The step, from 0.
        step: usize,
    },
    /// "Step {i} skipped: {test title} is not available on this machine".
    StepSkipped {
        /// The step, from 0.
        step: usize,
    },
    /// The short text of an error.
    Error(Box<ErrorEntry>),
    /// "The processor throttled for {duration}".
    Throttled {
        /// How long, by the kernel's counter.
        duration: Duration,
    },
    /// "Stop requested by you", "Stopped: the window was closed", "Stopped: GST was quit",
    /// "Safety stop: …".
    Stop(StopReason),
    /// "Ended: {verdict}", always the last line.
    Ended(Verdict),
}

/// A line of the event log and its time into the run.
#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    /// The time into the run.
    pub at: Duration,
    /// What.
    pub kind: LogKind,
}

/// What cut a run short; the first one wins, but a freeze is always the last word.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Cut {
    Stop { by: StopReason, at: Duration },
    Abort(AbortReason),
    FirstError { at: Duration },
    Interrupted(Interruption),
}

/// A Core by Core turn that runs.
#[derive(Clone, Debug)]
struct OpenTurn {
    core: CoreRef,
    cpus: Vec<u32>,
    round: u64,
    index: usize,
    since: Duration,
    failed: bool,
}

/// What one step did.
#[derive(Clone, Debug)]
struct Track {
    state: StepState,
    failed: BTreeSet<u32>,
    errors: u64,
    units: BTreeMap<Unit, UnitResult>,
    turns_done: BTreeMap<u32, u64>,
    open_turn: Option<OpenTurn>,
    turns_in_round: (u64, usize),
    memory_progress: u64,
    preparing: Option<(u64, u64)>,
}

impl Track {
    const fn new(state: StepState) -> Self {
        Self {
            state,
            failed: BTreeSet::new(),
            errors: 0,
            units: BTreeMap::new(),
            turns_done: BTreeMap::new(),
            open_turn: None,
            turns_in_round: (0, 0),
            memory_progress: 0,
            preparing: None,
        }
    }
}

/// The kernel's throttle time of each CPU so far, and the episode being summed.
#[derive(Clone, Debug, Default)]
struct Throttling {
    last_ms: BTreeMap<u32, u64>,
    episode_ms: u64,
}

/// The state of a run.
#[derive(Clone, Debug)]
pub struct RunState {
    setup: Setup,
    phase: Phase,
    started: Option<Duration>,
    now: Duration,
    frozen: Option<Duration>,
    step: Option<usize>,
    tracks: Vec<Track>,
    errors: Vec<ErrorEntry>,
    dropped_errors: u64,
    counts: Counts,
    memory_lines: u64,
    /// A unit ended Failed: never without an error from the supervisor, but a record could say so.
    unit_failed: bool,
    /// The CPUs that had an error, in any step.
    failed_cpus: BTreeSet<u32>,
    first_kind: BTreeMap<u32, ErrorKind>,
    log: VecDeque<LogEntry>,
    dropped_log: u64,
    cut: Option<Cut>,
    outcome: Option<Outcome>,
    temperature: Option<i64>,
    clocks: BTreeMap<u32, u64>,
    throttling: Throttling,
}

impl RunState {
    /// A run about to start: every step waits, or is marked skipped once the run reaches it.
    #[must_use]
    pub fn new(setup: Setup) -> Self {
        let tracks = setup
            .steps
            .iter()
            .map(|_| Track::new(StepState::Waiting))
            .collect();
        Self {
            setup,
            phase: Phase::Running,
            started: None,
            now: Duration::ZERO,
            frozen: None,
            step: None,
            tracks,
            errors: Vec::new(),
            dropped_errors: 0,
            counts: Counts::default(),
            memory_lines: 0,
            unit_failed: false,
            failed_cpus: BTreeSet::new(),
            first_kind: BTreeMap::new(),
            log: VecDeque::new(),
            dropped_log: 0,
            cut: None,
            outcome: None,
            temperature: None,
            clocks: BTreeMap::new(),
            throttling: Throttling::default(),
        }
    }

    /// The setup it was made with.
    #[must_use]
    pub const fn setup(&self) -> &Setup {
        &self.setup
    }

    /// The phase.
    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.phase
    }

    /// The time into the run: it no longer advances once the run is stopping.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        let now = self.frozen.unwrap_or(self.now);
        self.started
            .map_or(Duration::ZERO, |started| now.saturating_sub(started))
    }

    /// Whether the run has found an error: then it is failed, whatever happens after it.
    #[must_use]
    pub fn failed(&self) -> bool {
        let counts = self.counts();
        self.unit_failed || counts.processor + counts.memory + counts.kernel > 0
    }

    /// The errors so far, counted.
    #[must_use]
    pub const fn counts(&self) -> Counts {
        let mut counts = self.counts;
        if self.memory_lines > counts.memory {
            counts.memory = self.memory_lines;
        }
        counts
    }

    /// The errors kept with their details, the first [`ERROR_CAP`]; and how many more there were.
    #[must_use]
    pub fn errors(&self) -> (&[ErrorEntry], u64) {
        (&self.errors, self.dropped_errors)
    }

    /// Each core with a processor error and the first kind of error seen on it.
    #[must_use]
    pub fn failed_cores(&self) -> BTreeMap<CoreRef, ErrorKind> {
        let mut cores = BTreeMap::new();
        for (cpu, kind) in &self.first_kind {
            cores.entry(self.core_of(*cpu)).or_insert(*kind);
        }
        cores
    }

    /// The event log, oldest first: the newest [`LOG_CAP`] lines; and how many older ones were
    /// dropped.
    pub fn log(&self) -> (impl Iterator<Item = &LogEntry>, u64) {
        (self.log.iter(), self.dropped_log)
    }

    /// The steps, for the steps strip.
    #[must_use]
    pub fn steps(&self) -> Vec<StepState> {
        self.tracks
            .iter()
            .map(|track| track.state.clone())
            .collect()
    }

    /// The step that runs or last ran, from 0.
    #[must_use]
    pub const fn step(&self) -> Option<usize> {
        self.step
    }

    /// The step the next start of the supervisor runs, from 0; none when the run is over or
    /// ending (its last step ended, a failed step ended a sequence that stops, a stop or an abort
    /// came).
    #[must_use]
    pub fn next_step(&self) -> Option<usize> {
        if self.phase == Phase::Done || self.cut.is_some() {
            return None;
        }
        let from = self.step.map_or(0, |step| step + 1);
        (from..self.tracks.len()).find(|&step| self.setup.steps[step].layout.is_some())
    }

    /// While preparing: the bytes taken and the bytes to take.
    #[must_use]
    pub fn preparing(&self) -> Option<(u64, u64)> {
        if self.phase != Phase::Preparing {
            return None;
        }
        self.track().and_then(|track| track.preparing)
    }

    /// The Core by Core turn that runs, and how far into it.
    #[must_use]
    pub fn turn(&self) -> Option<TurnPlace> {
        let turn = self.track()?.open_turn.as_ref()?;
        Some(TurnPlace {
            core: turn.core,
            cpus: turn.cpus.clone(),
            round: turn.round,
            index: turn.index,
            into_turn: self.now.saturating_sub(turn.since),
        })
    }

    /// How the run ended, once it has.
    #[must_use]
    pub const fn outcome(&self) -> Option<&Outcome> {
        self.outcome.as_ref()
    }

    /// The state of every logical CPU, for the step that runs or last ran.
    #[must_use]
    pub fn cpus(&self) -> Vec<(u32, CpuState)> {
        self.setup
            .cpus
            .iter()
            .map(|&cpu| (cpu, self.cpu_state(cpu)))
            .collect()
    }

    /// The state of one logical CPU, for the step that runs or last ran (ui.md, "Which state a
    /// CPU has").
    #[must_use]
    pub fn cpu_state(&self, cpu: u32) -> CpuState {
        // Any CPU with an error so far is "Failed", whatever else applies.
        if self.failed_cpus.contains(&cpu) {
            return CpuState::Failed;
        }
        let shown = self.step.or_else(|| self.next_step());
        let (Some(step), Some(track)) = (shown, shown.and_then(|step| self.tracks.get(step)))
        else {
            return CpuState::NotYetTested;
        };
        let Some(layout) = self
            .setup
            .steps
            .get(step)
            .and_then(|setup| setup.layout.as_ref())
        else {
            return CpuState::NotYetTested;
        };
        let live = track.state == StepState::Running;
        let ended = matches!(track.state, StepState::Ended(_));
        match layout {
            Layout::Selected { cpus } => {
                if !cpus.contains(&cpu) {
                    CpuState::NotSelected
                } else if track.failed.contains(&cpu) {
                    CpuState::Failed
                } else if live && self.phase == Phase::Preparing {
                    CpuState::Waiting
                } else if live {
                    CpuState::Running
                } else if ended {
                    let unit = if self.setup.steps[step].kind == Kind::ProcessorDiagnostic {
                        Unit::Diagnostic
                    } else {
                        Unit::Cpu(cpu)
                    };
                    match track.units.get(&unit) {
                        Some(UnitResult::Passed) => CpuState::Passed,
                        Some(UnitResult::Failed) => CpuState::Failed,
                        Some(
                            UnitResult::NoErrorsBeforeStop
                            | UnitResult::NothingVerified
                            | UnitResult::Aborted,
                        )
                        | None => CpuState::NoErrorsBeforeStop,
                    }
                } else {
                    CpuState::NotYetTested
                }
            }
            Layout::CoreByCore {
                turns,
                skipped,
                rounds,
            } => core_by_core(track, turns, skipped, *rounds, cpu),
            Layout::Memory { threads } => {
                let running = live
                    && self.phase == Phase::Running
                    && self
                        .setup
                        .cpus
                        .iter()
                        .take(usize::try_from(*threads).unwrap_or(usize::MAX))
                        .any(|&first| first == cpu);
                if running {
                    CpuState::Running
                } else {
                    CpuState::Idle
                }
            }
        }
    }

    /// Takes one event; once the run is over nothing changes it.
    pub fn apply(&mut self, event: &RunEvent) {
        if self.phase == Phase::Done {
            return;
        }
        let at = event.at;
        self.now = self.now.max(at);
        match &event.kind {
            EventKind::Started => self.on_started(at),
            EventKind::Sample(sample) => self.on_sample(sample, at),
            EventKind::EngineStarted { .. } | EventKind::Verified { .. } => {}
            EventKind::TurnStarted { round, core, cpus } => {
                if let Some(track) = self.track_mut() {
                    let index = if track.turns_in_round.0 == *round {
                        track.turns_in_round.1
                    } else {
                        0
                    };
                    track.turns_in_round = (*round, index + 1);
                    track.open_turn = Some(OpenTurn {
                        core: *core,
                        cpus: cpus.clone(),
                        round: *round,
                        index,
                        since: at,
                        failed: false,
                    });
                }
            }
            EventKind::TurnEnded {
                round,
                core,
                cpus,
                completed,
            } => self.on_turn_ended(*round, *core, cpus, *completed, at),
            EventKind::MemoryPreparing {
                bytes,
                target_bytes,
            } => {
                if let Some(track) = self.track_mut() {
                    track.preparing = Some((*bytes, *target_bytes));
                }
            }
            EventKind::MemoryTaken {
                bytes,
                locked_bytes,
            } => {
                if self.phase == Phase::Preparing {
                    self.phase = Phase::Running;
                }
                self.push_log(
                    at,
                    LogKind::MemoryTaken {
                        bytes: *bytes,
                        locked_bytes: *locked_bytes,
                    },
                );
            }
            EventKind::MemoryProgress { errors, .. } => {
                if let Some(track) = self.track_mut() {
                    track.memory_progress = track.memory_progress.max(*errors);
                }
                self.counts.memory = self.tracks.iter().map(|track| track.memory_progress).sum();
            }
            EventKind::Error(error) => self.on_error(error, at),
            EventKind::Ended { unit, result } => {
                if *result == UnitResult::Failed {
                    self.unit_failed = true;
                    if let Unit::Cpu(cpu) = unit {
                        self.failed_cpus.insert(*cpu);
                    }
                }
                if let Some(track) = self.track_mut() {
                    if *result == UnitResult::Failed {
                        track.errors = track.errors.max(1);
                    }
                    track.units.insert(*unit, *result);
                }
            }
            EventKind::Stopping(reason) => self.on_stopping(*reason, at),
            EventKind::Aborted(abort) => {
                self.cut_by(Cut::Abort(AbortReason::Engine(*abort)), at);
            }
            EventKind::Finished => self.on_finished(at),
            EventKind::Interrupted => self.on_interrupted(at),
        }
    }

    fn track(&self) -> Option<&Track> {
        self.step.and_then(|step| self.tracks.get(step))
    }

    fn track_mut(&mut self) -> Option<&mut Track> {
        self.step.and_then(|step| self.tracks.get_mut(step))
    }

    fn time_into_run(&self, at: Duration) -> Duration {
        self.started
            .map_or(Duration::ZERO, |started| at.saturating_sub(started))
    }

    fn core_of(&self, cpu: u32) -> CoreRef {
        self.setup.cores.get(&cpu).copied().unwrap_or(CoreRef {
            package: 0,
            core: cpu,
        })
    }

    fn push_log(&mut self, at: Duration, kind: LogKind) {
        if self.log.len() == LOG_CAP {
            self.log.pop_front();
            self.dropped_log += 1;
        }
        let at = self.time_into_run(at);
        self.log.push_back(LogEntry { at, kind });
    }

    /// The supervisor started a step: the next one that is available, the unavailable ones before
    /// it skipped.
    fn on_started(&mut self, at: Duration) {
        if self.started.is_none() {
            self.started = Some(at);
            self.push_log(at, LogKind::Started);
        }
        let Some(step) = self.skip_to_next(at) else {
            return;
        };
        self.step = Some(step);
        self.tracks[step].state = StepState::Running;
        let takes_memory = matches!(
            self.setup.steps[step].kind,
            Kind::Memory | Kind::ProcessorAndMemory
        );
        self.phase = if takes_memory {
            Phase::Preparing
        } else {
            Phase::Running
        };
    }

    /// Marks the unavailable steps up to the next available one as skipped; that one.
    fn skip_to_next(&mut self, at: Duration) -> Option<usize> {
        let from = self.step.map_or(0, |step| step + 1);
        for step in from..self.tracks.len() {
            if self.setup.steps[step].layout.is_some() {
                return Some(step);
            }
            if self.tracks[step].state == StepState::Waiting {
                self.tracks[step].state = StepState::Skipped;
                self.push_log(at, LogKind::StepSkipped { step });
            }
        }
        None
    }

    fn on_sample(&mut self, sample: &Sample, at: Duration) {
        if let Some(sensors) = sample.sensors.value() {
            let by_id = sensors.by_id();
            self.temperature = self
                .setup
                .temperatures
                .iter()
                .filter_map(|id| by_id.get(id))
                .flatten()
                .filter(|channel| channel.kind == ChannelKind::Temperature)
                .filter_map(|channel| channel.value.value().copied())
                .max();
        }
        if let Some(cpus) = sample.clocks.value().and_then(|clocks| clocks.cpus.value()) {
            self.clocks = cpus
                .iter()
                .filter_map(|clock| clock.current.value().map(|current| (clock.id, current.khz)))
                .collect();
        }
        self.throttle(&sample.counters, at);
    }

    /// The kernel's throttle time of each CPU: the largest rise of a CPU between two samples
    /// continues an episode, a sample without one ends it with a line. A CPU missing from either
    /// sample counts no rise.
    fn throttle(&mut self, counters: &Reading<Counters>, at: Duration) {
        let Some(cpus) = counters
            .value()
            .and_then(|counters| counters.throttle.value())
        else {
            return;
        };
        let now: BTreeMap<u32, u64> = cpus
            .iter()
            .filter_map(|(cpu, throttle)| {
                throttle
                    .value()
                    .and_then(|throttle| throttle.core_time_ms.value().copied())
                    .map(|ms| (*cpu, ms))
            })
            .collect();
        if now.is_empty() {
            return;
        }
        let rise = now
            .iter()
            .filter_map(|(cpu, ms)| {
                self.throttling
                    .last_ms
                    .get(cpu)
                    .map(|last| ms.saturating_sub(*last))
            })
            .max()
            .unwrap_or(0);
        self.throttling.last_ms = now;
        if rise > 0 {
            self.throttling.episode_ms += rise;
        } else {
            self.end_throttling(at);
        }
    }

    fn end_throttling(&mut self, at: Duration) {
        let episode = std::mem::take(&mut self.throttling.episode_ms);
        if episode > 0 {
            self.push_log(
                at,
                LogKind::Throttled {
                    duration: Duration::from_millis(episode),
                },
            );
        }
    }

    fn on_turn_ended(
        &mut self,
        round: u64,
        core: CoreRef,
        cpus: &[u32],
        completed: bool,
        at: Duration,
    ) {
        let Some(track) = self.track_mut() else {
            return;
        };
        let failed = track.open_turn.take().is_some_and(|turn| turn.failed)
            || cpus.iter().any(|cpu| track.failed.contains(cpu));
        if completed && !failed {
            for cpu in cpus {
                *track.turns_done.entry(*cpu).or_default() += 1;
            }
        }
        if completed || failed {
            self.push_log(
                at,
                LogKind::TurnEnded {
                    core,
                    round,
                    failed,
                },
            );
        }
    }

    fn on_error(&mut self, error: &RunError, at: Duration) {
        let cpus = match (&error.unit, &error.detail) {
            (Unit::Cpu(cpu), _) => vec![*cpu],
            (Unit::Diagnostic, ErrorDetail::Diagnostic { cpus, .. }) => cpus.clone(),
            (Unit::Diagnostic | Unit::Memory | Unit::Machine, _) => Vec::new(),
        };
        match error.kind {
            ErrorKind::WrongResult
            | ErrorKind::Crash
            | ErrorKind::Hang
            | ErrorKind::DiagnosticFailure => {
                self.counts.processor += 1;
                for cpu in &cpus {
                    self.first_kind.entry(*cpu).or_insert(error.kind);
                }
            }
            ErrorKind::Memory => self.memory_lines += 1,
            ErrorKind::ReportedByKernel => {
                let by = match error.detail {
                    ErrorDetail::Kernel { by, .. } => by,
                    ErrorDetail::None
                    | ErrorDetail::Code(_)
                    | ErrorDetail::Signal(_)
                    | ErrorDetail::Exit(_)
                    | ErrorDetail::Diagnostic { .. }
                    | ErrorDetail::Memory(_) => 1,
                };
                self.counts.kernel += by.max(1);
            }
        }
        let step = self.step.unwrap_or(0);
        self.failed_cpus.extend(cpus.iter().copied());
        if let Some(track) = self.track_mut() {
            track.errors += 1;
            track.failed.extend(cpus.iter().copied());
            if let Some(turn) = &mut track.open_turn
                && turn.cpus.iter().any(|cpu| cpus.contains(cpu))
            {
                turn.failed = true;
            }
        }
        let clock_khz = match cpus.as_slice() {
            [cpu] => self.clocks.get(cpu).copied(),
            _ => None,
        };
        let entry = ErrorEntry {
            error: error.clone(),
            at: self.time_into_run(at),
            step,
            cpus,
            temperature: self.temperature,
            clock_khz,
        };
        if self.errors.len() < ERROR_CAP {
            self.errors.push(entry.clone());
        } else {
            self.dropped_errors += 1;
        }
        self.push_log(at, LogKind::Error(Box::new(entry)));
    }

    fn on_stopping(&mut self, reason: StopReason, at: Duration) {
        match reason {
            StopReason::User | StopReason::WindowClosed | StopReason::Quit => {
                self.push_log(at, LogKind::Stop(reason));
                self.cut_by(Cut::Stop { by: reason, at }, at);
            }
            StopReason::Safety(safety) => {
                self.push_log(at, LogKind::Stop(reason));
                self.cut_by(Cut::Abort(AbortReason::Safety(safety)), at);
            }
            StopReason::FirstError => self.cut_by(Cut::FirstError { at }, at),
        }
    }

    /// The first stop or abort decides how the run ends; the time stops advancing.
    fn cut_by(&mut self, cut: Cut, at: Duration) {
        if self.cut.is_none() {
            self.cut = Some(cut);
        }
        if self.phase != Phase::Done {
            self.phase = Phase::Stopping;
            self.frozen.get_or_insert(at);
        }
    }

    /// The supervisor finished a step: its verdict, then the next step or the end of the run.
    fn on_finished(&mut self, at: Duration) {
        let Some(step) = self.step else {
            return;
        };
        let several = self.tracks.len() > 1;
        let verdict = self.step_verdict(step);
        let cut = self.cut.is_some();
        let failed = verdict == Verdict::Failed;
        if let Some(track) = self.track_mut() {
            track.state = StepState::Ended(verdict);
            track.open_turn = None;
        }
        if several && !cut {
            self.push_log(at, LogKind::StepFinished { step });
        }
        let stops = cut || (failed && self.setup.on_failure == OnFailure::Stop);
        if stops {
            self.finish(at);
        } else if self.skip_to_next(at).is_some() {
            // Between two steps: the next start of the supervisor begins it.
            self.phase = Phase::Running;
        } else {
            self.finish(at);
        }
    }

    /// A step's verdict, from its errors, what cut it, and its engines' evidence.
    fn step_verdict(&self, step: usize) -> Verdict {
        let track = &self.tracks[step];
        if track.errors > 0 {
            return Verdict::Failed;
        }
        match &self.cut {
            Some(Cut::Stop { .. } | Cut::FirstError { .. }) => Verdict::Stopped,
            Some(Cut::Abort(reason)) => Verdict::Aborted(*reason),
            Some(Cut::Interrupted(interruption)) => Verdict::Interrupted(interruption.clone()),
            // Without a stop a step passes only when every unit passed: one that ended otherwise
            // proved nothing for some of its time (a turn ended for verifying nothing).
            None if track
                .units
                .values()
                .all(|result| *result == UnitResult::Passed) =>
            {
                Verdict::Passed
            }
            None => Verdict::Aborted(AbortReason::NothingVerified),
        }
    }

    /// The record ends without an end: the machine froze or restarted.
    fn on_interrupted(&mut self, at: Duration) {
        let place = Place {
            step: self.step.filter(|_| self.tracks.len() > 1),
            turn: self.turn(),
        };
        let interruption = Interruption {
            after: self.time_into_run(at),
            place,
        };
        self.cut = Some(Cut::Interrupted(interruption));
        if let Some(step) = self.step
            && self.tracks[step].state == StepState::Running
        {
            self.tracks[step].state = StepState::Ended(self.step_verdict(step));
        }
        self.finish(at);
    }

    /// The run is over: its outcome, and "Ended: …" as the last line.
    fn finish(&mut self, at: Duration) {
        self.end_throttling(at);
        let duration = self.time_into_run(at);
        let after = |when: Duration| when.saturating_sub(self.started.unwrap_or_default());
        let then = if self.failed() {
            match &self.cut {
                None => None,
                Some(Cut::Stop { by, at }) => Some(Then::Stopped {
                    by: *by,
                    after: after(*at),
                }),
                Some(Cut::Abort(reason)) => Some(Then::Aborted(*reason)),
                Some(Cut::FirstError { at }) => Some(Then::FirstError { after: after(*at) }),
                Some(Cut::Interrupted(interruption)) => {
                    Some(Then::Interrupted(interruption.clone()))
                }
            }
        } else {
            None
        };
        let verdict = if self.failed() {
            Verdict::Failed
        } else {
            match &self.cut {
                Some(Cut::Stop { .. } | Cut::FirstError { .. }) => Verdict::Stopped,
                Some(Cut::Abort(reason)) => Verdict::Aborted(*reason),
                Some(Cut::Interrupted(interruption)) => Verdict::Interrupted(interruption.clone()),
                None => self
                    .tracks
                    .iter()
                    .find_map(|track| match &track.state {
                        StepState::Ended(verdict @ Verdict::Aborted(_)) => Some(verdict.clone()),
                        StepState::Ended(
                            Verdict::Passed
                            | Verdict::Failed
                            | Verdict::Stopped
                            | Verdict::Interrupted(_),
                        )
                        | StepState::Waiting
                        | StepState::Running
                        | StepState::Skipped => None,
                    })
                    .unwrap_or(Verdict::Passed),
            }
        };
        let steps_ran = self
            .tracks
            .iter()
            .filter(|track| matches!(track.state, StepState::Ended(_)))
            .count();
        let steps_skipped = self
            .tracks
            .iter()
            .filter(|track| track.state == StepState::Skipped)
            .count();
        self.outcome = Some(Outcome {
            verdict: verdict.clone(),
            then,
            duration,
            steps_ran,
            steps_skipped,
        });
        self.phase = Phase::Done;
        self.push_log(at, LogKind::Ended(verdict));
    }
}

/// A CPU under Core by Core (ui.md, "Which state a CPU has", and rule 25).
fn core_by_core(
    track: &Track,
    turns: &[Turn],
    skipped: &BTreeSet<u32>,
    rounds: Option<u64>,
    cpu: u32,
) -> CpuState {
    if skipped.contains(&cpu) {
        return CpuState::Skipped;
    }
    if !turns.iter().any(|turn| turn.cpus.contains(&cpu)) {
        return CpuState::NotPartOfTest;
    }
    if track.failed.contains(&cpu) {
        return CpuState::Failed;
    }
    let live = track.state == StepState::Running;
    if live
        && track
            .open_turn
            .as_ref()
            .is_some_and(|turn| turn.cpus.contains(&cpu))
    {
        return CpuState::Running;
    }
    let done = track.turns_done.get(&cpu).copied().unwrap_or(0);
    let ended = matches!(track.state, StepState::Ended(_));
    // A run of a time or until stopped: the rounds it ran, once it has ended.
    let rounds = rounds.or_else(|| {
        ended
            .then(|| track.turns_done.values().copied().max())
            .flatten()
    });
    if done > 0 && rounds.is_some_and(|rounds| done >= rounds) {
        CpuState::Passed
    } else if live {
        CpuState::Waiting
    } else if ended && done > 0 {
        CpuState::NoErrorsBeforeStop
    } else {
        CpuState::NotYetTested
    }
}
