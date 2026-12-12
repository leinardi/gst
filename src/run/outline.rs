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

//! What the window tells about a run beyond its setup (ui.md, "Run header card" and "Verdict
//! card"): each step's title, summary and expected time, from the request and its plans, kept with
//! the run so the header, the verdict and the steps strip read it without the engines.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use engine::{
    estimate,
    inventory::{CpuMask, Inventory},
    plan::{Plan, Span, Unavailable, Work},
    record::RunInfo,
    record::{Origin, RunSensors},
    safety::TemperaturePreference,
    session::SensorChoice,
    session::{Planned, Request},
    state::Setup,
    supervisor::Bounds,
    test::{CoreOrder, CoreRef, Kind},
};
use machine::features::MlucasBuild;

use crate::{
    run_view_model::{cards::CardsFrame, graph::GraphFrame, map::MapFrame, result::ResultFrame},
    words::{kinds, sequences},
};

/// One step of a run as the window tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepOutline {
    /// Its test.
    pub(crate) kind: Kind,
    /// The test's title: "Core by Core".
    pub(crate) title: String,
    /// What it runs: "2 rounds, 3 min per core"; the steps strip's tooltip.
    pub(crate) summary: String,
    /// How long it runs here; none when it is skipped, and when it runs until stopped.
    pub(crate) expected: Option<Duration>,
    /// Whether it runs until stopped.
    pub(crate) until_stopped: bool,
    /// The most a Cooling test runs.
    pub(crate) cooling_maximum: Option<Duration>,
    /// Each core's rank, in Core by Core with "Preferred cores first" where the system ranks the
    /// cores: the core boxes show it (ui.md 1815 to 1818).
    pub(crate) ranks: Option<BTreeMap<CoreRef, u32>>,
    /// The memory it tests, in bytes, in Memory and in Processor and Memory.
    pub(crate) memory_bytes: Option<u64>,
    /// The instruction set its processor errors name: the Mlucas build it runs, or for the
    /// Processor Diagnostic the widest this processor has; none for the memory test.
    pub(crate) build: Option<MlucasBuild>,
    /// How long its engine may go without progress before it counts as hung: the Mlucas watchdog
    /// of its largest length, or the diagnostic's bound; none for the memory test.
    pub(crate) silence: Option<Duration>,
}

/// A run as the window tells it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Outline {
    /// The steps, a sequence's repeats spelled out.
    pub(crate) steps: Vec<StepOutline>,
    /// Whether the run is a sequence's: the caption names its step, the verdict its steps.
    pub(crate) sequence: bool,
    /// The start, in milliseconds since the Unix epoch.
    pub(crate) started_unix_ms: u64,
    /// What it ran, for "Run Again"; none for a run that no request made.
    pub(crate) request: Option<Request>,
    /// The machine the CPU map is drawn on; none for a run that no request made.
    pub(crate) map: Option<Arc<MapFrame>>,
    /// The machine the package, memory and pinned cards are drawn on; none likewise.
    pub(crate) cards: Option<Arc<CardsFrame>>,
    /// The machine the graph is drawn on; none likewise.
    pub(crate) graph: Option<Arc<GraphFrame>>,
    /// What the sections of the finished run are made from; none likewise.
    pub(crate) result: Option<Arc<ResultFrame>>,
    /// The run's pinned sensors and power source, decided at its start (rule 4); none likewise.
    pub(crate) sensors: Option<RunSensors>,
}

impl Outline {
    /// The outline of `request`, planned as `planned` on the machine `snapshot` describes.
    pub(crate) fn new(request: &Request, planned: &Planned, snapshot: &machine::Snapshot) -> Self {
        let steps: Vec<StepOutline> = request
            .tests
            .iter()
            .zip(&planned.plans)
            .map(|(test, plan)| step(test, plan, snapshot.features.mlucas))
            .collect();
        let result = ResultFrame::new(request, planned, snapshot, &steps);
        let map = MapFrame::new(snapshot);
        let sensors = planned.info.sensors();
        let cards = CardsFrame::new(snapshot, &planned.info.safety, &sensors);
        Self {
            steps,
            sequence: !matches!(request.origin, Origin::Test(_)),
            started_unix_ms: planned.info.started_unix_ms,
            request: Some(request.clone()),
            graph: Some(Arc::new(GraphFrame::new(&cards, &map))),
            map: Some(Arc::new(map)),
            cards: Some(Arc::new(cards)),
            result: Some(Arc::new(result)),
            sensors: Some(sensors),
        }
    }

    /// The outline of a past run whose `run.json` is `info`, on the machine its snapshot describes
    /// (`snapshot`, none when it does not read back). A record that keeps what ran is planned again
    /// on that machine with the engines of `inventory`, so its steps tell what they told live; the
    /// record's own safety, sensors, start and versions stand (rule 4). An older record is told by
    /// its setup and its record's parameters, with the machine's frames when its snapshot reads
    /// back.
    pub(crate) fn of_record(
        info: &RunInfo,
        snapshot: Option<&machine::Snapshot>,
        inventory: &Inventory,
    ) -> Self {
        let setup = Self::of_setup(&info.setup, info.started_unix_ms);
        let Some(snapshot) = snapshot else {
            let result = ResultFrame::of_record(info, None, &setup.steps);
            return Self {
                result: Some(Arc::new(result)),
                ..setup
            };
        };
        let Some(definition) = &info.definition else {
            let result = ResultFrame::of_record(info, Some(snapshot), &setup.steps);
            let map = MapFrame::new(snapshot);
            let sensors = info.sensors();
            let cards = CardsFrame::new(snapshot, &info.safety, &sensors);
            return Self {
                graph: Some(Arc::new(GraphFrame::new(&cards, &map))),
                map: Some(Arc::new(map)),
                cards: Some(Arc::new(cards)),
                result: Some(Arc::new(result)),
                sensors: Some(sensors),
                ..setup
            };
        };
        let origin = info.origin.unwrap_or(match definition.tests.as_slice() {
            [test] => Origin::Test(test.kind()),
            _ => Origin::Sequence,
        });
        let request = Request {
            title: info.title.clone(),
            tests: definition.tests.clone(),
            on_failure: definition.on_failure,
            first_error: info.first_error,
            temperature: TemperaturePreference::default(),
            stop_on_battery: info.safety.stop_on_battery,
            span: None,
            started_unix_ms: info.started_unix_ms,
            versions: info.versions.clone(),
            origin,
            sensors: SensorChoice::default(),
        };
        let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
        let mut planned = Planned::new(&request, snapshot, inventory, &mask);
        planned.info = info.clone();
        Self::new(&request, &planned, snapshot)
    }

    /// The outline of a run known by its setup alone: its steps' titles.
    pub(crate) fn of_setup(setup: &Setup, started_unix_ms: u64) -> Self {
        let steps = setup
            .steps
            .iter()
            .map(|step| StepOutline {
                kind: step.kind,
                title: kinds::title(step.kind),
                summary: String::new(),
                expected: None,
                until_stopped: false,
                cooling_maximum: None,
                ranks: None,
                memory_bytes: None,
                build: None,
                silence: None,
            })
            .collect::<Vec<_>>();
        Self {
            sequence: steps.len() > 1,
            steps,
            started_unix_ms,
            request: None,
            map: None,
            cards: None,
            graph: None,
            result: None,
            sensors: None,
        }
    }

    /// How long the whole run is expected to take; none when a step runs until stopped, or no
    /// step tells.
    pub(crate) fn expected(&self) -> Option<Duration> {
        if self.steps.iter().any(|step| step.until_stopped) {
            return None;
        }
        self.steps
            .iter()
            .filter_map(|step| step.expected)
            .reduce(|total, expected| total + expected)
    }
}

/// A step from its test and its plan; `widest` is the Mlucas build of this processor's widest
/// vectors.
fn step(
    test: &engine::test::Test,
    plan: &Result<Plan, Unavailable>,
    widest: Option<MlucasBuild>,
) -> StepOutline {
    let kind = test.kind();
    let plan = plan.as_ref().ok();
    let planned_memory = plan.and_then(|plan| match &plan.work {
        Work::Memory(memory) | Work::ProcessorAndMemory { memory, .. } => Some(memory.size_bytes),
        Work::Mlucas { .. } | Work::CoreByCore { .. } | Work::Diagnostic { .. } => None,
    });
    StepOutline {
        kind,
        title: kinds::title(kind),
        summary: sequences::step_summary(test, planned_memory),
        expected: plan.and_then(estimate::estimate),
        until_stopped: plan.is_some_and(|plan| plan.span == Span::UntilStopped),
        cooling_maximum: plan.and_then(|plan| match plan.span {
            Span::Settle { maximum, .. } => Some(maximum),
            Span::Time(_) | Span::Rounds(_) | Span::UntilStopped => None,
        }),
        memory_bytes: planned_memory,
        build: plan.and_then(|plan| match &plan.work {
            Work::Mlucas { mlucas, .. }
            | Work::CoreByCore { mlucas, .. }
            | Work::ProcessorAndMemory { mlucas, .. } => Some(mlucas.build),
            Work::Diagnostic { .. } => widest,
            Work::Memory(_) => None,
        }),
        silence: plan.and_then(|plan| match &plan.work {
            Work::Mlucas { mlucas, .. }
            | Work::CoreByCore { mlucas, .. }
            | Work::ProcessorAndMemory { mlucas, .. } => {
                let largest = mlucas.lengths.iter().map(|length| length.kilo).max()?;
                Some(Bounds::DEFAULT.mlucas_watchdog(largest))
            }
            Work::Diagnostic { .. } => Some(Bounds::DEFAULT.diagnostic_test),
            Work::Memory(_) => None,
        }),
        ranks: plan.and_then(|plan| match &plan.work {
            Work::CoreByCore {
                turns,
                order: CoreOrder::PreferredFirst,
                ranks: Some(ranks),
                ..
            } => Some(
                turns
                    .iter()
                    .zip(ranks)
                    .map(|(turn, rank)| (turn.core, *rank))
                    .collect(),
            ),
            Work::CoreByCore { .. }
            | Work::Mlucas { .. }
            | Work::Diagnostic { .. }
            | Work::Memory(_)
            | Work::ProcessorAndMemory { .. } => None,
        }),
    }
}

#[cfg(test)]
mod tests;
