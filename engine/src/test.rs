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

//! The tests and their options, as docs/internal/ui.md defines them ("Setup page of a test"). Every
//! option is a value checked when it is made, so an out-of-range option cannot exist.

use std::{collections::BTreeSet, fmt, time::Duration};

use machine::{cpulist::CpuList, sensors::SensorId};

use crate::schedule::Schedule;

/// An option outside the range ui.md gives it, or an option the kind of test does not take.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OptionError {
    /// A number outside its range or off its step.
    #[error("{option} must be {range}, not {value}")]
    OutOfRange {
        /// The option.
        option: &'static str,
        /// The range and step, in words.
        range: &'static str,
        /// The value given.
        value: u64,
    },
    /// "For a number of rounds" on a test that runs for a time only.
    #[error("{0} runs for a time, not a number of rounds")]
    NoRounds(Kind),
    /// An empty choice of logical CPUs.
    #[error("no logical CPU is chosen")]
    NoCpus,
    /// No pattern test, or one named twice.
    #[error("the pattern tests must be one to eight different tests")]
    Patterns,
    /// Options of another kind than the test's.
    #[error("options of {given} for a test of {test}")]
    OtherKind {
        /// The test's kind.
        test: Kind,
        /// The kind of the options given.
        given: Kind,
    },
}

/// An inclusive range of a numeric option, with a step from its start.
pub struct Range {
    option: &'static str,
    words: &'static str,
    /// The lowest value.
    pub low: u64,
    /// The highest value.
    pub high: u64,
    /// The step between two values, from the lowest.
    pub step: u64,
}

impl Range {
    fn check(&self, value: u64) -> Result<u64, OptionError> {
        if value < self.low || value > self.high || !(value - self.low).is_multiple_of(self.step) {
            return Err(OptionError::OutOfRange {
                option: self.option,
                range: self.words,
                value,
            });
        }
        Ok(value)
    }
}

/// The kinds of test.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Every logical CPU at once.
    AllCores,
    /// One core at a time.
    CoreByCore,
    /// OpenDCDiag.
    ProcessorDiagnostic,
    /// The memory worker.
    Memory,
    /// Full load until the temperatures settle.
    Cooling,
    /// Large computations next to the memory test.
    ProcessorAndMemory,
}

impl Kind {
    /// The six kinds, in the order of the Test view.
    pub const ALL: [Self; 6] = [
        Self::AllCores,
        Self::CoreByCore,
        Self::ProcessorDiagnostic,
        Self::Memory,
        Self::Cooling,
        Self::ProcessorAndMemory,
    ];

    /// Whether the kind can run for a number of rounds (Core by Core and Memory).
    #[must_use]
    pub const fn has_rounds(self) -> bool {
        match self {
            Self::CoreByCore | Self::Memory => true,
            Self::AllCores
            | Self::ProcessorDiagnostic
            | Self::Cooling
            | Self::ProcessorAndMemory => false,
        }
    }
}

impl fmt::Display for Kind {
    /// The title of the test in English, for logs and the harness; the interface translates.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::AllCores => "All Cores",
            Self::CoreByCore => "Core by Core",
            Self::ProcessorDiagnostic => "Processor Diagnostic",
            Self::Memory => "Memory",
            Self::Cooling => "Cooling",
            Self::ProcessorAndMemory => "Processor and Memory",
        })
    }
}

/// A fixed time of a test, in whole minutes: 1 to 2880 (the row "Minutes").
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u64")]
pub struct Minutes(u16);

impl Minutes {
    /// 10 minutes, the All Cores step of the Quick Check.
    pub const TEN: Self = Self(10);
    /// 15 minutes.
    pub const QUARTER_HOUR: Self = Self(15);
    /// 1 hour.
    pub const HOUR: Self = Self(60);
    /// 8 hours.
    pub const EIGHT_HOURS: Self = Self(480);

    /// The values it takes, in the unit it is given in.
    pub const RANGE: Range = Range {
        option: "the time",
        words: "1 to 2880 minutes",
        low: 1,
        high: 2880,
        step: 1,
    };

    /// # Errors
    ///
    /// [`OptionError::OutOfRange`] outside 1 to 2880.
    pub fn new(minutes: u64) -> Result<Self, OptionError> {
        let minutes = Self::RANGE.check(minutes)?;
        Ok(Self(u16::try_from(minutes).unwrap_or(u16::MAX)))
    }

    /// The number of minutes.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }

    /// The time as a duration.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0) * 60)
    }
}

/// A number of rounds: 1 to 100 (the row "Rounds").
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u64")]
pub struct Rounds(u8);

impl Rounds {
    /// One round.
    pub const ONE: Self = Self(1);
    /// Two rounds, the Core by Core step of Overnight.
    pub const TWO: Self = Self(2);
    /// Four rounds, the default of Memory.
    pub const FOUR: Self = Self(4);

    /// The values it takes, in the unit it is given in.
    pub const RANGE: Range = Range {
        option: "the rounds",
        words: "1 to 100",
        low: 1,
        high: 100,
        step: 1,
    };

    /// # Errors
    ///
    /// [`OptionError::OutOfRange`] outside 1 to 100.
    pub fn new(rounds: u64) -> Result<Self, OptionError> {
        let rounds = Self::RANGE.check(rounds)?;
        Ok(Self(u8::try_from(rounds).unwrap_or(u8::MAX)))
    }

    /// The number of rounds.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// How long a test runs (the row "Run").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Length {
    /// For a fixed time: the three fixed choices and "For a custom time" alike.
    Minutes(Minutes),
    /// For a number of rounds: Core by Core and Memory only.
    Rounds(Rounds),
    /// Until the user stops it.
    UntilStopped,
}

/// "Computation Size": the FFT lengths Mlucas runs.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ComputationSize {
    /// "All sizes, in turn".
    #[default]
    All,
    /// "Small: in the cache, most heat".
    Small,
    /// "Medium".
    Medium,
    /// "Large: also exercises memory".
    Large,
}

/// "Instruction Set": the Mlucas build.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum InstructionSet {
    /// "Automatic": the widest the processor has, at most AVX2.
    #[default]
    Automatic,
    /// SSE2.
    Sse2,
    /// AVX2 (with FMA).
    Avx2,
    /// AVX-512.
    Avx512,
}

impl fmt::Display for InstructionSet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Automatic => "Automatic",
            Self::Sse2 => "SSE2",
            Self::Avx2 => "AVX2",
            Self::Avx512 => "AVX-512",
        })
    }
}

/// The logical CPUs a test runs on (the row "Logical CPUs").
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", try_from = "CpuChoiceRead")]
pub enum CpuChoice {
    /// All of them ("All {n}").
    #[default]
    All,
    /// These ("{k} of {n}"); never empty.
    Only(CpuList),
}

impl CpuChoice {
    /// # Errors
    ///
    /// [`OptionError::NoCpus`] for an empty list.
    pub fn only(cpus: CpuList) -> Result<Self, OptionError> {
        if cpus.is_empty() {
            return Err(OptionError::NoCpus);
        }
        Ok(Self::Only(cpus))
    }

    /// Whether `cpu` is chosen.
    #[must_use]
    pub fn contains(&self, cpu: u32) -> bool {
        match self {
            Self::All => true,
            Self::Only(cpus) => cpus.contains(cpu),
        }
    }
}

/// The group "Processor" of All Cores and of Processor and Memory.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Processor {
    /// "Computation Size".
    pub size: ComputationSize,
    /// "Instruction Set".
    pub instruction_set: InstructionSet,
    /// "Logical CPUs".
    pub cpus: CpuChoice,
}

/// "Time on Each Core": 0.5 to 30 minutes in steps of 0.5, kept in half minutes.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u64")]
pub struct CoreTime(u8);

impl CoreTime {
    /// The default, 3 minutes.
    pub const DEFAULT: Self = Self(6);

    /// The values it takes, in the unit it is given in.
    pub const RANGE: Range = Range {
        option: "the time on each core",
        words: "30 to 1800 seconds in steps of 30",
        low: 30,
        high: 1800,
        step: 30,
    };

    /// # Errors
    ///
    /// [`OptionError::OutOfRange`] outside 30 to 1800 seconds or off a step of 30.
    pub fn from_secs(seconds: u64) -> Result<Self, OptionError> {
        let seconds = Self::RANGE.check(seconds)?;
        Ok(Self(u8::try_from(seconds / 30).unwrap_or(u8::MAX)))
    }

    /// The time in seconds.
    #[must_use]
    pub fn secs(self) -> u64 {
        u64::from(self.0) * 30
    }

    /// The time as a duration.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_secs(self.secs())
    }
}

impl Default for CoreTime {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// "Order" of Core by Core (rule 14: "Random" is shuffled anew for every round).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CoreOrder {
    /// "In sequence": by package, cache group and core.
    #[default]
    InSequence,
    /// "Alternating, distant cores".
    Alternating,
    /// "Random".
    Random,
    /// "Preferred cores first", by the system's ranking.
    PreferredFirst,
}

/// "Load Both Threads of a Core".
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CoreThreads {
    /// Off: one thread per core, so the core reaches its highest clock.
    #[default]
    One,
    /// On.
    Both,
}

/// "Load Pattern" of Core by Core: whether the engine runs without a break, or stops for a moment
/// now and then so that the core drops to idle and comes back to its highest clock. The method is
/// `CoreCycler`'s; the transitions it adds are where some undervolted cores fail.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadPattern {
    /// "Steady": the engine runs without a break.
    #[default]
    Steady,
    /// "Load and Idle": 10 s of load, then 1 s idle ([`Schedule::LOAD_AND_IDLE`]).
    LoadAndIdle,
    /// "Rapid Load and Idle": 500 ms of load, then 500 ms idle ([`Schedule::RAPID`]).
    RapidLoadAndIdle,
}

impl LoadPattern {
    /// Every pattern, in the order the setup page lists them.
    pub const ALL: [Self; 3] = [Self::Steady, Self::LoadAndIdle, Self::RapidLoadAndIdle];

    /// Whether the engine runs without a break.
    #[must_use]
    pub const fn is_steady(&self) -> bool {
        matches!(self, Self::Steady)
    }

    /// Its load and idle windows; `None` for "Steady".
    #[must_use]
    pub const fn schedule(self) -> Option<Schedule> {
        match self {
            Self::Steady => None,
            Self::LoadAndIdle => Some(Schedule::LOAD_AND_IDLE),
            Self::RapidLoadAndIdle => Some(Schedule::RAPID),
        }
    }
}

/// A core, by its package and its core number within the package (`core_id`), which "Core {N}"
/// names.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(deny_unknown_fields)]
pub struct CoreRef {
    /// `physical_package_id`.
    pub package: u32,
    /// `core_id`.
    pub core: u32,
}

/// The group "Core by Core".
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CoreByCoreOptions {
    /// "Time on Each Core".
    pub time_on_each_core: CoreTime,
    /// "Order".
    pub order: CoreOrder,
    /// "Load Both Threads of a Core".
    pub threads: CoreThreads,
    /// "Cores to Skip".
    pub skip: BTreeSet<CoreRef>,
    /// "Load Pattern": a test, a record or a file from before it reads as "Steady", and "Steady"
    /// is not written, so theirs stay as they were.
    #[serde(default, skip_serializing_if = "LoadPattern::is_steady")]
    pub load: LoadPattern,
}

/// "Memory to Test": at least 1 GiB, in steps of 0.5 GiB, kept in half GiB. The upper end is the
/// machine's (what is free less the headroom), so the plan caps it, not this value.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u64")]
pub struct MemorySize(u32);

impl MemorySize {
    /// The values it takes, in the unit it is given in.
    pub const RANGE: Range = Range {
        option: "the memory to test",
        words: "1 GiB to 1 PiB in steps of 0.5 GiB",
        low: 2,
        high: 2 << 20,
        step: 1,
    };

    /// # Errors
    ///
    /// [`OptionError::OutOfRange`] below 1 GiB or above 1 PiB.
    pub fn from_half_gib(halves: u64) -> Result<Self, OptionError> {
        let halves = Self::RANGE.check(halves)?;
        Ok(Self(u32::try_from(halves).unwrap_or(u32::MAX)))
    }

    /// The size in half GiB.
    #[must_use]
    pub const fn half_gib(self) -> u32 {
        self.0
    }

    /// The size in bytes.
    #[must_use]
    pub fn bytes(self) -> u64 {
        u64::from(self.0) * (512 << 20)
    }
}

/// "Threads" of the memory test, at most the 8192 CPUs a kernel can have; the plan caps it to the
/// CPUs the process may use.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u64")]
pub struct Threads(u32);

impl Threads {
    /// The values it takes, in the unit it is given in.
    pub const RANGE: Range = Range {
        option: "the threads",
        words: "1 to 8192",
        low: 1,
        high: 8192,
        step: 1,
    };

    /// # Errors
    ///
    /// [`OptionError::OutOfRange`] outside 1 to 8192.
    pub fn new(threads: u64) -> Result<Self, OptionError> {
        let threads = Self::RANGE.check(threads)?;
        Ok(Self(u32::try_from(threads).unwrap_or(u32::MAX)))
    }

    /// The number of threads.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A pattern test of the memory worker, by its name on the worker's command line.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum Pattern {
    /// "Own address".
    OwnAddress,
    /// "Mirror copy".
    MirrorCopy,
    /// "Random data".
    Random,
    /// "Jumps".
    Jump,
    /// "Block sequential".
    BlockSequential,
    /// "Moving inversions".
    MovingInversions,
    /// "Walking bits".
    WalkingBits,
    /// "Hold".
    Hold,
}

impl Pattern {
    /// The eight, in the standard order.
    pub const STANDARD: [Self; 8] = [
        Self::OwnAddress,
        Self::MirrorCopy,
        Self::Random,
        Self::Jump,
        Self::BlockSequential,
        Self::MovingInversions,
        Self::WalkingBits,
        Self::Hold,
    ];

    /// The name on the worker's command line (`--tests`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::OwnAddress => "own-address",
            Self::MirrorCopy => "mirror-copy",
            Self::Random => "random",
            Self::Jump => "jump",
            Self::BlockSequential => "block-sequential",
            Self::MovingInversions => "moving-inversions",
            Self::WalkingBits => "walking-bits",
            Self::Hold => "hold",
        }
    }
}

/// "Pattern Tests": one to eight different tests, in the order they run.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "Vec<Pattern>")]
pub struct Patterns(Vec<Pattern>);

impl Patterns {
    /// # Errors
    ///
    /// [`OptionError::Patterns`] for none, or a test named twice.
    pub fn new(patterns: Vec<Pattern>) -> Result<Self, OptionError> {
        let distinct: BTreeSet<Pattern> = patterns.iter().copied().collect();
        if patterns.is_empty() || distinct.len() != patterns.len() {
            return Err(OptionError::Patterns);
        }
        Ok(Self(patterns))
    }

    /// The tests in the order they run.
    #[must_use]
    pub fn as_slice(&self) -> &[Pattern] {
        &self.0
    }

    /// Whether these are all eight in the standard order.
    #[must_use]
    pub fn is_standard(&self) -> bool {
        self.0 == Pattern::STANDARD
    }
}

impl Default for Patterns {
    fn default() -> Self {
        Self(Pattern::STANDARD.to_vec())
    }
}

/// The group "Memory". `None` is the default: most of what is free, and one thread per core.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct MemoryOptions {
    /// "Memory to Test".
    pub size: Option<MemorySize>,
    /// "Threads".
    pub threads: Option<Threads>,
    /// "Pattern Tests".
    pub patterns: Patterns,
}

/// "Maximum Time" of Cooling: 10 to 180 minutes in steps of 5.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(try_from = "u64")]
pub struct CoolingMaximum(u8);

impl CoolingMaximum {
    /// The default, 45 minutes.
    pub const DEFAULT: Self = Self(45);

    /// The values it takes, in the unit it is given in.
    pub const RANGE: Range = Range {
        option: "the maximum time",
        words: "10 to 180 minutes in steps of 5",
        low: 10,
        high: 180,
        step: 5,
    };

    /// # Errors
    ///
    /// [`OptionError::OutOfRange`] outside 10 to 180 or off a step of 5.
    pub fn new(minutes: u64) -> Result<Self, OptionError> {
        let minutes = Self::RANGE.check(minutes)?;
        Ok(Self(u8::try_from(minutes).unwrap_or(u8::MAX)))
    }

    /// The number of minutes.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }

    /// The time as a duration.
    #[must_use]
    pub fn duration(self) -> Duration {
        Duration::from_secs(u64::from(self.0) * 60)
    }
}

impl Default for CoolingMaximum {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// "Settled When".
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettleSensor {
    /// "Automatic: the slowest sensor".
    #[default]
    Automatic,
    /// This temperature sensor.
    Sensor(SensorId),
}

/// The options of each kind.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Options {
    /// All Cores.
    AllCores(Processor),
    /// Core by Core: the computation size and the instruction set of the group "Processor"; its
    /// CPUs come from the group "Core by Core" (rule 13).
    CoreByCore {
        /// "Computation Size".
        size: ComputationSize,
        /// "Instruction Set".
        instruction_set: InstructionSet,
        /// The group "Core by Core".
        cores: CoreByCoreOptions,
    },
    /// Processor Diagnostic: only the logical CPUs. Computation size and instruction set belong
    /// to Mlucas (rule 15).
    ProcessorDiagnostic {
        /// "Logical CPUs".
        cpus: CpuChoice,
    },
    /// Memory.
    Memory(MemoryOptions),
    /// Cooling: its own group "Duration"; it runs Small on every logical CPU.
    Cooling {
        /// "Maximum Time".
        maximum: CoolingMaximum,
        /// "Settled When".
        settle: SettleSensor,
    },
    /// Processor and Memory: the group "Processor", and of the group "Memory" only the size.
    ProcessorAndMemory {
        /// The group "Processor".
        processor: Processor,
        /// "Memory to Test".
        size: Option<MemorySize>,
    },
}

impl Options {
    /// The kind these options belong to.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self {
            Self::AllCores(_) => Kind::AllCores,
            Self::CoreByCore { .. } => Kind::CoreByCore,
            Self::ProcessorDiagnostic { .. } => Kind::ProcessorDiagnostic,
            Self::Memory(_) => Kind::Memory,
            Self::Cooling { .. } => Kind::Cooling,
            Self::ProcessorAndMemory { .. } => Kind::ProcessorAndMemory,
        }
    }

    /// The default options of `kind`.
    #[must_use]
    pub fn default_for(kind: Kind) -> Self {
        match kind {
            Kind::AllCores => Self::AllCores(Processor::default()),
            Kind::CoreByCore => Self::CoreByCore {
                size: ComputationSize::default(),
                instruction_set: InstructionSet::default(),
                cores: CoreByCoreOptions::default(),
            },
            Kind::ProcessorDiagnostic => Self::ProcessorDiagnostic {
                cpus: CpuChoice::All,
            },
            Kind::Memory => Self::Memory(MemoryOptions::default()),
            Kind::Cooling => Self::Cooling {
                maximum: CoolingMaximum::DEFAULT,
                settle: SettleSensor::Automatic,
            },
            Kind::ProcessorAndMemory => Self::ProcessorAndMemory {
                processor: Processor {
                    size: ComputationSize::Large,
                    ..Processor::default()
                },
                size: None,
            },
        }
    }
}

/// A test: its kind, how long it runs and its options.
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "TestRead")]
pub struct Test {
    length: Length,
    /// While the test runs until stopped: the rounds (Core by Core, Memory) or the time (the
    /// others) it had before, which rule 17 brings back when the step must have an end.
    kept: Option<Length>,
    options: Options,
}

impl Test {
    /// A test with these options.
    ///
    /// Cooling ends by itself, at most after its maximum time (in its options); its length is
    /// always [`Length::UntilStopped`] here, whatever `length` says.
    ///
    /// # Errors
    ///
    /// [`OptionError::NoRounds`] for rounds on a kind that runs for a time only.
    pub fn new(length: Length, options: Options) -> Result<Self, OptionError> {
        let kind = options.kind();
        let length = match (kind, length) {
            (Kind::Cooling, _) => Length::UntilStopped,
            (_, Length::Rounds(_)) if !kind.has_rounds() => {
                return Err(OptionError::NoRounds(kind));
            }
            (_, length) => length,
        };
        Ok(Self {
            length,
            kept: None,
            options,
        })
    }

    /// The test of `kind` with its default options (ui.md, "Group Duration", "Defaults").
    #[must_use]
    pub fn default_for(kind: Kind) -> Self {
        let length = match kind {
            Kind::AllCores | Kind::ProcessorAndMemory => Length::Minutes(Minutes::HOUR),
            Kind::CoreByCore => Length::Rounds(Rounds::ONE),
            Kind::ProcessorDiagnostic => Length::Minutes(Minutes::QUARTER_HOUR),
            Kind::Memory => Length::Rounds(Rounds::FOUR),
            Kind::Cooling => Length::UntilStopped,
        };
        Self {
            length,
            kept: None,
            options: Options::default_for(kind),
        }
    }

    /// The kind.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        self.options.kind()
    }

    /// How long it runs; Cooling's maximum is in its options.
    #[must_use]
    pub const fn length(&self) -> Length {
        self.length
    }

    /// The options.
    #[must_use]
    pub const fn options(&self) -> &Options {
        &self.options
    }

    /// Whether it runs until stopped. Never Cooling, which ends by itself.
    #[must_use]
    pub fn runs_until_stopped(&self) -> bool {
        self.kind() != Kind::Cooling && self.length == Length::UntilStopped
    }

    /// The rounds or the time the test had before it was set to run until stopped: what rule 17
    /// brings back. Rounds for Core by Core and Memory, a time for the others; `None` while the
    /// test has an end, or when it had none of its kind before.
    #[must_use]
    pub const fn kept(&self) -> Option<Length> {
        self.kept
    }

    /// The same test with another length. Set to "Until stopped", it keeps the rounds (Core by
    /// Core, Memory) or the time (the others) it had, for [`Test::with_an_end`].
    ///
    /// # Errors
    ///
    /// As [`Test::new`].
    pub fn with_length(&self, length: Length) -> Result<Self, OptionError> {
        let mut test = Self::new(length, self.options.clone())?;
        if test.runs_until_stopped() {
            let has_rounds = self.kind().has_rounds();
            test.kept = match self.length {
                Length::Rounds(_) if has_rounds => Some(self.length),
                Length::Minutes(_) if !has_rounds => Some(self.length),
                Length::UntilStopped => self.kept,
                Length::Rounds(_) | Length::Minutes(_) => None,
            };
        }
        Ok(test)
    }

    /// The same test with other options of its kind: its length, and the rounds or time it keeps
    /// while it runs until stopped, stay (rule 17).
    ///
    /// # Errors
    ///
    /// [`OptionError::OtherKind`] for options of another kind.
    pub fn with_options(&self, options: Options) -> Result<Self, OptionError> {
        if options.kind() != self.kind() {
            return Err(OptionError::OtherKind {
                test: self.kind(),
                given: options.kind(),
            });
        }
        Ok(Self {
            length: self.length,
            kept: self.kept,
            options,
        })
    }

    /// The test with an end, for a step that can no longer run until stopped (rule 17): Core by
    /// Core and Memory to their kept rounds, else their default rounds; the others to their kept
    /// time, else 1 hour. A test that has an end is returned as it is.
    #[must_use]
    pub fn with_an_end(&self) -> Self {
        if !self.runs_until_stopped() {
            return self.clone();
        }
        let length = self
            .kept
            .unwrap_or_else(|| match Self::default_for(self.kind()).length {
                rounds @ Length::Rounds(_) => rounds,
                Length::Minutes(_) | Length::UntilStopped => Length::Minutes(Minutes::HOUR),
            });
        self.with_length(length).unwrap_or_else(|_| self.clone())
    }
}

/// Read back from a record, checked as [`Minutes`]'s constructor checks it, in the unit it is
/// serialised in.
impl TryFrom<u64> for Minutes {
    type Error = OptionError;

    fn try_from(minutes: u64) -> Result<Self, Self::Error> {
        Self::new(minutes)
    }
}

/// Read back from a record, checked as [`Rounds`]'s constructor checks it, in the unit it is
/// serialised in.
impl TryFrom<u64> for Rounds {
    type Error = OptionError;

    fn try_from(rounds: u64) -> Result<Self, Self::Error> {
        Self::new(rounds)
    }
}

/// Read back from a record, checked as [`CoreTime`]'s constructor checks it, in the unit it is
/// serialised in.
impl TryFrom<u64> for CoreTime {
    type Error = OptionError;

    fn try_from(halves: u64) -> Result<Self, Self::Error> {
        Self::from_secs(halves.saturating_mul(30))
    }
}

/// Read back from a record, checked as [`MemorySize`]'s constructor checks it, in the unit it is
/// serialised in.
impl TryFrom<u64> for MemorySize {
    type Error = OptionError;

    fn try_from(halves: u64) -> Result<Self, Self::Error> {
        Self::from_half_gib(halves)
    }
}

/// Read back from a record, checked as [`Threads`]'s constructor checks it, in the unit it is
/// serialised in.
impl TryFrom<u64> for Threads {
    type Error = OptionError;

    fn try_from(threads: u64) -> Result<Self, Self::Error> {
        Self::new(threads)
    }
}

/// Read back from a record, checked as [`CoolingMaximum`]'s constructor checks it, in the unit it is
/// serialised in.
impl TryFrom<u64> for CoolingMaximum {
    type Error = OptionError;

    fn try_from(minutes: u64) -> Result<Self, Self::Error> {
        Self::new(minutes)
    }
}

/// Read back from a record, checked as [`Patterns::new`] checks it.
impl TryFrom<Vec<Pattern>> for Patterns {
    type Error = OptionError;

    fn try_from(patterns: Vec<Pattern>) -> Result<Self, Self::Error> {
        Self::new(patterns)
    }
}

/// A [`CpuChoice`] as it is serialised, read back before it is checked.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum CpuChoiceRead {
    All,
    Only(CpuList),
}

impl TryFrom<CpuChoiceRead> for CpuChoice {
    type Error = OptionError;

    fn try_from(read: CpuChoiceRead) -> Result<Self, Self::Error> {
        match read {
            CpuChoiceRead::All => Ok(Self::All),
            CpuChoiceRead::Only(cpus) => Self::only(cpus),
        }
    }
}

/// A [`Test`] as it is serialised, read back before it is checked.
#[derive(serde::Deserialize)]
struct TestRead {
    length: Length,
    kept: Option<Length>,
    options: Options,
}

impl TryFrom<TestRead> for Test {
    type Error = OptionError;

    /// Checked as [`Test::new`] checks it; the length it keeps only while it runs until stopped,
    /// and only of the kind [`Test::with_length`] keeps.
    fn try_from(read: TestRead) -> Result<Self, Self::Error> {
        let mut test = Self::new(read.length, read.options)?;
        if test.runs_until_stopped() {
            let has_rounds = test.kind().has_rounds();
            test.kept = read.kept.filter(|kept| match kept {
                Length::Rounds(_) => has_rounds,
                Length::Minutes(_) => !has_rounds,
                Length::UntilStopped => false,
            });
        }
        Ok(test)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_checked() {
        assert!(Minutes::new(0).is_err());
        assert_eq!(Minutes::new(2880).map(Minutes::get), Ok(2880));
        assert!(Minutes::new(2881).is_err());
        assert!(Rounds::new(0).is_err());
        assert!(Rounds::new(101).is_err());
        assert_eq!(CoreTime::from_secs(30).map(CoreTime::secs), Ok(30));
        assert!(CoreTime::from_secs(45).is_err());
        assert!(CoreTime::from_secs(1830).is_err());
        assert!(CoolingMaximum::new(5).is_err());
        assert!(CoolingMaximum::new(12).is_err());
        assert_eq!(CoolingMaximum::new(180).map(CoolingMaximum::get), Ok(180));
        assert!(MemorySize::from_half_gib(1).is_err());
        assert_eq!(
            MemorySize::from_half_gib(3).map(MemorySize::bytes),
            Ok(3 << 29)
        );
        assert!(Threads::new(0).is_err());
        assert!(Patterns::new(vec![]).is_err());
        assert!(Patterns::new(vec![Pattern::Hold, Pattern::Hold]).is_err());
        assert!(CpuChoice::only(CpuList::default()).is_err());
    }

    #[test]
    fn rounds_only_where_the_kind_has_them() {
        for kind in Kind::ALL {
            let test = Test::new(Length::Rounds(Rounds::ONE), Options::default_for(kind));
            match kind {
                Kind::CoreByCore | Kind::Memory => assert!(test.is_ok(), "{kind}"),
                Kind::Cooling => {
                    assert_eq!(test.map(|test| test.length()), Ok(Length::UntilStopped));
                }
                Kind::AllCores | Kind::ProcessorDiagnostic | Kind::ProcessorAndMemory => {
                    assert_eq!(test, Err(OptionError::NoRounds(kind)));
                }
            }
        }
    }

    #[test]
    fn new_options_keep_the_length_and_what_rule_17_brings_back() {
        let eight = Length::Rounds(Rounds::new(8).unwrap());
        let stopped = Test::default_for(Kind::Memory)
            .with_length(eight)
            .unwrap()
            .with_length(Length::UntilStopped)
            .unwrap();
        let Options::Memory(mut options) = stopped.options().clone() else {
            unreachable!("the options of Memory");
        };
        options.patterns = Patterns::new(vec![Pattern::Hold, Pattern::OwnAddress]).unwrap();
        let edited = stopped.with_options(Options::Memory(options)).unwrap();
        assert_eq!(edited.length(), Length::UntilStopped);
        assert_eq!(edited.kept(), Some(eight));
        assert_eq!(edited.with_an_end().length(), eight);
        assert_eq!(
            edited.with_options(Options::default_for(Kind::AllCores)),
            Err(OptionError::OtherKind {
                test: Kind::Memory,
                given: Kind::AllCores
            })
        );
    }

    #[test]
    fn a_step_keeps_its_end_while_it_runs_until_stopped() {
        let eight = Length::Rounds(Rounds::new(8).unwrap());
        let memory = Test::default_for(Kind::Memory).with_length(eight).unwrap();
        let stopped = memory.with_length(Length::UntilStopped).unwrap();
        assert_eq!(stopped.kept(), Some(eight));
        assert_eq!(stopped.with_an_end().length(), eight);
        assert_eq!(stopped.with_an_end().kept(), None);
        let twenty = Length::Minutes(Minutes::new(20).unwrap());
        let all = Test::default_for(Kind::AllCores)
            .with_length(twenty)
            .unwrap();
        let stopped = all.with_length(Length::UntilStopped).unwrap();
        assert_eq!(stopped.with_an_end().length(), twenty);
        // A time is not kept for a kind that converts to rounds: its default rounds apply.
        let cores = Test::default_for(Kind::CoreByCore)
            .with_length(twenty)
            .unwrap()
            .with_length(Length::UntilStopped)
            .unwrap();
        assert_eq!(cores.kept(), None);
        assert_eq!(cores.with_an_end().length(), Length::Rounds(Rounds::ONE));
        let fresh = Test::new(Length::UntilStopped, Options::default_for(Kind::AllCores)).unwrap();
        assert_eq!(fresh.with_an_end().length(), Length::Minutes(Minutes::HOUR));
    }

    #[test]
    fn defaults_follow_ui() {
        assert_eq!(
            Test::default_for(Kind::AllCores).length(),
            Length::Minutes(Minutes::HOUR)
        );
        assert_eq!(
            Test::default_for(Kind::Memory).length(),
            Length::Rounds(Rounds::FOUR)
        );
        let Options::ProcessorAndMemory { processor, .. } =
            Test::default_for(Kind::ProcessorAndMemory)
                .options()
                .clone()
        else {
            panic!("the options of Processor and Memory");
        };
        assert_eq!(processor.size, ComputationSize::Large);
        assert!(!Test::default_for(Kind::Cooling).runs_until_stopped());
    }
}
