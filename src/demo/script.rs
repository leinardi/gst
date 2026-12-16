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

//! The scripted runs of the demo, without GTK (ui.md, "The states of the review controls"): for a
//! state of a run on a machine, the test, the moment the state shows and the run's schedule, planned
//! on the machine's recording as a real start plans it; and the schedule of any start made in the
//! demo. The [`player`](super::player) plays a schedule on the demo's clock with the samples of
//! [`Samples`]. Nothing here is random: the same scenario gives the same events.

use std::{collections::BTreeMap, time::Duration};

use engine::{
    cooling::Settled,
    driver::ramtest::{MemoryError, Reread},
    estimate,
    inventory::{CpuMask, Engine, Inventory},
    plan::{Memory, Plan, Span, Work},
    safety::{Limit, LimitSource, TemperaturePreference},
    session::{Planned, Request, SensorChoice},
    state::{CpuState, Phase, RunState},
    supervisor::{
        ErrorDetail, ErrorKind, EventKind, LoadIdle, RunError, RunEvent, SafetyStop, StopReason,
        Unit,
    },
    test::{
        CoolingMaximum, CoreByCoreOptions, CoreTime, Kind, Length, LoadPattern, Minutes, Options,
        Pattern, Rounds, SettleSensor, Test,
    },
};
use machine::{
    Reading, Reason, Snapshot,
    load::CpuTimes,
    sampler::Sample,
    sensors::{ChannelKind, SensorId},
};

use super::{Case, Machine, State};
use crate::start::{SafetySettings, StartInput};

/// A second.
const SECOND: Duration = Duration::from_secs(1);

/// A minute, in seconds.
const MINUTE: u64 = 60;

/// How long a run that goes on until it is stopped is scheduled for: longer than any review.
const UNTIL_STOPPED: Duration = Duration::from_secs(24 * 60 * MINUTE);

/// How long a stop asked for by the user takes: "It ends as stopped about 8 seconds later"
/// (ui.md, state 8).
pub(crate) const USER_STOP_TAKES: Duration = Duration::from_secs(8);

/// How long an abort takes, from "Stopping" to "Finished".
pub(crate) const ABORT_TAKES: Duration = SECOND;

/// How often a Mlucas worker passes a self-test.
const SELF_TEST_EVERY: Duration = Duration::from_secs(5 * MINUTE);

/// How often OpenDCDiag passes a test.
const DIAGNOSTIC_EVERY: Duration = Duration::from_secs(90);

/// How often the memory worker reports its progress.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// The pause between two steps of a sequence.
const BETWEEN_STEPS: Duration = SECOND;

/// The first process id of the demo's engines.
const FIRST_PID: u32 = 40_000;

/// One thing a schedule does at its time.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Scheduled {
    /// An event, as it is; a unit's end that says Passed is played as Failed for a unit with an
    /// error.
    Event(RunEvent),
    /// A step reaches its scheduled end: a Cooling test's settled temperatures, its units' ends by
    /// their errors, then "Finished".
    EndStep {
        /// When.
        at: Duration,
        /// The step's start of the supervisor, from 1.
        generation: u64,
        /// For a Cooling test that settled, when and on which sensor.
        settled: Option<Settled>,
    },
    /// A stop: "Stopping", then the step's units end and it finishes `takes` later.
    Stop {
        /// When.
        at: Duration,
        /// Why.
        reason: StopReason,
        /// How long the engines take to stop.
        takes: Duration,
    },
}

impl Scheduled {
    /// Its time.
    pub(crate) const fn at(&self) -> Duration {
        match self {
            Self::Event(event) => event.at,
            Self::EndStep { at, .. } | Self::Stop { at, .. } => *at,
        }
    }
}

/// How the processor warms up under load. The other temperatures rise a quarter as much.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heat {
    /// Every processor temperature approaches its idle value plus `rise` (in millidegrees
    /// Celsius, under full load) with the time constant `tau`.
    Approach {
        /// The rise.
        rise: i64,
        /// The time constant.
        tau: Duration,
    },
    /// The hottest processor temperature climbs steadily to `to` (in millidegrees Celsius) at
    /// `by`, the others with it.
    Climb {
        /// The temperature reached.
        to: i64,
        /// When.
        by: Duration,
    },
}

/// How the clocks of the busy CPUs move under load, in thousandths of each CPU's highest clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Clocking {
    /// Near the highest, at 930: nothing holds them back (D's Cooling result).
    #[default]
    Steady,
    /// From 930 down to `to` as the processor warms up: held at its temperature (A).
    Falls {
        /// Where they end.
        to: u64,
    },
    /// At `share` from the second second: held at once by one power limit (B).
    Held {
        /// Where they stay.
        share: u64,
    },
    /// At `first` for `until`, then between `then` and `then` plus `swing`: two power limits
    /// (C).
    Two {
        /// Under the first limit.
        first: u64,
        /// How long the first limit holds.
        until: Duration,
        /// The lower end under the second.
        then: u64,
        /// How far they swing above it, every other sample.
        swing: u64,
    },
}

/// A run of the demo: what it runs, planned on the machine, and what happens when.
#[derive(Clone, Debug)]
pub(crate) struct Scenario {
    /// The start, planned on the machine.
    pub(crate) planned: Planned,
    /// The time into the run its state shows, where the play starts.
    pub(crate) moment: Duration,
    /// What happens, in order of time.
    pub(crate) schedule: Vec<Scheduled>,
    /// The units of each step, by the step's start of the supervisor.
    pub(crate) units: BTreeMap<u64, Vec<Unit>>,
    /// How the processor warms up.
    pub(crate) heat: Heat,
    /// How its clocks move under load.
    pub(crate) clocking: Clocking,
    /// What the window tells about the run.
    pub(crate) outline: crate::run::Outline,
}

/// The engines the demo plans with: every one, installed beside the application.
fn inventory() -> Inventory {
    Inventory::with(std::path::Path::new(crate::config::LIBEXECDIR), Engine::ALL)
}

/// Every logical CPU of the machine.
fn mask(snapshot: &Snapshot) -> CpuMask {
    CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect())
}

/// What a state changes in a run of its test.
#[derive(Clone, Debug, Default)]
struct Script {
    /// The moment the state shows; none: its end.
    moment: Option<Duration>,
    /// Errors, at their times.
    errors: Vec<(Duration, RunError)>,
    /// A stop, ending at the given time into the run.
    stop: Option<(Duration, StopReason, Duration)>,
    /// A Cooling test settles this long into the run; none: it runs its maximum time.
    settles: Option<Duration>,
    /// The time constant of its heat, if not the machine's.
    tau: Option<Duration>,
    /// The temperature the processor climbs to, and when.
    climb: Option<(i64, Duration)>,
    /// How the clocks move under load.
    clocking: Clocking,
    /// The label of the sensor a Cooling test settles on, where it is not the processor's.
    settles_on: Option<&'static str>,
    /// How long each step runs, in order, where it is not Cautes's estimate: a seeded run's.
    lengths: Vec<Duration>,
}

/// Minutes and seconds.
const fn at(minutes: u64, seconds: u64) -> Duration {
    Duration::from_secs(minutes * MINUTE + seconds)
}

impl Scenario {
    /// When the run ends as scheduled: its last step's end, or a stop's.
    pub(crate) fn ends_at(&self) -> Duration {
        self.schedule
            .iter()
            .map(|scheduled| match scheduled {
                Scheduled::Stop { at, takes, .. } => *at + *takes,
                Scheduled::Event(_) | Scheduled::EndStep { .. } => scheduled.at(),
            })
            .max()
            .unwrap_or_default()
    }

    /// The run of a start made in the demo: from its beginning, to its scheduled end.
    pub(crate) fn of_request(request: &Request, snapshot: &Snapshot) -> Self {
        Self::build(request, snapshot, Script::default(), None)
    }

    /// The run of a record the demo seeds into its history (ui.md, "Seeded runs in the prototype"):
    /// `request` on `machine`, whose recording is `snapshot`, each step running as long as
    /// `lengths` gives, together as long as their sum, `errors` at their times; `cut` when the
    /// machine froze at that sum, which becomes the run's moment. A Cooling test settles at its end,
    /// held as the machine's Cooling result is.
    pub(crate) fn of_seeded(
        request: &Request,
        snapshot: &Snapshot,
        machine: Machine,
        lengths: &[Duration],
        errors: Vec<(Duration, RunError)>,
        cut: bool,
    ) -> Self {
        let total: Duration = lengths.iter().sum();
        // The pauses between the steps come out of the last step, so the run lasts its total.
        let gaps = BETWEEN_STEPS * u32::try_from(lengths.len().saturating_sub(1)).unwrap_or(0);
        let mut lengths = lengths.to_vec();
        if let Some(last) = lengths.last_mut() {
            *last = last.saturating_sub(gaps);
            if cut {
                // The step the machine froze in was planned to run on: twice what it ran.
                *last = last.saturating_mul(2);
            }
        }
        let cooling = request.tests.first().map(Test::kind) == Some(Kind::Cooling);
        let script = if cooling {
            cooling_script(machine, total)
        } else {
            Script::default()
        };
        Self::build(
            request,
            snapshot,
            Script {
                moment: cut.then_some(total),
                errors,
                lengths,
                ..script
            },
            Some(machine),
        )
    }

    /// The run of `state` on `machine`, whose recording is `snapshot`, with the safety settings in
    /// force `safety`, at its moment at `now_unix_ms` (it started that long before); none for a
    /// state without a run, and for a test unavailable on the machine (the Cooling result on E
    /// shows its setup page).
    pub(crate) fn of_state(
        state: State,
        machine: Machine,
        case: Case,
        snapshot: &Snapshot,
        safety: SafetySettings,
        sensors: SensorChoice,
        now_unix_ms: u64,
    ) -> Option<Self> {
        let (test, script) = match case {
            Case::MemoryErrors if state == State::FAILING => memory_errors(snapshot)?,
            Case::LoadAndIdle if state == State::PASSED => (
                core_by_core(Rounds::ONE, LoadPattern::LoadAndIdle),
                Script::default(),
            ),
            Case::MemoryErrors
            | Case::LoadAndIdle
            | Case::Plain
            | Case::DerivedPower
            | Case::HiddenFan
            | Case::StartFailed => state_script(state, machine, snapshot)?,
        };
        let mut safety = safety;
        if state.number() == 13 && machine == Machine::Desktop {
            // "the preference for the temperature stop is set to on at 90 for this state"
            safety.temperature = TEMPERATURE_STOP_PREFERENCE;
        }
        let request = StartInput::test(test, safety)
            .with_sensors(sensors)
            .request(now_unix_ms);
        let mut scenario = Self::build(&request, snapshot, script, Some(machine));
        let moment = u64::try_from(scenario.moment.as_millis()).unwrap_or(u64::MAX);
        scenario.planned.info.started_unix_ms = now_unix_ms.saturating_sub(moment);
        scenario.outline.started_unix_ms = scenario.planned.info.started_unix_ms;
        // A test unavailable here never runs: the state shows another page.
        scenario
            .planned
            .plans
            .iter()
            .any(Result::is_ok)
            .then_some(scenario)
    }

    fn build(
        request: &Request,
        snapshot: &Snapshot,
        script: Script,
        machine: Option<Machine>,
    ) -> Self {
        let planned = Planned::new(request, snapshot, &inventory(), &mask(snapshot));
        let outline = crate::run::Outline::new(request, &planned, snapshot);
        let mut schedule = Vec::new();
        let mut units = BTreeMap::new();
        let mut start = Duration::ZERO;
        let mut generation = 0;
        let mut end = Duration::ZERO;
        for plan in planned.plans.iter().flatten() {
            generation += 1;
            let given = usize::try_from(generation - 1)
                .ok()
                .and_then(|index| script.lengths.get(index))
                .copied();
            let length = match (&plan.span, script.settles, given) {
                (Span::Settle { .. }, Some(settles), _) => settles.saturating_sub(start),
                (_, _, Some(given)) => given,
                (
                    Span::Time(_) | Span::Rounds(_) | Span::UntilStopped | Span::Settle { .. },
                    _,
                    None,
                ) => estimate::estimate(plan).unwrap_or(UNTIL_STOPPED),
            };
            let (events, step_units) = step(
                plan,
                generation,
                start,
                length,
                snapshot.memory.info.value(),
            );
            schedule.extend(events.into_iter().map(Scheduled::Event));
            units.insert(generation, step_units);
            end = start + length;
            let settled = match (&plan.span, script.settles) {
                (Span::Settle { .. }, Some(after)) => script
                    .settles_on
                    .and_then(|label| labelled(snapshot, label))
                    .or_else(|| planned.info.safety.temperatures.first().cloned())
                    .map(|sensor| Settled { sensor, after }),
                (Span::Time(_) | Span::Rounds(_) | Span::UntilStopped | Span::Settle { .. }, _) => {
                    None
                }
            };
            schedule.push(Scheduled::EndStep {
                at: end,
                generation,
                settled,
            });
            start = end + BETWEEN_STEPS;
        }
        for (at, error) in script.errors {
            schedule.push(Scheduled::Event(RunEvent {
                generation: 1,
                at,
                kind: EventKind::Error(error),
            }));
        }
        if let Some((ends, reason, takes)) = script.stop {
            let at = ends.saturating_sub(takes);
            schedule.retain(|scheduled| scheduled.at() < at);
            schedule.push(Scheduled::Stop { at, reason, takes });
            end = ends;
        }
        // Stable: at one time the order of making stays.
        schedule.sort_by_key(Scheduled::at);
        let heat = if let Some((to, by)) = script.climb {
            Heat::Climb { to, by }
        } else {
            let (rise, tau) = default_heat(snapshot, &planned, machine);
            Heat::Approach {
                rise,
                tau: script.tau.unwrap_or(tau),
            }
        };
        Self {
            planned,
            moment: script.moment.unwrap_or(end),
            schedule,
            units,
            heat,
            clocking: script.clocking,
            outline,
        }
    }
}

/// The sensor of `snapshot` labelled `label`.
fn labelled(snapshot: &Snapshot, label: &str) -> Option<SensorId> {
    snapshot
        .sensors
        .devices
        .value()
        .into_iter()
        .flatten()
        .flat_map(|device| device.channels.value().into_iter().flatten())
        .find(|channel| channel.label.value().is_some_and(|name| name == label))
        .and_then(|channel| channel.id.clone())
}

/// The heat of a machine, its rise and its time constant: the processor reaches 15 °C below the
/// lowest limit its sensors give, or 35 °C above its idle temperature, at most 95 °C; within a few
/// minutes, faster on a laptop.
fn default_heat(
    snapshot: &Snapshot,
    planned: &Planned,
    machine: Option<Machine>,
) -> (i64, Duration) {
    let processor = &planned.info.safety.temperatures;
    let by_id = snapshot.sensors.by_id();
    let channels: Vec<_> = processor
        .iter()
        .filter_map(|id| by_id.get(id))
        .flatten()
        .filter(|channel| channel.kind == ChannelKind::Temperature)
        .collect();
    let idle = channels
        .iter()
        .filter_map(|channel| channel.value.value().copied())
        .max()
        .unwrap_or(40_000);
    let limit = channels
        .iter()
        .flat_map(|channel| &channel.limits)
        .filter(|limit| limit.discarded.is_none())
        .filter_map(|limit| limit.value.value().copied())
        .filter(|limit| *limit > idle)
        .min();
    let top = limit
        .map_or(idle + 35_000, |limit| limit - 15_000)
        .min(95_000);
    let tau = if machine.is_some_and(Machine::laptop) {
        Duration::from_secs(40)
    } else {
        Duration::from_secs(90)
    };
    ((top - idle).max(5_000), tau)
}

/// The events of one step of `plan`, its start of the supervisor `generation`, from `start` for
/// `length`, on a machine whose memory reads `system`; and its units.
fn step(
    plan: &Plan,
    generation: u64,
    start: Duration,
    length: Duration,
    system: Option<&machine::memory::MemInfo>,
) -> (Vec<RunEvent>, Vec<Unit>) {
    let end = start + length;
    let mut events = vec![RunEvent {
        generation,
        at: start,
        kind: EventKind::Started,
    }];
    let mut push = |at: Duration, kind: EventKind| {
        events.push(RunEvent {
            generation,
            at,
            kind,
        });
    };
    let units = match &plan.work {
        Work::Mlucas { mlucas, cpus } => {
            let kilo = mlucas.lengths.first().map(|length| length.kilo);
            workers(&mut push, cpus, start, end, kilo);
            cpus.iter().copied().map(Unit::Cpu).collect()
        }
        Work::CoreByCore {
            mlucas,
            time_on_each_core,
            load,
            ..
        } => {
            let kilo = mlucas.lengths.first().map(|length| length.kilo);
            turns(
                &mut push,
                plan,
                (*time_on_each_core, *load),
                (start, end),
                kilo,
            );
            Vec::new()
        }
        Work::Diagnostic { .. } => {
            push(
                start,
                EventKind::EngineStarted {
                    unit: Unit::Diagnostic,
                    pid: FIRST_PID,
                    fft_kilo: None,
                },
            );
            let mut at = start + DIAGNOSTIC_EVERY;
            while at < end {
                push(
                    at,
                    EventKind::Verified {
                        unit: Unit::Diagnostic,
                    },
                );
                at += DIAGNOSTIC_EVERY;
            }
            vec![Unit::Diagnostic]
        }
        Work::Memory(memory) => {
            memory_worker(&mut push, memory, &plan.span, (start, end), system);
            vec![Unit::Memory]
        }
        Work::ProcessorAndMemory {
            mlucas,
            cpus,
            memory,
        } => {
            let kilo = mlucas.lengths.first().map(|length| length.kilo);
            memory_worker(&mut push, memory, &plan.span, (start, end), system);
            let taken = (start + estimate::memory_preparation(memory)).min(end);
            workers(&mut push, cpus, taken, end, kilo);
            let mut units: Vec<Unit> = cpus.iter().copied().map(Unit::Cpu).collect();
            units.push(Unit::Memory);
            units
        }
    };
    events.sort_by_key(|event| event.at);
    (events, units)
}

/// Core by Core's turns of `plan` from `start` to `end`, `time_on_each_core` each, round after
/// round, under the load pattern `load`: each turn's workers, and its CPUs passed at its end
/// (played as failed with an error), with a pause in each idle window the turn holds whole.
fn turns(
    push: &mut impl FnMut(Duration, EventKind),
    plan: &Plan,
    (time_on_each_core, load): (Duration, LoadPattern),
    (start, end): (Duration, Duration),
    kilo: Option<u32>,
) {
    let mut turn_start = start;
    let mut round = 0;
    while turn_start < end {
        for turn in plan.round(round, 0) {
            if turn_start >= end {
                break;
            }
            let turn_end = (turn_start + time_on_each_core).min(end);
            push(
                turn_start,
                EventKind::TurnStarted {
                    round,
                    core: turn.core,
                    cpus: turn.cpus.clone(),
                },
            );
            workers(&mut *push, &turn.cpus, turn_start, turn_end, kilo);
            push(
                turn_end,
                EventKind::TurnEnded {
                    round,
                    core: turn.core,
                    cpus: turn.cpus.clone(),
                    completed: true,
                    load: load.schedule().map(|schedule| LoadIdle {
                        pattern: load,
                        pauses: u64::try_from(
                            turn_end.saturating_sub(turn_start).as_millis()
                                / (schedule.load() + schedule.idle()).as_millis(),
                        )
                        .unwrap_or(u64::MAX),
                    }),
                },
            );
            for cpu in &turn.cpus {
                push(
                    turn_end,
                    EventKind::Ended {
                        unit: Unit::Cpu(*cpu),
                        result: engine::supervisor::UnitResult::Passed,
                    },
                );
            }
            turn_start = turn_end;
        }
        round += 1;
    }
}

/// A Mlucas worker on each of `cpus` from `start` to `end`, passing a self-test every
/// [`SELF_TEST_EVERY`], each CPU a little apart.
fn workers(
    push: &mut impl FnMut(Duration, EventKind),
    cpus: &[u32],
    start: Duration,
    end: Duration,
    kilo: Option<u32>,
) {
    for cpu in cpus {
        push(
            start,
            EventKind::EngineStarted {
                unit: Unit::Cpu(*cpu),
                pid: FIRST_PID + cpu,
                fft_kilo: kilo,
            },
        );
        let offset = Duration::from_secs(u64::from(cpu * 7 % 60));
        let mut at = start + SELF_TEST_EVERY.min(end.saturating_sub(start) / 2) + offset;
        while at < end {
            push(
                at,
                EventKind::Verified {
                    unit: Unit::Cpu(*cpu),
                },
            );
            at += SELF_TEST_EVERY;
        }
    }
}

/// The rounds of a memory step of `span` with `left` after the memory is taken, and how long
/// each lasts: Cautes's estimate, or less when a shorter step (a seeded run's) fits its rounds in.
fn memory_rounds(memory: &Memory, span: &Span, left: Duration) -> (u64, Duration) {
    let rounds = match span {
        Span::Rounds(rounds) => u64::from(*rounds),
        Span::Time(_) | Span::UntilStopped | Span::Settle { .. } => u64::MAX,
    };
    let estimated = estimate::memory_round(memory).max(SECOND);
    let fitted = u32::try_from(rounds)
        .ok()
        .filter(|rounds| *rounds > 0)
        .map(|rounds| left / rounds)
        .filter(|fitted| *fitted + SECOND < estimated);
    (rounds, fitted.unwrap_or(estimated).max(SECOND))
}

/// What `system` has left beside a memory test of `size`, in KiB: available, the swap's size and
/// the swap in use.
fn system_left(
    system: Option<&machine::memory::MemInfo>,
    size: u64,
) -> (Option<u64>, Option<u64>, u64) {
    let available_kib = system
        .and_then(|system| system.available_bytes)
        .map(|available| available.saturating_sub(size) / 1024);
    let swap_total_kib = system
        .and_then(|system| system.swap_total_bytes)
        .map(|total| total / 1024);
    let swap_used_kib = system
        .and_then(|system| {
            Some(
                system
                    .swap_total_bytes?
                    .saturating_sub(system.swap_free_bytes?),
            )
        })
        .map_or(0, |used| used / 1024);
    (available_kib, swap_total_kib, swap_used_kib)
}

/// The memory worker from `start` to `end`: it takes its memory, then reports its progress and its
/// rounds, with what the system has left beside it (`system`, read before it took its memory).
fn memory_worker(
    push: &mut impl FnMut(Duration, EventKind),
    memory: &Memory,
    span: &Span,
    (start, end): (Duration, Duration),
    system: Option<&machine::memory::MemInfo>,
) {
    push(
        start,
        EventKind::EngineStarted {
            unit: Unit::Memory,
            pid: FIRST_PID,
            fft_kilo: None,
        },
    );
    let size = memory.size_bytes;
    let preparation = estimate::memory_preparation(memory).max(SECOND);
    let seconds = preparation.as_secs().max(1);
    for second in 0..seconds {
        let at = start + Duration::from_secs(second);
        if at >= end {
            return;
        }
        push(
            at,
            EventKind::MemoryPreparing {
                bytes: size / seconds * second,
                target_bytes: size,
            },
        );
    }
    let taken = start + preparation;
    if taken >= end {
        return;
    }
    push(
        taken,
        EventKind::MemoryTaken {
            bytes: size,
            locked_bytes: size,
        },
    );
    let (rounds, round) = memory_rounds(memory, span, end.saturating_sub(taken));
    let (available_kib, swap_total_kib, swap_used_kib) = system_left(system, size);
    let patterns = memory.patterns.as_slice();
    let passes: u64 = patterns
        .iter()
        .map(|pattern| estimate::half_passes(*pattern))
        .sum();
    let rate = size * passes / 2 / round.as_secs().max(1);
    let mut at = taken + PROGRESS_EVERY;
    let mut finished = 0;
    while at < end {
        let into = at.saturating_sub(taken);
        let current = into.as_secs() / round.as_secs().max(1);
        while finished < current.min(rounds) {
            finished += 1;
            let round_end = taken + round * u32::try_from(finished).unwrap_or(u32::MAX);
            push(
                round_end,
                EventKind::MemoryRound {
                    first: finished,
                    last: finished,
                },
            );
        }
        let within = into.as_secs() % round.as_secs().max(1);
        let pattern = usize::try_from(
            within * u64::try_from(patterns.len()).unwrap_or(1) / round.as_secs().max(1),
        )
        .ok()
        .and_then(|index| patterns.get(index))
        .copied();
        push(
            at,
            EventKind::MemoryProgress {
                bytes: rate * into.as_secs(),
                rate,
                errors: 0,
                test: pattern,
                round: Some(current.min(rounds.saturating_sub(1))),
                swap_used_kib: Some(swap_used_kib),
                swap_total_kib,
                pressure: Some(0.0),
                available_kib,
            },
        );
        at += PROGRESS_EVERY;
    }
    while finished < rounds {
        finished += 1;
        let round_end = taken + round * u32::try_from(finished).unwrap_or(u32::MAX);
        if round_end > end {
            break;
        }
        push(
            round_end,
            EventKind::MemoryRound {
                first: finished,
                last: finished,
            },
        );
    }
}

/// A test of `kind` with its default options but `length`.
fn test_of(kind: Kind, length: Length) -> Test {
    Test::new(length, Test::default_for(kind).options().clone())
        .unwrap_or_else(|_| Test::default_for(kind))
}

/// Core by Core with 180 s on each core, for `rounds` rounds, under the load pattern `load`.
fn core_by_core(rounds: Rounds, load: LoadPattern) -> Test {
    let options = CoreTime::from_secs(3 * MINUTE)
        .ok()
        .map(
            |time_on_each_core| match Test::default_for(Kind::CoreByCore).options().clone() {
                Options::CoreByCore {
                    size,
                    instruction_set,
                    cores,
                } => Options::CoreByCore {
                    size,
                    instruction_set,
                    cores: CoreByCoreOptions {
                        time_on_each_core,
                        load,
                        ..cores
                    },
                },
                other @ (Options::AllCores(_)
                | Options::ProcessorDiagnostic { .. }
                | Options::Memory(_)
                | Options::Cooling { .. }
                | Options::ProcessorAndMemory { .. }) => other,
            },
        );
    options
        .and_then(|options| Test::new(Length::Rounds(rounds), options).ok())
        .unwrap_or_else(|| Test::default_for(Kind::CoreByCore))
}

/// All Cores for an hour, the test of most states.
fn all_cores() -> Test {
    test_of(Kind::AllCores, Length::Minutes(Minutes::HOUR))
}

/// Memory with its default four rounds.
fn memory() -> Test {
    Test::default_for(Kind::Memory)
}

/// Cooling, at most `maximum` minutes.
fn cooling(maximum: u64) -> Test {
    let maximum = CoolingMaximum::new(maximum).unwrap_or(CoolingMaximum::DEFAULT);
    Test::new(
        Length::UntilStopped,
        Options::Cooling {
            maximum,
            settle: SettleSensor::Automatic,
        },
    )
    .unwrap_or_else(|_| Test::default_for(Kind::Cooling))
}

/// An error of `kind` on `unit`, stamped by the player with the last sample's values.
pub(crate) fn error(kind: ErrorKind, unit: Unit, detail: ErrorDetail) -> RunError {
    RunError {
        kind,
        unit,
        detail,
        output: None,
        temperature: None,
        clock_khz: None,
    }
}

/// The errors of states 7 and 10 on `machine` (ui.md, state 7).
fn state_errors(machine: Machine) -> Vec<(Duration, RunError)> {
    let wrong = |cpu| {
        error(
            ErrorKind::WrongResult,
            Unit::Cpu(cpu),
            ErrorDetail::Code("ERR_ROUNDOFF".to_owned()),
        )
    };
    let first = at(21, 43);
    let second = at(38, 16);
    match machine {
        Machine::Desktop => vec![
            (first, wrong(19)),
            (
                second,
                error(ErrorKind::Crash, Unit::Cpu(5), ErrorDetail::Signal(11)),
            ),
        ],
        Machine::HybridLaptop => vec![
            (first, wrong(13)),
            (
                second,
                error(ErrorKind::Hang, Unit::Cpu(2), ErrorDetail::None),
            ),
        ],
        Machine::OlderLaptop => vec![(first, wrong(2))],
        Machine::Workstation => vec![
            (first, wrong(70)),
            (
                second,
                error(
                    ErrorKind::ReportedByKernel,
                    Unit::Machine,
                    ErrorDetail::Kernel {
                        counter: "machine check".to_owned(),
                        by: 1,
                    },
                ),
            ),
        ],
        Machine::Virtual => vec![(first, wrong(1))],
    }
}

/// The case `Case::MemoryErrors` of state 8: a Memory run 20 s after its preparation, with six
/// wrong words of its first pattern test in its first round, a second apart, in bits 14, 3 and 41.
fn memory_errors(snapshot: &Snapshot) -> Option<(Test, Script)> {
    let prepared = memory_preparation(snapshot)?;
    let moment = prepared + Duration::from_secs(20);
    if memory_length(snapshot)? <= moment {
        return None;
    }
    let expected = u64::MAX;
    let errors = [14_u32, 14, 3, 14, 41, 3]
        .into_iter()
        .zip(0_u64..)
        .map(|(bit, index)| {
            let actual = expected ^ (1 << bit);
            let error = MemoryError {
                test: Pattern::OwnAddress,
                thread: u32::try_from(index % 2).unwrap_or_default(),
                round: 0,
                address: 0x7f3a_5c2e_1040 + index * 0x1_0040,
                source: None,
                expected,
                actual,
                difference: expected ^ actual,
                reread: if index == 0 { actual } else { expected },
                reread_kind: if index == 0 {
                    Reread::Same
                } else {
                    Reread::Correct
                },
            };
            (
                prepared + Duration::from_secs(5 + index),
                self::error(
                    ErrorKind::Memory,
                    Unit::Memory,
                    ErrorDetail::Memory(Box::new(error)),
                ),
            )
        })
        .collect();
    Some((
        memory(),
        Script {
            moment: Some(moment),
            errors,
            ..Script::default()
        },
    ))
}

/// The memory test's scheduled length on the machine of `snapshot`.
fn memory_length(snapshot: &Snapshot) -> Option<Duration> {
    Plan::new(&memory(), snapshot, &inventory(), &mask(snapshot))
        .ok()
        .as_ref()
        .and_then(estimate::estimate)
}

/// The memory test's preparation on the machine of `snapshot`, as Cautes estimates it.
fn memory_preparation(snapshot: &Snapshot) -> Option<Duration> {
    Plan::new(&memory(), snapshot, &inventory(), &mask(snapshot))
        .ok()
        .and_then(|plan| match &plan.work {
            Work::Memory(memory) => Some(estimate::memory_preparation(memory)),
            Work::Mlucas { .. }
            | Work::CoreByCore { .. }
            | Work::Diagnostic { .. }
            | Work::ProcessorAndMemory { .. } => None,
        })
}

/// The test of `state` on `machine` and what the state changes in its run (ui.md 710 to 766).
fn state_script(state: State, machine: Machine, snapshot: &Snapshot) -> Option<(Test, Script)> {
    let laptop_core_by_core = matches!(
        machine,
        Machine::Desktop | Machine::HybridLaptop | Machine::OlderLaptop
    );
    let script = |moment: Option<Duration>| Script {
        moment,
        ..Script::default()
    };
    match state.number() {
        // 5 · Preparing (memory test): half way through taking its memory.
        6 => Some((
            memory(),
            script(Some(Duration::from_secs(
                memory_preparation(snapshot)?.as_secs() / 2,
            ))),
        )),
        // 6 · Running, no errors.
        7 => Some(match machine {
            Machine::Desktop => (
                core_by_core(Rounds::ONE, LoadPattern::Steady),
                script(Some(at(28, 15))),
            ),
            Machine::HybridLaptop => (
                core_by_core(Rounds::ONE, LoadPattern::Steady),
                script(Some(at(22, 2))),
            ),
            Machine::OlderLaptop => (
                core_by_core(Rounds::new(3).unwrap_or(Rounds::ONE), LoadPattern::Steady),
                script(Some(at(6, 40))),
            ),
            Machine::Workstation => (all_cores(), script(Some(at(25, 0)))),
            Machine::Virtual => (all_cores(), script(Some(at(5, 0)))),
        }),
        // 7 · Running, errors found; 10 · Failed.
        8 | 11 => Some((
            all_cores(),
            Script {
                moment: (state.number() == 8).then_some(at(47, 10)),
                errors: state_errors(machine),
                ..Script::default()
            },
        )),
        // 15 · Window closed, with a tray or not: All Cores, 1 hour, at 20 min, running.
        16 | 17 => Some((all_cores(), script(Some(at(20, 0))))),
        // 8 · Stopping: it ends as stopped 8 s later.
        9 => Some((
            all_cores(),
            Script {
                moment: Some(at(20, 10)),
                stop: Some((
                    at(20, 10) + USER_STOP_TAKES,
                    StopReason::User,
                    USER_STOP_TAKES,
                )),
                ..Script::default()
            },
        )),
        // 9 · Passed.
        10 => Some(if laptop_core_by_core {
            (core_by_core(Rounds::ONE, LoadPattern::Steady), script(None))
        } else {
            (all_cores(), script(None))
        }),
        // 11 · Stopped by the user: after 12 min, or at half its estimate where the whole test is
        // shorter (settled in M4b).
        12 => {
            let length = memory_length(snapshot)?;
            let ends = if length > at(12, 0) {
                at(12, 0)
            } else {
                Duration::from_secs(length.as_secs() / 2)
            };
            Some((
                memory(),
                Script {
                    stop: Some((ends, StopReason::User, Duration::from_secs(3))),
                    ..Script::default()
                },
            ))
        }
        // 12 · Aborted by a safety stop.
        13 => Some(aborted(machine, memory_length(snapshot))),
        // Cooling test result: no sensor on E, which shows the setup page.
        18 => {
            let settles = match machine {
                Machine::Desktop => at(26, 0),
                Machine::HybridLaptop => at(7, 0),
                Machine::OlderLaptop => at(4, 0),
                Machine::Workstation => at(10, 0),
                Machine::Virtual => return None,
            };
            Some((
                cooling(u64::from(CoolingMaximum::DEFAULT.get())),
                cooling_script(machine, settles),
            ))
        }
        // Cooling test, not settled in time: 20 min on A.
        19 => Some((
            cooling(20),
            Script {
                tau: Some(at(30, 0)),
                clocking: Clocking::Falls { to: 780 },
                ..Script::default()
            },
        )),
        _ => None,
    }
}

/// State 18 on `machine`, settling at `settles`: how its processor is held, and by which sensor
/// it settles.
fn cooling_script(machine: Machine, settles: Duration) -> Script {
    // How each machine's processor is held (ui.md 2236 to 2243): A at its temperature,
    // settled by its slowest sensor, the water; B by one power limit; C by two; D by
    // nothing, and cool.
    let script = match machine {
        Machine::Desktop => Script {
            clocking: Clocking::Falls { to: 780 },
            settles_on: Some("Water In"),
            ..Script::default()
        },
        Machine::HybridLaptop => Script {
            clocking: Clocking::Held { share: 600 },
            ..Script::default()
        },
        // Hot under the first limit, which it reaches within its half minute; cooler under the
        // second.
        Machine::OlderLaptop => Script {
            tau: Some(Duration::from_secs(10)),
            clocking: Clocking::Two {
                first: 853,
                until: Duration::from_secs(30),
                then: 706,
                swing: 88,
            },
            ..Script::default()
        },
        Machine::Workstation | Machine::Virtual => Script {
            climb: Some((71_000, settles / 2)),
            ..Script::default()
        },
    };
    Script {
        settles: Some(settles),
        tau: script.tau.or(Some(settles / 6)),
        ..script
    }
}

/// State 12 on `machine`: the temperature limit after 7 s on A, the switch to battery after 23
/// min on B and C, short of memory in the memory test on D and E, after 4 min 48 s on D and 2 min
/// 32 s on E, or at half its estimate where the whole test is shorter (`memory`, its estimate on
/// this machine), as in state 11.
fn aborted(machine: Machine, memory: Option<Duration>) -> (Test, Script) {
    let short_of_memory = |after: Duration| {
        let ends = match memory {
            Some(length) if length <= after => Duration::from_secs(length.as_secs() / 2),
            Some(_) | None => after,
        };
        (
            self::memory(),
            Script {
                stop: Some((
                    ends,
                    StopReason::Safety(SafetyStop::ShortOfMemory),
                    ABORT_TAKES,
                )),
                ..Script::default()
            },
        )
    };
    let stop = |ends: Duration, reason: SafetyStop| Script {
        stop: Some((ends, StopReason::Safety(reason), ABORT_TAKES)),
        ..Script::default()
    };
    match machine {
        Machine::Desktop => {
            let mut script = stop(
                at(0, 7),
                SafetyStop::Temperature {
                    reached: TEMPERATURE_STOP_REACHED,
                    limit: TEMPERATURE_STOP_LIMIT,
                },
            );
            script.climb = Some((
                TEMPERATURE_STOP_REACHED,
                at(0, 7).saturating_sub(ABORT_TAKES),
            ));
            (all_cores(), script)
        }
        Machine::HybridLaptop | Machine::OlderLaptop => {
            (all_cores(), stop(at(23, 0), SafetyStop::Battery))
        }
        Machine::Workstation => short_of_memory(at(4, 48)),
        Machine::Virtual => short_of_memory(at(2, 32)),
    }
}

/// The temperature stop of state 12 on A: on at 90 °C in Preferences.
pub(crate) const TEMPERATURE_STOP_LIMIT: Limit = Limit {
    millidegrees: 90_000,
    source: LimitSource::User,
};

/// The temperature state 12 reaches on A: 0.1 °C above the limit.
pub(crate) const TEMPERATURE_STOP_REACHED: i64 = 90_100;

/// The temperature preference of state 12 on A.
pub(crate) const TEMPERATURE_STOP_PREFERENCE: TemperaturePreference = TemperaturePreference {
    enabled: true,
    user_limit: Some(90_000),
};

/// The samples of a scripted run: the machine's recording, its values moved by the load of the
/// run's state: warmer processor temperatures, more power, faster fans, the clocks of the busy
/// CPUs near their maximum, and their time counters busy.
#[derive(Debug)]
pub(crate) struct Samples {
    base: Sample,
    processor: Vec<SensorId>,
    heat: Heat,
    clocking: Clocking,
    /// The hottest processor temperature of the recording.
    idle: i64,
    times: BTreeMap<u32, CpuTimes>,
    last: Duration,
    tick: u64,
}

impl Samples {
    /// The samples of `scenario` on the machine of `snapshot`.
    pub(crate) fn new(snapshot: &Snapshot, scenario: &Scenario) -> Self {
        let processor = scenario.planned.info.safety.temperatures.clone();
        let by_id = snapshot.sensors.by_id();
        let idle = processor
            .iter()
            .filter_map(|id| by_id.get(id))
            .flatten()
            .filter(|channel| channel.kind == ChannelKind::Temperature)
            .filter_map(|channel| channel.value.value().copied())
            .max()
            .unwrap_or_default();
        let times = snapshot
            .load
            .cpus
            .value()
            .map(|cpus| {
                cpus.iter()
                    .filter_map(|(cpu, times)| times.value().map(|times| (*cpu, *times)))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            base: Sample {
                tick: 0,
                at: Duration::ZERO,
                clocks: Reading::Value(snapshot.clocks.clone()),
                load: Reading::Value(snapshot.load.clone()),
                sensors: Reading::Value(snapshot.sensors.clone()),
                counters: Reading::Value(snapshot.counters.clone()),
                pressure: Reading::NoValue(Reason::NotRecorded),
                power: Reading::Value(snapshot.power.clone()),
            },
            processor,
            heat: scenario.heat,
            clocking: scenario.clocking,
            idle,
            times,
            last: Duration::ZERO,
            tick: 0,
        }
    }

    /// The sample at `at` into the run, whose state is `state`.
    pub(crate) fn sample(&mut self, at: Duration, state: &RunState) -> Sample {
        let busy: Vec<u32> = state
            .cpus()
            .into_iter()
            .filter(|(_, cpu)| *cpu == CpuState::Running)
            .map(|(cpu, _)| cpu)
            .collect();
        let load = match (busy.len(), state.phase()) {
            (_, Phase::Done) => 0.0,
            (0, Phase::Preparing | Phase::Running | Phase::Stopping) => 0.15,
            (count, Phase::Preparing | Phase::Running | Phase::Stopping) => {
                0.4 + 0.6 * ratio(count, state.setup().cpus.len())
            }
        };
        let warmth = match self.heat {
            Heat::Approach { tau, .. } => 1.0 - (-fraction(at, tau)).exp(),
            Heat::Climb { by, .. } => fraction(at, by).min(1.0),
        };
        let rise = match self.heat {
            Heat::Approach { rise, .. } => scaled(rise, warmth * load * self.power_share(at)),
            Heat::Climb { to, .. } => scaled(to - self.idle, warmth),
        };
        let seconds = at.saturating_sub(self.last).as_secs();
        self.last = at;
        self.tick += 1;
        for (cpu, times) in &mut self.times {
            if busy.contains(cpu) {
                times.user += seconds * 100;
            } else {
                times.idle += seconds * 100;
            }
        }
        let mut sample = self.base.clone();
        sample.tick = self.tick;
        sample.at = at;
        self.warm(&mut sample, rise, warmth * load, load);
        if let Reading::Value(clocks) = &mut sample.clocks
            && let Reading::Value(cpus) = &mut clocks.cpus
        {
            for clock in cpus.iter_mut() {
                let max = clock.max_khz.value().copied();
                if let (true, Some(max), Reading::Value(current)) =
                    (busy.contains(&clock.id), max, &mut clock.current)
                {
                    current.khz = max * self.share(at, warmth) / 1000;
                }
            }
        }
        if let Reading::Value(load) = &mut sample.load
            && let Reading::Value(cpus) = &mut load.cpus
        {
            for (cpu, times) in cpus.iter_mut() {
                if let Some(now) = self.times.get(cpu) {
                    *times = Reading::Value(*now);
                }
            }
        }
        sample
    }

    /// The share of the heat the processor makes at `at` into the run: less under the second of two
    /// power limits.
    fn power_share(&self, at: Duration) -> f64 {
        match self.clocking {
            Clocking::Two { until, .. } if at >= until => 0.8,
            Clocking::Two { .. }
            | Clocking::Steady
            | Clocking::Falls { .. }
            | Clocking::Held { .. } => 1.0,
        }
    }

    /// The share of its highest clock a busy CPU runs at, at `at` into the run with the processor
    /// `warmth` of the way to its heat, in thousandths.
    fn share(&self, at: Duration, warmth: f64) -> u64 {
        const STEADY: u64 = 930;
        match self.clocking {
            Clocking::Steady => STEADY,
            Clocking::Falls { to } => {
                let fall = i64::try_from(STEADY.saturating_sub(to)).unwrap_or_default();
                let down = u64::try_from(scaled(fall, warmth.clamp(0.0, 1.0))).unwrap_or_default();
                STEADY - down
            }
            // At its highest in the first second, then held at once.
            Clocking::Held { share } => {
                if self.tick <= 1 {
                    STEADY
                } else {
                    share
                }
            }
            Clocking::Two {
                first,
                until,
                then,
                swing,
            } => {
                if at < until {
                    first
                } else if self.tick.is_multiple_of(2) {
                    then + swing
                } else {
                    then
                }
            }
        }
    }

    /// Moves the temperatures by `rise` (a quarter of it off the processor), the fans by
    /// `warmth`, the power by `load`.
    fn warm(&self, sample: &mut Sample, rise: i64, warmth: f64, load: f64) {
        let Reading::Value(sensors) = &mut sample.sensors else {
            return;
        };
        let Reading::Value(devices) = &mut sensors.devices else {
            return;
        };
        for device in devices.iter_mut() {
            let Reading::Value(channels) = &mut device.channels else {
                continue;
            };
            for channel in channels.iter_mut() {
                let processor = channel
                    .id
                    .as_ref()
                    .is_some_and(|id| self.processor.contains(id));
                let Reading::Value(value) = &mut channel.value else {
                    continue;
                };
                match channel.kind {
                    ChannelKind::Temperature if processor => *value += rise,
                    ChannelKind::Temperature => *value += rise / 4,
                    ChannelKind::Power => *value = scaled(*value, 1.0 + 2.5 * load),
                    ChannelKind::Fan => *value = scaled(*value, 1.0 + 0.6 * warmth),
                    ChannelKind::Voltage | ChannelKind::Current => {}
                }
            }
        }
    }
}

/// `value` times `factor`, rounded.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "sensor values of a few million at most, exact enough in an f64 and back"
)]
fn scaled(value: i64, factor: f64) -> i64 {
    (value as f64 * factor).round() as i64
}

/// `part` over `whole`.
fn fraction(part: Duration, whole: Duration) -> f64 {
    part.as_secs_f64() / whole.as_secs_f64().max(f64::EPSILON)
}

/// `part` over `whole`, counts of CPUs.
#[expect(
    clippy::cast_precision_loss,
    reason = "counts of CPUs, a few hundred at most, exact in an f64"
)]
fn ratio(part: usize, whole: usize) -> f64 {
    part as f64 / whole.max(1) as f64
}

#[cfg(test)]
mod parity;
#[cfg(test)]
mod shared;
#[cfg(test)]
mod tests;
