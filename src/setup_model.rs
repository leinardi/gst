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

//! What a test's setup page shows, without GTK (ui.md 1132 to 1350): the test with the options
//! shown, the groups and rows this test and this machine have, the choices of each row and the
//! estimate. Every edit goes through `engine::test`'s constructors, so the model never holds an
//! option the engine would refuse: an option edit keeps the length and what rule 17 brings back
//! (`Test::with_options`), a length edit is `Test::with_length`, and a step that is no longer
//! the last one gets an end with `Test::with_an_end`. It sits next to `test_view_model.rs`.

use std::{collections::BTreeMap, time::Duration};

use engine::{
    estimate,
    inventory::CpuMask,
    plan::{self, MLUCAS_RESIDENT_LARGE, Plan, Unavailable, Work},
    safety,
    test::{
        ComputationSize, CoolingMaximum, CoreByCoreOptions, CoreOrder, CoreRef, CoreTime,
        CpuChoice, InstructionSet, Kind, Length, MemoryOptions, MemorySize, Minutes, OptionError,
        Options, Pattern, Patterns, Processor, Rounds, SettleSensor, Test, Threads,
    },
};
use machine::sensors::{ChannelKind, SensorId};

use crate::{
    machine_source::Facts,
    words::setup::{RunChoice, StopForm},
};

#[cfg(test)]
mod tests;

const GIB: u64 = 1 << 30;
const HALF_GIB: u64 = 1 << 29;

/// Where the page is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// The options of one run, started from the page.
    Run,
    /// The options of one step of a sequence (rule 16); only the last step can run until
    /// stopped (rule 17).
    Step {
        /// Whether the step is the sequence's last.
        last: bool,
    },
}

/// The groups of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    /// "Duration", in the form of every test but Cooling.
    Duration,
    /// "Duration" of Cooling.
    CoolingDuration,
    /// "Processor".
    Processor,
    /// "Core by Core".
    CoreByCore,
    /// "Memory".
    Memory,
    /// "Safety and Errors": not in step mode.
    Safety,
}

/// The rows that not every test of their group has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// "Computation Size" and "Instruction Set": not for Processor Diagnostic (rule 15).
    Mlucas,
    /// "Logical CPUs": not for Core by Core (rule 13).
    LogicalCpus,
    /// "Load Both Threads of a Core": where a core has more than one thread.
    LoadBothThreads,
    /// "Threads" and "Pattern Tests" of the memory test: for Memory only.
    MemoryWorker,
    /// "Stop When Switched to Battery": on a laptop.
    StopOnBattery,
}

/// The spin rows of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spin {
    /// "Rounds".
    Rounds,
    /// "Minutes" of "For a custom time".
    Minutes,
    /// "Maximum Time" of Cooling, in minutes.
    CoolingMaximum,
    /// "Time on Each Core", in minutes.
    CoreTime,
    /// "Memory to Test, GiB".
    MemorySize,
    /// "Threads".
    Threads,
}

/// The values a spin row offers, in the row's unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpinRange {
    /// The lowest value.
    pub(crate) lower: f64,
    /// The highest value.
    pub(crate) upper: f64,
    /// The step of its buttons.
    pub(crate) step: f64,
}

/// The range of an engine option, in the unit it is given in, divided by `unit` for the row.
#[expect(
    clippy::cast_precision_loss,
    reason = "the engine's ranges are small whole numbers, exact in an f64"
)]
fn spin_range(range: &engine::test::Range, unit: u64, step: Option<f64>) -> SpinRange {
    let unit = unit as f64;
    SpinRange {
        lower: range.low as f64 / unit,
        upper: range.high as f64 / unit,
        step: step.unwrap_or(range.step as f64 / unit),
    }
}

/// The cores of a retest ("Retest Affected Cores…"), kept until "Start", which skips every other
/// core of the machine as it is then (`engine::retest::skip_for`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Targets {
    /// The cores it tests.
    pub(crate) cores: std::collections::BTreeSet<CoreRef>,
    /// The record was matched by the numbers of its cores: the page notes it.
    pub(crate) by_number: bool,
}

/// The test of a setup page, on one machine.
#[derive(Clone, Debug)]
pub(crate) struct Setup {
    test: Test,
    mode: Mode,
    /// A retest's cores, until the user edits "Cores to Skip": the page is then an ordinary one.
    targets: Option<Targets>,
    /// "For a custom time" is chosen: the row "Minutes" shows, whatever the time.
    custom_time: bool,
    /// The pattern tests in the order shown, each with its check mark.
    patterns: Vec<(Pattern, bool)>,
    mask: CpuMask,
    facts: std::sync::Arc<Facts>,
}

impl Setup {
    /// The page of `test` in `mode`, on the machine of `facts`. A step that is not the last
    /// gets an end at once (rule 17).
    pub(crate) fn new(test: Test, mode: Mode, facts: std::sync::Arc<Facts>) -> Self {
        let mask = facts.mask.clone().unwrap_or_else(|| {
            CpuMask::new(
                facts
                    .snapshot
                    .topology
                    .cpus
                    .iter()
                    .map(|cpu| cpu.id)
                    .collect(),
            )
        });
        let test = match mode {
            Mode::Step { last: false } => test.with_an_end(),
            Mode::Run | Mode::Step { last: true } => test,
        };
        let custom_time =
            matches!(test.length(), Length::Minutes(minutes) if fixed(minutes).is_none());
        // A sensor this machine lacks (a step saved on another) settles on the slowest, as the
        // plan does: the row then shows what the test holds.
        let test = match test.options() {
            Options::Cooling {
                maximum,
                settle: SettleSensor::Sensor(id),
            } if !has_sensor(&facts, id) => test
                .with_options(Options::Cooling {
                    maximum: *maximum,
                    settle: SettleSensor::Automatic,
                })
                .unwrap_or(test),
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Memory(_)
            | Options::Cooling { .. }
            | Options::ProcessorAndMemory { .. } => test,
        };
        let patterns = match test.options() {
            Options::Memory(options) => pattern_rows(&options.patterns),
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Cooling { .. }
            | Options::ProcessorAndMemory { .. } => pattern_rows(&Patterns::default()),
        };
        Self {
            test,
            mode,
            targets: None,
            custom_time,
            patterns,
            mask,
            facts,
        }
    }

    /// The page of the retest `retest` on the machine of `facts`: its test with every core but
    /// the targets skipped, as "Start" will compute it again.
    pub(crate) fn retest(retest: &engine::retest::Retest, facts: std::sync::Arc<Facts>) -> Self {
        let mut setup = Self::new(retest.test.clone(), Mode::Run, facts);
        let topology = &setup.facts.snapshot.topology;
        // A target the affinity leaves out still shows the others skipped; "Start" refuses it.
        let every_cpu = CpuMask::new(topology.cpus.iter().map(|cpu| cpu.id).collect());
        let shown = engine::retest::with_skip(&retest.test, &retest.targets, topology, &setup.mask)
            .or_else(|_| {
                engine::retest::with_skip(&retest.test, &retest.targets, topology, &every_cpu)
            })
            .unwrap_or_else(|_| retest.test.clone());
        setup.test = shown;
        setup.targets = Some(Targets {
            cores: retest.targets.clone(),
            by_number: retest.matched == engine::retest::Match::ByNumber,
        });
        setup
    }

    /// A retest's cores, while the page is one.
    pub(crate) const fn targets(&self) -> Option<&Targets> {
        self.targets.as_ref()
    }

    /// The values the spin row `spin` offers: the engine's range of its option, in the row's
    /// unit; "Minutes" steps by 5 (ui.md 1213), and the memory rows follow the machine.
    pub(crate) fn spin_range(&self, spin: Spin) -> SpinRange {
        match spin {
            Spin::Rounds => self::spin_range(&Rounds::RANGE, 1, None),
            Spin::Minutes => self::spin_range(&Minutes::RANGE, 1, Some(5.0)),
            Spin::CoolingMaximum => self::spin_range(&CoolingMaximum::RANGE, 1, None),
            Spin::CoreTime => self::spin_range(&CoreTime::RANGE, 60, None),
            Spin::MemorySize => {
                let (low, high) = self.memory_range();
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "half GiB of a machine's memory are far below the precision of an f64"
                )]
                SpinRange {
                    lower: low as f64 / 2.0,
                    upper: high as f64 / 2.0,
                    step: 0.5,
                }
            }
            Spin::Threads => {
                let (low, high) = self.threads_range();
                SpinRange {
                    lower: f64::from(low),
                    upper: f64::from(high),
                    step: 1.0,
                }
            }
        }
    }

    /// The test with the options shown.
    pub(crate) const fn test(&self) -> &Test {
        &self.test
    }

    /// The kind of test.
    pub(crate) const fn kind(&self) -> Kind {
        self.test.kind()
    }

    /// Where the page is shown.
    pub(crate) const fn mode(&self) -> Mode {
        self.mode
    }

    /// The facts of the machine.
    pub(crate) fn facts(&self) -> &Facts {
        &self.facts
    }

    /// The plan of the test on this machine, or why it cannot run here.
    pub(crate) fn plan(&self) -> Result<Plan, Unavailable> {
        Plan::new(
            &self.test,
            &self.facts.snapshot,
            &self.facts.inventory,
            &self.mask,
        )
    }

    /// Why the test cannot run on this machine; the page then shows only that.
    pub(crate) fn unavailable(&self) -> Option<Unavailable> {
        self.plan().err()
    }

    /// The estimate of the row "Run": none for a run until stopped, and none for Cooling, whose
    /// page shows no estimate.
    pub(crate) fn estimate(&self) -> Option<Duration> {
        if self.kind() == Kind::Cooling {
            return None;
        }
        estimate::estimate(&self.plan().ok()?)
    }

    /// Whether the page shows `group`.
    pub(crate) fn shows(&self, group: Group) -> bool {
        let kind = self.kind();
        let run = self.mode == Mode::Run;
        match group {
            Group::Safety => run,
            Group::Duration => kind != Kind::Cooling,
            Group::CoolingDuration => kind == Kind::Cooling,
            Group::Processor => matches!(
                kind,
                Kind::AllCores
                    | Kind::CoreByCore
                    | Kind::ProcessorDiagnostic
                    | Kind::ProcessorAndMemory
            ),
            Group::CoreByCore => kind == Kind::CoreByCore,
            Group::Memory => matches!(kind, Kind::Memory | Kind::ProcessorAndMemory),
        }
    }

    /// Whether the page shows `row`.
    pub(crate) fn shows_row(&self, row: Row) -> bool {
        let kind = self.kind();
        match row {
            Row::Mlucas => self.shows(Group::Processor) && kind != Kind::ProcessorDiagnostic,
            Row::LogicalCpus => self.shows(Group::Processor) && kind != Kind::CoreByCore,
            Row::LoadBothThreads => {
                kind == Kind::CoreByCore
                    && self
                        .facts
                        .snapshot
                        .topology
                        .cores()
                        .iter()
                        .any(|core| core.cpus.len() > 1)
            }
            Row::MemoryWorker => kind == Kind::Memory,
            Row::StopOnBattery => self.shows(Group::Safety) && self.laptop(),
        }
    }

    // The row "Run".

    /// The choices of "Run", in order: rounds only for Core by Core and Memory, "Until stopped"
    /// not for a step that is not the last.
    pub(crate) fn run_choices(&self) -> Vec<RunChoice> {
        let mut choices = vec![
            RunChoice::QuarterHour,
            RunChoice::Hour,
            RunChoice::EightHours,
            RunChoice::Custom,
        ];
        if self.kind().has_rounds() {
            choices.push(RunChoice::Rounds);
        }
        if self.mode != (Mode::Step { last: false }) {
            choices.push(RunChoice::UntilStopped);
        }
        choices
    }

    /// The choice of "Run" the test's length is.
    pub(crate) fn run_choice(&self) -> RunChoice {
        match self.test.length() {
            Length::Minutes(_) if self.custom_time => RunChoice::Custom,
            Length::Minutes(minutes) => fixed(minutes).unwrap_or(RunChoice::Custom),
            Length::Rounds(_) => RunChoice::Rounds,
            Length::UntilStopped => RunChoice::UntilStopped,
        }
    }

    /// Chooses `choice` in "Run". "For a custom time" sets 120 minutes when the time so far is a
    /// fixed one or none; "For a number of rounds" keeps the rounds, else the kept or default
    /// ones.
    ///
    /// # Errors
    ///
    /// As `Test::with_length`.
    pub(crate) fn set_run(&mut self, choice: RunChoice) -> Result<(), OptionError> {
        let length = match choice {
            RunChoice::QuarterHour => Length::Minutes(Minutes::QUARTER_HOUR),
            RunChoice::Hour => Length::Minutes(Minutes::HOUR),
            RunChoice::EightHours => Length::Minutes(Minutes::EIGHT_HOURS),
            RunChoice::Custom => match self.test.length() {
                Length::Minutes(minutes) if self.custom_time || fixed(minutes).is_none() => {
                    Length::Minutes(minutes)
                }
                Length::Minutes(_) | Length::Rounds(_) | Length::UntilStopped => {
                    Length::Minutes(Minutes::new(120)?)
                }
            },
            RunChoice::Rounds => match (self.test.length(), self.test.kept()) {
                (rounds @ Length::Rounds(_), _) | (_, Some(rounds @ Length::Rounds(_))) => rounds,
                _ => Test::default_for(self.kind()).length(),
            },
            RunChoice::UntilStopped => Length::UntilStopped,
        };
        self.test = self.test.with_length(length)?;
        self.custom_time = choice == RunChoice::Custom;
        Ok(())
    }

    /// The rounds, while the test runs for a number of them.
    pub(crate) fn rounds(&self) -> Option<u8> {
        match self.test.length() {
            Length::Rounds(rounds) => Some(rounds.get()),
            Length::Minutes(_) | Length::UntilStopped => None,
        }
    }

    /// Sets the rounds: 1 to 100.
    ///
    /// # Errors
    ///
    /// Outside the range.
    pub(crate) fn set_rounds(&mut self, rounds: u64) -> Result<(), OptionError> {
        self.test = self
            .test
            .with_length(Length::Rounds(Rounds::new(rounds)?))?;
        Ok(())
    }

    /// The time, while the test runs for one.
    pub(crate) fn minutes(&self) -> Option<u16> {
        match self.test.length() {
            Length::Minutes(minutes) => Some(minutes.get()),
            Length::Rounds(_) | Length::UntilStopped => None,
        }
    }

    /// Sets a custom time: 1 to 2880 minutes.
    ///
    /// # Errors
    ///
    /// Outside the range.
    pub(crate) fn set_minutes(&mut self, minutes: u64) -> Result<(), OptionError> {
        self.test = self
            .test
            .with_length(Length::Minutes(Minutes::new(minutes)?))?;
        self.custom_time = true;
        Ok(())
    }

    /// Replaces the options, keeping the length.
    fn set_options(&mut self, options: Options) -> Result<(), OptionError> {
        self.test = self.test.with_options(options)?;
        Ok(())
    }

    // The group "Processor".

    /// The Mlucas options and the logical CPUs of the group "Processor", as the kind holds them.
    fn processor(&self) -> Option<Processor> {
        match self.test.options() {
            Options::AllCores(processor) | Options::ProcessorAndMemory { processor, .. } => {
                Some(processor.clone())
            }
            Options::CoreByCore {
                size,
                instruction_set,
                ..
            } => Some(Processor {
                size: *size,
                instruction_set: *instruction_set,
                cpus: CpuChoice::All,
            }),
            Options::ProcessorDiagnostic { cpus } => Some(Processor {
                cpus: cpus.clone(),
                ..Processor::default()
            }),
            Options::Memory(_) | Options::Cooling { .. } => None,
        }
    }

    /// Writes the group "Processor" back into the options of the kind.
    fn set_processor(&mut self, processor: Processor) -> Result<(), OptionError> {
        let options = match self.test.options().clone() {
            Options::AllCores(_) => Options::AllCores(processor),
            Options::ProcessorAndMemory { size, .. } => {
                Options::ProcessorAndMemory { processor, size }
            }
            Options::CoreByCore { cores, .. } => Options::CoreByCore {
                size: processor.size,
                instruction_set: processor.instruction_set,
                cores,
            },
            Options::ProcessorDiagnostic { .. } => Options::ProcessorDiagnostic {
                cpus: processor.cpus,
            },
            options @ (Options::Memory(_) | Options::Cooling { .. }) => options,
        };
        self.set_options(options)
    }

    /// "Computation Size".
    pub(crate) fn size(&self) -> ComputationSize {
        self.processor()
            .map(|processor| processor.size)
            .unwrap_or_default()
    }

    /// Sets "Computation Size".
    ///
    /// # Errors
    ///
    /// None for a kind with the group; as `Test::with_options`.
    pub(crate) fn set_size(&mut self, size: ComputationSize) -> Result<(), OptionError> {
        let Some(processor) = self.processor() else {
            return Ok(());
        };
        self.set_processor(Processor { size, ..processor })
    }

    /// The choices of "Instruction Set": "Automatic", then each set this processor has.
    pub(crate) fn instruction_sets(&self) -> Vec<InstructionSet> {
        let mut sets = vec![InstructionSet::Automatic];
        sets.extend(
            [
                InstructionSet::Sse2,
                InstructionSet::Avx2,
                InstructionSet::Avx512,
            ]
            .into_iter()
            .filter(|set| self.has(*set)),
        );
        sets
    }

    /// The set "Automatic" stands for: AVX2 when the processor has it, else SSE2.
    pub(crate) fn automatic_set(&self) -> InstructionSet {
        if self.has(InstructionSet::Avx2) {
            InstructionSet::Avx2
        } else {
            InstructionSet::Sse2
        }
    }

    /// AVX2 and AVX-512, those this processor lacks.
    pub(crate) fn missing_sets(&self) -> Vec<InstructionSet> {
        [InstructionSet::Avx2, InstructionSet::Avx512]
            .into_iter()
            .filter(|set| !self.has(*set))
            .collect()
    }

    /// Whether the processor has `set`: All Cores plans with it.
    fn has(&self, set: InstructionSet) -> bool {
        let test = Test::default_for(Kind::AllCores);
        let options = Options::AllCores(Processor {
            instruction_set: set,
            ..Processor::default()
        });
        test.with_options(options).is_ok_and(|test| {
            !matches!(
                Plan::new(
                    &test,
                    &self.facts.snapshot,
                    &self.facts.inventory,
                    &self.mask
                ),
                Err(Unavailable::InstructionSetMissing(_) | Unavailable::ProcessorUnknown)
            )
        })
    }

    /// "Instruction Set".
    pub(crate) fn instruction_set(&self) -> InstructionSet {
        self.processor()
            .map(|processor| processor.instruction_set)
            .unwrap_or_default()
    }

    /// Sets "Instruction Set".
    ///
    /// # Errors
    ///
    /// As `Test::with_options`.
    pub(crate) fn set_instruction_set(&mut self, set: InstructionSet) -> Result<(), OptionError> {
        let Some(processor) = self.processor() else {
            return Ok(());
        };
        self.set_processor(Processor {
            instruction_set: set,
            ..processor
        })
    }

    /// "Logical CPUs".
    pub(crate) fn cpus(&self) -> CpuChoice {
        self.processor()
            .map(|processor| processor.cpus)
            .unwrap_or_default()
    }

    /// Sets "Logical CPUs".
    ///
    /// # Errors
    ///
    /// As `Test::with_options`.
    pub(crate) fn set_cpus(&mut self, cpus: CpuChoice) -> Result<(), OptionError> {
        let Some(processor) = self.processor() else {
            return Ok(());
        };
        self.set_processor(Processor { cpus, ..processor })
    }

    // The group "Core by Core".

    /// The options of the group "Core by Core".
    pub(crate) fn cores(&self) -> CoreByCoreOptions {
        match self.test.options() {
            Options::CoreByCore { cores, .. } => cores.clone(),
            Options::AllCores(_)
            | Options::ProcessorDiagnostic { .. }
            | Options::Memory(_)
            | Options::Cooling { .. }
            | Options::ProcessorAndMemory { .. } => CoreByCoreOptions::default(),
        }
    }

    /// Sets the options of the group "Core by Core".
    ///
    /// # Errors
    ///
    /// As `Test::with_options`.
    pub(crate) fn set_cores(&mut self, cores: CoreByCoreOptions) -> Result<(), OptionError> {
        let Options::CoreByCore {
            size,
            instruction_set,
            cores: before,
        } = self.test.options().clone()
        else {
            return Ok(());
        };
        let skip_changed = before.skip != cores.skip;
        self.set_options(Options::CoreByCore {
            size,
            instruction_set,
            cores,
        })?;
        // "Cores to Skip" edited: the page becomes an ordinary setup.
        if skip_changed {
            self.targets = None;
        }
        Ok(())
    }

    /// Sets "Time on Each Core", in half minutes.
    ///
    /// # Errors
    ///
    /// Outside 0.5 to 30 minutes.
    pub(crate) fn set_core_time(&mut self, half_minutes: u64) -> Result<(), OptionError> {
        let time_on_each_core = CoreTime::from_secs(half_minutes * 30)?;
        self.set_cores(CoreByCoreOptions {
            time_on_each_core,
            ..self.cores()
        })
    }

    /// The choices of "Order": "Preferred cores first" only where the system ranks the cores.
    pub(crate) fn orders(&self) -> Vec<CoreOrder> {
        let mut orders = vec![
            CoreOrder::InSequence,
            CoreOrder::Alternating,
            CoreOrder::Random,
        ];
        if self.ranks().is_some() {
            orders.push(CoreOrder::PreferredFirst);
        }
        orders
    }

    /// The system's ranking of the cores, where it ranks them.
    pub(crate) fn ranks(&self) -> Option<BTreeMap<CoreRef, u32>> {
        plan::core_ranks(&self.facts.snapshot.topology)
    }

    /// The number of packages.
    pub(crate) fn packages(&self) -> usize {
        self.facts.snapshot.topology.packages().len()
    }

    /// Whether the core is a performance core, on a processor with two kinds.
    pub(crate) fn performance(&self, core: CoreRef) -> Option<bool> {
        let layout = crate::cpu_map::Layout::new(&self.facts.snapshot);
        layout
            .cores()
            .find(|other| other.core == core)
            .and_then(|other| other.kind)
            .map(|kind| kind == crate::cpu_map::CoreKind::Performance)
    }

    // The group "Memory".

    /// The memory plan of the test, with the size and threads it would take by default.
    fn memory_plan(&self) -> Option<plan::Memory> {
        let mut test = self.test.clone();
        let defaults = match test.options().clone() {
            Options::Memory(options) => Options::Memory(MemoryOptions {
                size: None,
                threads: None,
                ..options
            }),
            Options::ProcessorAndMemory { processor, .. } => Options::ProcessorAndMemory {
                processor,
                size: None,
            },
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Cooling { .. } => return None,
        };
        test = test.with_options(defaults).ok()?;
        match Plan::new(
            &test,
            &self.facts.snapshot,
            &self.facts.inventory,
            &self.mask,
        )
        .ok()?
        .work
        {
            Work::Memory(memory) | Work::ProcessorAndMemory { memory, .. } => Some(memory),
            Work::Mlucas { .. } | Work::CoreByCore { .. } | Work::Diagnostic { .. } => None,
        }
    }

    /// The memory's total and free bytes.
    pub(crate) fn memory_info(&self) -> Option<(u64, u64)> {
        let info = self.facts.snapshot.memory.info.value()?;
        Some((info.total_bytes, info.available_bytes?))
    }

    /// The range of "Memory to Test, GiB", in half GiB: from 1 GiB to the most the test may take
    /// (rule 12), rounded down to a whole GiB.
    pub(crate) fn memory_range(&self) -> (u64, u64) {
        let other = match self.plan().ok().map(|plan| plan.work) {
            Some(Work::ProcessorAndMemory { cpus, .. }) => {
                MLUCAS_RESIDENT_LARGE.saturating_mul(cpus.len() as u64)
            }
            _ => 0,
        };
        let maximum = self
            .facts
            .snapshot
            .memory
            .info
            .value()
            .and_then(|info| plan::memory_sizes(info, other))
            .map_or(0, |(_, maximum)| maximum / GIB * 2);
        (2, maximum.max(2))
    }

    /// "Memory to Test", in half GiB: the size set, else the default rounded down to half a GiB.
    pub(crate) fn memory_size(&self) -> u64 {
        let set = match self.test.options() {
            Options::Memory(options) => options.size,
            Options::ProcessorAndMemory { size, .. } => *size,
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Cooling { .. } => None,
        };
        let (low, high) = self.memory_range();
        set.map_or_else(
            || {
                self.memory_plan()
                    .map_or(low, |memory| memory.size_bytes / HALF_GIB)
            },
            |size| u64::from(size.half_gib()),
        )
        .clamp(low, high)
    }

    /// Sets "Memory to Test", in half GiB.
    ///
    /// # Errors
    ///
    /// Below 1 GiB.
    pub(crate) fn set_memory_size(&mut self, half_gib: u64) -> Result<(), OptionError> {
        let size = Some(MemorySize::from_half_gib(half_gib)?);
        match self.test.options().clone() {
            Options::Memory(options) => {
                self.set_options(Options::Memory(MemoryOptions { size, ..options }))
            }
            Options::ProcessorAndMemory { processor, .. } => {
                self.set_options(Options::ProcessorAndMemory { processor, size })
            }
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Cooling { .. } => Ok(()),
        }
    }

    /// The range of "Threads": 1 to the number of logical CPUs.
    pub(crate) fn threads_range(&self) -> (u32, u32) {
        let cpus = u32::try_from(self.facts.snapshot.topology.cpus.len()).unwrap_or(u32::MAX);
        (1, cpus.max(1))
    }

    /// "Threads": the number set, else one per physical core (rule 11).
    pub(crate) fn threads(&self) -> u32 {
        match self.test.options() {
            Options::Memory(MemoryOptions {
                threads: Some(threads),
                ..
            }) => threads.get(),
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Memory(_)
            | Options::Cooling { .. }
            | Options::ProcessorAndMemory { .. } => {
                self.memory_plan().map_or(1, |memory| memory.threads)
            }
        }
    }

    /// Sets "Threads".
    ///
    /// # Errors
    ///
    /// Outside 1 to 8192.
    pub(crate) fn set_threads(&mut self, threads: u64) -> Result<(), OptionError> {
        let threads = Some(Threads::new(threads)?);
        match self.test.options().clone() {
            Options::Memory(options) => {
                self.set_options(Options::Memory(MemoryOptions { threads, ..options }))
            }
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Cooling { .. }
            | Options::ProcessorAndMemory { .. } => Ok(()),
        }
    }

    /// The pattern tests in the order shown, each with its check mark.
    pub(crate) fn patterns(&self) -> &[(Pattern, bool)] {
        &self.patterns
    }

    /// Turns the pattern test at `index` on or off; the last one on stays on. Whether it changed.
    ///
    /// # Errors
    ///
    /// As `Patterns::new`.
    pub(crate) fn set_pattern(&mut self, index: usize, on: bool) -> Result<bool, OptionError> {
        let Some((_, current)) = self.patterns.get(index).copied() else {
            return Ok(false);
        };
        let others_on = self
            .patterns
            .iter()
            .enumerate()
            .any(|(other, (_, checked))| other != index && *checked);
        if current == on || (!on && !others_on) {
            return Ok(false);
        }
        let mut patterns = self.patterns.clone();
        patterns[index].1 = on;
        self.store_patterns(patterns)?;
        Ok(true)
    }

    /// Swaps the pattern test at `index` with the one before it, or after it; its check mark goes
    /// with it.
    ///
    /// # Errors
    ///
    /// As `Patterns::new`.
    pub(crate) fn move_pattern(&mut self, index: usize, up: bool) -> Result<bool, OptionError> {
        let other = if up {
            index.checked_sub(1)
        } else {
            Some(index + 1)
        };
        let Some(other) = other.filter(|other| *other < self.patterns.len()) else {
            return Ok(false);
        };
        if index >= self.patterns.len() {
            return Ok(false);
        }
        let mut patterns = self.patterns.clone();
        patterns.swap(index, other);
        self.store_patterns(patterns)?;
        Ok(true)
    }

    /// Stores the pattern tests that are on, in the order shown.
    fn store_patterns(&mut self, rows: Vec<(Pattern, bool)>) -> Result<(), OptionError> {
        let patterns = Patterns::new(
            rows.iter()
                .filter(|(_, on)| *on)
                .map(|(pattern, _)| *pattern)
                .collect(),
        )?;
        if let Options::Memory(options) = self.test.options().clone() {
            self.set_options(Options::Memory(MemoryOptions {
                patterns,
                ..options
            }))?;
        }
        self.patterns = rows;
        Ok(())
    }

    // Cooling.

    /// "Maximum Time", in minutes.
    pub(crate) fn cooling_maximum(&self) -> u8 {
        match self.test.options() {
            Options::Cooling { maximum, .. } => maximum.get(),
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Memory(_)
            | Options::ProcessorAndMemory { .. } => CoolingMaximum::DEFAULT.get(),
        }
    }

    /// Sets "Maximum Time": 10 to 180 minutes in steps of 5.
    ///
    /// # Errors
    ///
    /// Outside the range.
    pub(crate) fn set_cooling_maximum(&mut self, minutes: u64) -> Result<(), OptionError> {
        let maximum = CoolingMaximum::new(minutes)?;
        if let Options::Cooling { settle, .. } = self.test.options().clone() {
            self.set_options(Options::Cooling { maximum, settle })?;
        }
        Ok(())
    }

    /// The temperature sensors "Settled When" offers: every one with a value, with its name and
    /// its device's driver.
    pub(crate) fn settle_sensors(&self) -> Vec<(SensorId, String, String)> {
        let Some(devices) = self.facts.snapshot.sensors.devices.value() else {
            return Vec::new();
        };
        devices
            .iter()
            .flat_map(|device| {
                let driver = device.driver.value().cloned().unwrap_or_default();
                device
                    .channels
                    .value()
                    .into_iter()
                    .flatten()
                    .filter(|channel| {
                        channel.kind == ChannelKind::Temperature && channel.value.value().is_some()
                    })
                    .filter_map(move |channel| {
                        let id = channel.id.clone()?;
                        let name = channel
                            .label
                            .value()
                            .cloned()
                            .unwrap_or_else(|| id.channel.clone());
                        Some((id, name, driver.clone()))
                    })
            })
            .collect()
    }

    /// "Settled When".
    pub(crate) fn settle(&self) -> SettleSensor {
        match self.test.options() {
            Options::Cooling { settle, .. } => settle.clone(),
            Options::AllCores(_)
            | Options::CoreByCore { .. }
            | Options::ProcessorDiagnostic { .. }
            | Options::Memory(_)
            | Options::ProcessorAndMemory { .. } => SettleSensor::Automatic,
        }
    }

    /// Sets "Settled When".
    ///
    /// # Errors
    ///
    /// As `Test::with_options`.
    pub(crate) fn set_settle(&mut self, settle: SettleSensor) -> Result<(), OptionError> {
        if let Options::Cooling { maximum, .. } = self.test.options().clone() {
            self.set_options(Options::Cooling { maximum, settle })?;
        }
        Ok(())
    }

    // The group "Safety and Errors".

    /// The form of the temperature stop on this machine.
    pub(crate) fn stop_form(&self) -> StopForm {
        crate::preferences_model::stop_form(&self.facts.snapshot.sensors)
    }

    /// Whether the machine is a laptop: it reports whether it runs on battery.
    pub(crate) fn laptop(&self) -> bool {
        safety::on_battery(&self.facts.snapshot.power).is_some()
    }
}

/// Whether the machine has the temperature sensor `id` with a value.
fn has_sensor(facts: &Facts, id: &SensorId) -> bool {
    facts
        .snapshot
        .sensors
        .devices
        .value()
        .into_iter()
        .flatten()
        .flat_map(|device| device.channels.value().into_iter().flatten())
        .any(|channel| {
            channel.kind == ChannelKind::Temperature
                && channel.value.value().is_some()
                && channel.id.as_ref() == Some(id)
        })
}

/// The fixed choice of "Run" a time is, if any.
fn fixed(minutes: Minutes) -> Option<RunChoice> {
    match minutes {
        Minutes::QUARTER_HOUR => Some(RunChoice::QuarterHour),
        Minutes::HOUR => Some(RunChoice::Hour),
        Minutes::EIGHT_HOURS => Some(RunChoice::EightHours),
        _ => None,
    }
}

/// The rows of the pattern tests: those on, in their order, then the others in the standard
/// order.
fn pattern_rows(patterns: &Patterns) -> Vec<(Pattern, bool)> {
    let on = patterns.as_slice();
    on.iter()
        .map(|pattern| (*pattern, true))
        .chain(
            Pattern::STANDARD
                .into_iter()
                .filter(|pattern| !on.contains(pattern))
                .map(|pattern| (pattern, false)),
        )
        .collect()
}
