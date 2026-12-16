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

//! What the review controls "Inject Into the Running Test" and "Safety Stops and Failures" do to
//! the run of the shown machine, without GTK (ui.md 820 to 863, the prototype's `inject`,
//! `throttle`, `safety` and `freeze`): each is checked against the run, refused with the line
//! the review panel shows for six seconds, and otherwise made into the events a session would
//! report. The demo's menu speaks English only.

use std::time::Duration;

use engine::{
    driver::ramtest::{MemoryError, Reread},
    safety::Limit,
    state::{CpuState, Phase, RunState},
    supervisor::{ErrorDetail, ErrorKind, EventKind, RunError, SafetyStop, Unit},
    test::{Kind, Pattern},
};

use super::{Machine, script};

/// One simulated thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Simulated {
    /// "Wrong Result".
    WrongResult,
    /// "Worker Crash".
    Crash,
    /// "Worker Hang".
    Hang,
    /// "Diagnostic Failure".
    DiagnosticFailure,
    /// "Memory Error".
    MemoryError,
    /// "Error Reported by the Kernel".
    Kernel,
    /// "Throttling for 14 s".
    Throttling,
    /// "Reach the Temperature Limit".
    TemperatureLimit,
    /// "Switch to Battery".
    Battery,
    /// "Run Short of Memory".
    ShortOfMemory,
    /// "Freeze the Machine".
    Freeze,
}

impl Simulated {
    /// The injections, in the menu's order.
    pub(crate) const INJECTIONS: [Self; 7] = [
        Self::WrongResult,
        Self::Crash,
        Self::Hang,
        Self::DiagnosticFailure,
        Self::MemoryError,
        Self::Kernel,
        Self::Throttling,
    ];

    /// The safety stops and the freeze, in the menu's order.
    pub(crate) const STOPS: [Self; 4] = [
        Self::TemperatureLimit,
        Self::Battery,
        Self::ShortOfMemory,
        Self::Freeze,
    ];

    /// Its value in the action's target.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::WrongResult => "wrong-result",
            Self::Crash => "crash",
            Self::Hang => "hang",
            Self::DiagnosticFailure => "diagnostic-failure",
            Self::MemoryError => "memory-error",
            Self::Kernel => "kernel",
            Self::Throttling => "throttling",
            Self::TemperatureLimit => "temperature-limit",
            Self::Battery => "battery",
            Self::ShortOfMemory => "short-of-memory",
            Self::Freeze => "freeze",
        }
    }

    /// The one of `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::INJECTIONS
            .into_iter()
            .chain(Self::STOPS)
            .find(|simulated| simulated.id() == id)
    }

    /// Its item in the menu.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::WrongResult => "Wrong Result",
            Self::Crash => "Worker Crash",
            Self::Hang => "Worker Hang",
            Self::DiagnosticFailure => "Diagnostic Failure",
            Self::MemoryError => "Memory Error",
            Self::Kernel => "Error Reported by the Kernel",
            Self::Throttling => "Throttling for 14 s",
            Self::TemperatureLimit => "Reach the Temperature Limit",
            Self::Battery => "Switch to Battery",
            Self::ShortOfMemory => "Run Short of Memory",
            Self::Freeze => "Freeze the Machine",
        }
    }
}

/// The run of the shown machine, as the checks need it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Live<'run> {
    /// Its state.
    pub(crate) state: &'run RunState,
    /// The temperature limit in force.
    pub(crate) limit: Option<Limit>,
    /// "Stop When Switched to Battery".
    pub(crate) stop_on_battery: bool,
}

/// What a simulated thing does to a run it may act on.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    /// An event, at the time it is played.
    Event(EventKind),
    /// A safety stop: the run is aborted.
    Abort(SafetyStop),
    /// The machine froze: the run is gone, its record left without a result.
    Freeze,
}

/// The run went on with the battery switch: the preference is off.
pub(crate) const BATTERY_GOES_ON: &str =
    "Stop on battery is off in Preferences, so the test goes on.";

/// What the freeze leaves.
pub(crate) const FROZEN: &str =
    "The machine froze and was restarted. Cautes found the log of the unfinished run.";

/// The kind of the step that runs.
fn kind(state: &RunState) -> Option<Kind> {
    state
        .step()
        .and_then(|step| state.setup().steps.get(step))
        .map(|step| step.kind)
}

/// Whether the step that runs tests the memory.
fn tests_memory(state: &RunState) -> bool {
    matches!(kind(state), Some(Kind::Memory | Kind::ProcessorAndMemory))
}

/// What `simulated` does to `live`, the run of `machine` (none when no run lives), which has a
/// temperature sensor or not; or the line that says why it does nothing.
///
/// # Errors
///
/// The line of the review panel when it does nothing.
pub(crate) fn check(
    simulated: Simulated,
    machine: Machine,
    has_temperature: bool,
    live: Option<Live<'_>>,
) -> Result<Effect, &'static str> {
    let phase = live.map(|live| live.state.phase());
    let running = phase == Some(Phase::Running);
    let preparing_or_running = matches!(phase, Some(Phase::Preparing | Phase::Running));
    match simulated {
        Simulated::WrongResult
        | Simulated::Crash
        | Simulated::Hang
        | Simulated::DiagnosticFailure
        | Simulated::MemoryError
        | Simulated::Kernel => {
            let Some(live) = live.filter(|_| running) else {
                return Err("Start a test first: errors are injected into a running test.");
            };
            inject(simulated, machine, live.state)
                .map(|error| Effect::Event(EventKind::Error(error)))
        }
        Simulated::Throttling => {
            if !running {
                return Err("Start a test first.");
            }
            if !machine.laptop() {
                return Err(concat!(
                    "Only machines B and C count throttling. On the others Cautes shows the clock ",
                    "against its peak, and names no cause."
                ));
            }
            Ok(Effect::Event(EventKind::Throttled {
                duration: Duration::from_secs(14),
            }))
        }
        Simulated::TemperatureLimit => {
            let Some(live) = live.filter(|_| preparing_or_running) else {
                return Err("Start a test first.");
            };
            if !has_temperature {
                return Err("This machine has no temperature sensor.");
            }
            let Some(limit) = live.limit else {
                return Err(concat!(
                    "No temperature limit is set, so nothing stops the test: only the processor’s ",
                    "own protection applies."
                ));
            };
            Ok(Effect::Abort(SafetyStop::Temperature {
                reached: limit.millidegrees + 100,
                limit,
            }))
        }
        Simulated::Battery => {
            let Some(live) = live.filter(|_| preparing_or_running) else {
                return Err("Start a test first.");
            };
            if !machine.laptop() {
                return Err("Only a laptop can switch to battery.");
            }
            if live.stop_on_battery {
                Ok(Effect::Abort(SafetyStop::Battery))
            } else {
                Ok(Effect::Event(EventKind::SwitchedToBattery))
            }
        }
        Simulated::ShortOfMemory => {
            let Some(live) = live.filter(|_| preparing_or_running) else {
                return Err("Start a test first.");
            };
            if !tests_memory(live.state) {
                return Err("Memory pressure stops only a memory test.");
            }
            Ok(Effect::Abort(SafetyStop::ShortOfMemory))
        }
        Simulated::Freeze => {
            if !matches!(
                phase,
                Some(Phase::Preparing | Phase::Running | Phase::Stopping)
            ) {
                return Err("Start a test first: the freeze happens during a run.");
            }
            Ok(Effect::Freeze)
        }
    }
}

/// The error `simulated` injects into the running `state` of `machine`.
fn inject(
    simulated: Simulated,
    machine: Machine,
    state: &RunState,
) -> Result<RunError, &'static str> {
    match simulated {
        Simulated::MemoryError => {
            if !tests_memory(state) {
                return Err("Memory errors need a running memory test.");
            }
            let count = u64::try_from(state.errors().0.len()).unwrap_or(u64::MAX);
            Ok(script::error(
                ErrorKind::Memory,
                Unit::Memory,
                ErrorDetail::Memory(Box::new(memory_error(state, count))),
            ))
        }
        Simulated::Kernel => {
            if machine == Machine::Virtual {
                return Err("This machine has no hardware error counters.");
            }
            Ok(script::error(
                ErrorKind::ReportedByKernel,
                Unit::Machine,
                ErrorDetail::Kernel {
                    counter: "machine check".to_owned(),
                    by: 1,
                },
            ))
        }
        Simulated::WrongResult
        | Simulated::Crash
        | Simulated::Hang
        | Simulated::DiagnosticFailure
        | Simulated::Throttling
        | Simulated::TemperatureLimit
        | Simulated::Battery
        | Simulated::ShortOfMemory
        | Simulated::Freeze => {
            let kind = kind(state);
            if simulated == Simulated::DiagnosticFailure && kind != Some(Kind::ProcessorDiagnostic)
            {
                return Err("Diagnostic failures need the Processor Diagnostic test.");
            }
            if kind == Some(Kind::Memory) {
                return Err(
                    "The memory test has no per-CPU workers. Inject a memory error instead.",
                );
            }
            let cpu = healthy_worker(machine, state)
                .ok_or("No worker is running on a healthy CPU right now.")?;
            Ok(match simulated {
                Simulated::Crash => {
                    script::error(ErrorKind::Crash, Unit::Cpu(cpu), ErrorDetail::Signal(11))
                }
                Simulated::Hang => {
                    script::error(ErrorKind::Hang, Unit::Cpu(cpu), ErrorDetail::None)
                }
                Simulated::DiagnosticFailure => script::error(
                    ErrorKind::DiagnosticFailure,
                    Unit::Diagnostic,
                    ErrorDetail::Diagnostic {
                        test: "cpu_check_fp".to_owned(),
                        cpus: vec![cpu],
                    },
                ),
                Simulated::WrongResult
                | Simulated::MemoryError
                | Simulated::Kernel
                | Simulated::Throttling
                | Simulated::TemperatureLimit
                | Simulated::Battery
                | Simulated::ShortOfMemory
                | Simulated::Freeze => script::error(
                    ErrorKind::WrongResult,
                    Unit::Cpu(cpu),
                    ErrorDetail::Code("ERR_ROUNDOFF".to_owned()),
                ),
            })
        }
    }
}

/// The CPU an error goes to: the machine's CPU of state 7 when its worker runs with no error,
/// else one of those that do, chosen by the number of errors so far (the prototype's choice).
pub(crate) fn healthy_worker(machine: Machine, state: &RunState) -> Option<u32> {
    let running: Vec<u32> = state
        .cpus()
        .into_iter()
        .filter(|(_, cpu)| *cpu == CpuState::Running)
        .map(|(cpu, _)| cpu)
        .collect();
    let preferred = match machine {
        Machine::Desktop => 19,
        Machine::HybridLaptop => 13,
        Machine::OlderLaptop => 2,
        Machine::Workstation => 70,
        Machine::Virtual => 1,
    };
    if running.contains(&preferred) {
        return Some(preferred);
    }
    let errors = state.errors().0.len();
    running
        .get((errors * 7 + 3) % running.len().max(1))
        .copied()
}

/// A wrong word of the memory worker, its bit changing with the errors so far.
fn memory_error(state: &RunState, count: u64) -> MemoryError {
    let memory = state.memory();
    let bit = [14, 3, 41][usize::try_from(count % 3).unwrap_or_default()];
    let expected = 0xAAAA_AAAA_AAAA_AAAA_u64;
    let actual = expected ^ (1 << bit);
    MemoryError {
        test: memory
            .as_ref()
            .and_then(|memory| memory.test)
            .unwrap_or(Pattern::STANDARD[0]),
        thread: 0,
        round: memory
            .as_ref()
            .and_then(|memory| memory.round)
            .unwrap_or_default(),
        address: 0x7f3a_1c00_0000 + count * 0x1_0040,
        source: None,
        expected,
        actual,
        difference: expected ^ actual,
        reread: actual,
        reread_kind: Reread::Same,
    }
}
