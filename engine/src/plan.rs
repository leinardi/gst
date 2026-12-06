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

//! Planning: which engine processes run on which logical CPUs, in which order and for how long. A
//! pure function of the test, the snapshot, the installed engines and the CPUs this process may
//! use, so every rule is a unit test.

use std::{collections::BTreeMap, fmt, path::PathBuf, time::Duration};

use machine::{
    Snapshot,
    features::{CpuInfo, Diagnostic as DiagnosticSupport, MlucasBuild},
    memory::MemInfo,
    sensors::{ChannelKind, SensorId, Sensors},
    topology::{Core, Topology},
};

use crate::{
    inventory::{CpuMask, Engine, Inventory},
    test::{
        ComputationSize, CoreByCoreOptions, CoreOrder, CoreRef, CoreThreads, CpuChoice,
        InstructionSet, Kind, Length, MemoryOptions, MemorySize, Options, Patterns, SettleSensor,
        Test,
    },
};

/// The FFT lengths of "Small": cache-resident, the hottest in spike 3 (8K to 32K).
const SMALL: [u32; 3] = [8, 16, 32];
/// The FFT lengths of "Medium".
const MEDIUM: [u32; 3] = [64, 128, 256];
/// The FFT lengths of "Large": the validation engine's set of spike 1a, beyond the caches.
const LARGE: [u32; 3] = [512, 1024, 2048];
/// Above this length a self-test runs 100 iterations instead of 1000: Mlucas has reference
/// residues for 100, 1000 and 10000 only, and 1000 iterations of every radix set at 1024K and
/// 2048K take minutes.
const LONG_ITERATIONS_UP_TO_K: u32 = 512;

/// How long one Mlucas process runs one FFT length before it is replaced by the next length of its
/// rotation. A start costs about 0.14 s (spike 5: 20 passes at 64K, 30.9 s as 20 starts against
/// 28.2 s in one loop), well under 1 % of a minute.
pub const ROTATION_SLICE: Duration = Duration::from_secs(60);

/// The resident size budgeted for one Mlucas process at "Large", which Processor and Memory takes
/// from the memory test's default. Measured in the Devel Flatpak on 2026-12-04 (AVX2 build, 20 s
/// per length): at most 26 MB at 512K, 55 MB at 1024K, 91 MB at 2048K; rounded up.
pub const MLUCAS_RESIDENT_LARGE: u64 = 96 << 20;

/// The least memory test worth running: the 64 MiB of the engine self-test.
pub const MEMORY_MINIMUM: u64 = 64 << 20;

const GIB: u64 = 1 << 30;

/// The hwmon drivers whose temperature channels are the processor's: AMD (`k10temp`,
/// `zenpower`), Intel (`coretemp`) and the system-on-chip thermal zone of a Raspberry Pi and other Arm boards
/// (`cpu_thermal`). These are drivers, not models.
pub const PROCESSOR_TEMPERATURE_DRIVERS: [&str; 4] =
    ["k10temp", "zenpower", "coretemp", "cpu_thermal"];

/// Why a test cannot run on this machine. `Display` is the English text of ui.md, for logs and the
/// harness; the interface translates it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Unavailable {
    /// The engine's program is not installed.
    #[error("The {0} engine is not installed.")]
    EngineMissing(Engine),
    /// The diagnostic needs flags this x86-64 processor lacks.
    #[error("{}", missing_flags(missing))]
    DiagnosticFlags {
        /// The flags missing, sorted.
        missing: Vec<String>,
    },
    /// The diagnostic runs on x86-64 only.
    #[error("Needs a 64-bit x86 processor with AVX2. This one is not an x86 processor.")]
    DiagnosticNotX86,
    /// `/proc/cpuinfo` gave no processor.
    #[error("The processor could not be identified.")]
    ProcessorUnknown,
    /// No build of Mlucas runs on this processor.
    #[error("No build of Mlucas runs on this processor.")]
    NoMlucasBuild,
    /// The chosen instruction set is not on this processor.
    #[error("This processor has no {0}.")]
    InstructionSetMissing(InstructionSet),
    /// Cooling without a processor temperature sensor.
    #[error("Needs a processor temperature sensor, and this machine has none.")]
    NoTemperatureSensor,
    /// The online CPUs could not be read.
    #[error("The logical CPUs could not be read.")]
    TopologyUnknown,
    /// None of the chosen CPUs is in the affinity of the process.
    #[error("None of the chosen logical CPUs is available to GST.")]
    NoCpus,
    /// `MemTotal` or `MemAvailable` could not be read.
    #[error("The free memory could not be read.")]
    MemoryUnknown,
    /// Less than [`MEMORY_MINIMUM`] is free beyond the headroom.
    #[error("Too little memory is free to test.")]
    LittleMemory,
}

/// ui.md's sentence for a processor without the diagnostic's flags: "This one has SSE2 only." when
/// AVX2 is what it lacks, else the flags it lacks.
fn missing_flags(missing: &[String]) -> String {
    let tail = if missing.iter().any(|flag| flag == "avx2") {
        "This one has SSE2 only.".to_owned()
    } else {
        format!("This one lacks {}.", missing.join(", ").to_uppercase())
    };
    format!("Needs a 64-bit x86 processor with AVX2. {tail}")
}

/// One FFT length Mlucas runs, and the iterations of each of its self-tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FftLength {
    /// The length in K (`-fft`).
    pub kilo: u32,
    /// `-iters`.
    pub iterations: u32,
}

impl FftLength {
    fn new(kilo: u32) -> Self {
        let iterations = if kilo <= LONG_ITERATIONS_UP_TO_K {
            1000
        } else {
            100
        };
        Self { kilo, iterations }
    }
}

/// The radix sets that pass Mlucas's self-test on `ARMv8`, for each FFT length at which others do
/// not: at the self-test's exponent, the largest of the length, every radix set whose leading
/// radix is 128 or 1024 halts with `ERR_ROUNDOFF` at a roundoff of 0.5 on the `asimd` build, which
/// lacks the accurate carry there (docs/internal/research/README.md, "Open"). Measured on GitHub's
/// arm64 runner on 2026-12-05 with the Devel Flatpak, every radix set of every length; 8K to 64K
/// pass whole and are not listed.
const ARMV8_RADIX_SETS: [(u32, &[&[u32]]); 5] = [
    (128, &[&[64, 32, 32], &[32, 8, 16, 16], &[16, 16, 16, 16]]),
    (
        256,
        &[
            &[256, 16, 32],
            &[64, 8, 16, 16],
            &[32, 16, 16, 16],
            &[16, 16, 16, 32],
            &[16, 32, 16, 16],
            &[16, 8, 8, 8, 16],
        ],
    ),
    (
        512,
        &[
            &[256, 32, 32],
            &[64, 16, 16, 16],
            &[32, 16, 16, 32],
            &[32, 32, 16, 16],
            &[32, 8, 8, 8, 16],
            &[16, 16, 32, 32],
            &[16, 32, 32, 16],
            &[16, 8, 8, 16, 16],
        ],
    ),
    (
        1024,
        &[
            &[256, 8, 16, 16],
            &[64, 16, 16, 32],
            &[64, 32, 16, 16],
            &[64, 8, 8, 8, 16],
            &[32, 16, 32, 32],
            &[32, 32, 32, 16],
            &[32, 8, 8, 16, 16],
            &[16, 32, 32, 32],
            &[16, 8, 16, 16, 16],
        ],
    ),
    (
        2048,
        &[
            &[256, 16, 16, 16],
            &[64, 16, 32, 32],
            &[64, 32, 32, 16],
            &[32, 32, 32, 32],
            &[32, 8, 16, 16, 16],
            &[16, 16, 16, 16, 16],
            &[16, 8, 8, 8, 8, 16],
        ],
    ),
];

/// The radix set the `turn`th Mlucas process of `build` runs at `kilo` K: none, so that Mlucas
/// tries every radix set of the length, except on `ARMv8` at a length where some halt by themselves
/// (`ARMV8_RADIX_SETS`): then one of those that pass, a different one for each turn, so that the
/// processes of a run cover them all.
#[must_use]
pub fn radix_set(build: MlucasBuild, kilo: u32, turn: usize) -> Option<&'static [u32]> {
    match build {
        MlucasBuild::Asimd => ARMV8_RADIX_SETS
            .iter()
            .find(|(length, _)| *length == kilo)
            .and_then(|(_, sets)| sets.get(turn % sets.len()).copied()),
        MlucasBuild::Sse2 | MlucasBuild::Avx2 | MlucasBuild::Avx512 => None,
    }
}

/// The lengths of a computation size, in the order a process goes through them.
#[must_use]
pub fn fft_lengths(size: ComputationSize) -> Vec<FftLength> {
    let kilos: Vec<u32> = match size {
        ComputationSize::All => SMALL.into_iter().chain(MEDIUM).chain(LARGE).collect(),
        ComputationSize::Small => SMALL.to_vec(),
        ComputationSize::Medium => MEDIUM.to_vec(),
        ComputationSize::Large => LARGE.to_vec(),
    };
    kilos.into_iter().map(FftLength::new).collect()
}

/// How the Mlucas processes of a plan run: which build, and the rotation of lengths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mlucas {
    /// The build.
    pub build: MlucasBuild,
    /// Its program.
    pub program: PathBuf,
    /// The lengths, in turn; each process runs one for [`Mlucas::slice`], then the next.
    pub lengths: Vec<FftLength>,
    /// How long a process runs one length.
    pub slice: Duration,
}

/// One turn of Core by Core: a core and the logical CPUs loaded on it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Turn {
    /// The core.
    pub core: CoreRef,
    /// The logical CPUs, one Mlucas process each: one thread of the core, or all of them.
    pub cpus: Vec<u32>,
}

/// The memory worker's part of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Memory {
    /// Its program.
    pub program: PathBuf,
    /// The memory to test, in whole MiB.
    pub size_bytes: u64,
    /// Whether the size asked for was more than this machine can give now, and was capped to the
    /// most it can (what is free less the headroom).
    pub capped: bool,
    /// Worker threads.
    pub threads: u32,
    /// The pattern tests, in order.
    pub patterns: Patterns,
}

/// What a plan runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// One Mlucas process on each of these CPUs, all at once: All Cores and Cooling.
    Mlucas {
        /// The build and its lengths.
        mlucas: Mlucas,
        /// The CPUs.
        cpus: Vec<u32>,
    },
    /// Core by Core: one turn after another.
    CoreByCore {
        /// The build and its lengths.
        mlucas: Mlucas,
        /// The turns of a round "In sequence"; [`Plan::round`] gives them in the chosen order.
        turns: Vec<Turn>,
        /// "Order".
        order: CoreOrder,
        /// The system's ranking of each turn's core, where it ranks them.
        ranks: Option<Vec<u32>>,
        /// "Time on Each Core".
        time_on_each_core: Duration,
    },
    /// OpenDCDiag on these CPUs.
    Diagnostic {
        /// Its program.
        program: PathBuf,
        /// The CPUs (`--cpuset`).
        cpus: Vec<u32>,
    },
    /// The memory worker.
    Memory(Memory),
    /// Mlucas on every chosen CPU next to the memory worker.
    ProcessorAndMemory {
        /// The build and its lengths.
        mlucas: Mlucas,
        /// The CPUs of the Mlucas processes.
        cpus: Vec<u32>,
        /// The memory worker.
        memory: Memory,
    },
}

/// How long a plan runs.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Span {
    /// A fixed time.
    Time(Duration),
    /// A number of rounds: of the cores, or of the memory worker.
    Rounds(u8),
    /// Until the user stops it.
    UntilStopped,
    /// Until the temperatures settle, at most `maximum`.
    Settle {
        /// The maximum time.
        maximum: Duration,
        /// The sensor that decides; a chosen sensor this machine lacks becomes Automatic.
        sensor: SettleSensor,
    },
}

/// A test planned for this machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The kind of test.
    pub kind: Kind,
    /// How long it runs.
    pub span: Span,
    /// What it runs.
    pub work: Work,
}

impl Plan {
    /// Plans `test` on the machine of `snapshot`, with the engines of `inventory`, on the CPUs of
    /// `mask` only.
    ///
    /// # Errors
    ///
    /// [`Unavailable`], with the reason the test cannot run here.
    pub fn new(
        test: &Test,
        snapshot: &Snapshot,
        inventory: &Inventory,
        mask: &CpuMask,
    ) -> Result<Self, Unavailable> {
        let topology = &snapshot.topology;
        if topology.cpus.is_empty() {
            return Err(Unavailable::TopologyUnknown);
        }
        let span = match test.length() {
            Length::Minutes(minutes) => Span::Time(minutes.duration()),
            Length::Rounds(rounds) => Span::Rounds(rounds.get()),
            Length::UntilStopped => Span::UntilStopped,
        };
        let (span, work) = match test.options() {
            Options::AllCores(processor) => {
                let mlucas = mlucas(
                    processor.size,
                    processor.instruction_set,
                    snapshot,
                    inventory,
                )?;
                let cpus = chosen_cpus(topology, &processor.cpus, mask)?;
                (span, Work::Mlucas { mlucas, cpus })
            }
            Options::CoreByCore {
                size,
                instruction_set,
                cores,
            } => (
                span,
                core_by_core(*size, *instruction_set, cores, snapshot, inventory, mask)?,
            ),
            Options::ProcessorDiagnostic { cpus } => {
                (span, diagnostic(cpus, snapshot, inventory, mask)?)
            }
            Options::Memory(options) => {
                let cores = allowed_cores(topology, mask);
                (
                    span,
                    Work::Memory(memory(options, snapshot, inventory, mask, cores, 0)?),
                )
            }
            Options::Cooling { maximum, settle } => {
                cooling(maximum.duration(), settle, snapshot, inventory, mask)?
            }
            Options::ProcessorAndMemory { processor, size } => {
                let mlucas = mlucas(
                    processor.size,
                    processor.instruction_set,
                    snapshot,
                    inventory,
                )?;
                let cpus = chosen_cpus(topology, &processor.cpus, mask)?;
                let options = MemoryOptions {
                    size: *size,
                    threads: None,
                    patterns: Patterns::default(),
                };
                let resident = MLUCAS_RESIDENT_LARGE.saturating_mul(cpus.len() as u64);
                let cores = allowed_cores(topology, mask);
                let memory = memory(&options, snapshot, inventory, mask, cores, resident)?;
                (
                    span,
                    Work::ProcessorAndMemory {
                        mlucas,
                        cpus,
                        memory,
                    },
                )
            }
        };
        Ok(Self {
            kind: test.kind(),
            span,
            work,
        })
    }

    /// The turns of Core by Core in round `round` (from 0), in the plan's order; "Random" shuffles
    /// them anew for every round from `seed` (rule 14). Empty for any other kind.
    #[must_use]
    pub fn round(&self, round: u64, seed: u64) -> Vec<Turn> {
        let Work::CoreByCore {
            turns,
            order,
            ranks,
            ..
        } = &self.work
        else {
            return Vec::new();
        };
        match order {
            CoreOrder::InSequence => turns.clone(),
            CoreOrder::Alternating => alternating(turns),
            CoreOrder::Random => shuffled(turns, seed, round),
            CoreOrder::PreferredFirst => {
                let mut ranked: Vec<(u32, &Turn)> = match ranks {
                    Some(ranks) => ranks.iter().copied().zip(turns).collect(),
                    None => turns.iter().map(|turn| (0, turn)).collect(),
                };
                // Stable: cores of equal rank keep their order in sequence.
                ranked.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
                ranked.into_iter().map(|(_, turn)| turn.clone()).collect()
            }
        }
    }
}

/// The program of `engine`, or why the test is unavailable.
fn installed(inventory: &Inventory, engine: Engine) -> Result<PathBuf, Unavailable> {
    if inventory.has(engine) {
        Ok(inventory.path(engine))
    } else {
        Err(Unavailable::EngineMissing(engine))
    }
}

fn diagnostic(
    cpus: &CpuChoice,
    snapshot: &Snapshot,
    inventory: &Inventory,
    mask: &CpuMask,
) -> Result<Work, Unavailable> {
    match &snapshot.features.diagnostic {
        DiagnosticSupport::Available => {}
        DiagnosticSupport::MissingFlags { missing } => {
            return Err(Unavailable::DiagnosticFlags {
                missing: missing.clone(),
            });
        }
        DiagnosticSupport::NotX86 => return Err(Unavailable::DiagnosticNotX86),
        DiagnosticSupport::Unknown => return Err(Unavailable::ProcessorUnknown),
    }
    Ok(Work::Diagnostic {
        program: installed(inventory, Engine::OpenDcDiag)?,
        cpus: chosen_cpus(&snapshot.topology, cpus, mask)?,
    })
}

/// Cooling: Small on every logical CPU, until the temperatures settle.
fn cooling(
    maximum: Duration,
    settle: &SettleSensor,
    snapshot: &Snapshot,
    inventory: &Inventory,
    mask: &CpuMask,
) -> Result<(Span, Work), Unavailable> {
    if processor_temperatures(&snapshot.sensors).is_empty() {
        return Err(Unavailable::NoTemperatureSensor);
    }
    let sensor = match settle {
        SettleSensor::Sensor(id) if !has_temperature(&snapshot.sensors, id) => {
            SettleSensor::Automatic
        }
        SettleSensor::Automatic | SettleSensor::Sensor(_) => settle.clone(),
    };
    let mlucas = mlucas(
        ComputationSize::Small,
        InstructionSet::Automatic,
        snapshot,
        inventory,
    )?;
    let cpus = chosen_cpus(&snapshot.topology, &CpuChoice::All, mask)?;
    Ok((
        Span::Settle { maximum, sensor },
        Work::Mlucas { mlucas, cpus },
    ))
}

/// The build of `set` on this processor. Automatic is the build `machine` chooses, capped at AVX2
/// (ui.md: "AVX2 if present").
fn mlucas_build(set: InstructionSet, snapshot: &Snapshot) -> Result<MlucasBuild, Unavailable> {
    let Some(cpu) = snapshot.features.cpu.value() else {
        return Err(Unavailable::ProcessorUnknown);
    };
    let x86_flags = match cpu {
        CpuInfo::X86_64(x86) => Some(&x86.flags),
        CpuInfo::Aarch64(_) => None,
    };
    let has = |flags: &[&str]| {
        x86_flags.is_some_and(|present| flags.iter().all(|flag| present.contains(*flag)))
    };
    match set {
        InstructionSet::Automatic => match snapshot.features.mlucas {
            Some(MlucasBuild::Avx512) => Ok(MlucasBuild::Avx2),
            Some(build @ (MlucasBuild::Avx2 | MlucasBuild::Sse2 | MlucasBuild::Asimd)) => Ok(build),
            None => Err(Unavailable::NoMlucasBuild),
        },
        InstructionSet::Sse2 if x86_flags.is_some() => Ok(MlucasBuild::Sse2),
        InstructionSet::Avx2 if has(&["avx2", "fma"]) => Ok(MlucasBuild::Avx2),
        InstructionSet::Avx512 if has(&["avx512f"]) => Ok(MlucasBuild::Avx512),
        InstructionSet::Sse2 | InstructionSet::Avx2 | InstructionSet::Avx512 => {
            Err(Unavailable::InstructionSetMissing(set))
        }
    }
}

fn mlucas(
    size: ComputationSize,
    set: InstructionSet,
    snapshot: &Snapshot,
    inventory: &Inventory,
) -> Result<Mlucas, Unavailable> {
    let build = mlucas_build(set, snapshot)?;
    Ok(Mlucas {
        build,
        program: installed(inventory, Engine::Mlucas(build))?,
        lengths: fft_lengths(size),
        slice: ROTATION_SLICE,
    })
}

/// The online CPUs that are chosen and in the mask, in ascending order.
fn chosen_cpus(
    topology: &Topology,
    choice: &CpuChoice,
    mask: &CpuMask,
) -> Result<Vec<u32>, Unavailable> {
    let cpus: Vec<u32> = topology
        .cpus
        .iter()
        .map(|cpu| cpu.id)
        .filter(|id| choice.contains(*id) && mask.contains(*id))
        .collect();
    if cpus.is_empty() {
        return Err(Unavailable::NoCpus);
    }
    Ok(cpus)
}

/// The cores in sequence: by package, by the group of cores that share the last-level cache, and
/// by core number.
#[must_use]
pub fn cores_in_sequence(topology: &Topology) -> Vec<Core> {
    let groups = topology.cache_groups();
    let group_of = |core: &Core| {
        core.cpus
            .iter()
            .next()
            .and_then(|first| groups.iter().position(|group| group.contains(first)))
            .unwrap_or(usize::MAX)
    };
    let mut cores = topology.cores();
    cores.sort_by_key(|core| (core.package, group_of(core), core.id));
    cores
}

/// The number of cores with at least one CPU in the mask: the default threads of the memory test.
fn allowed_cores(topology: &Topology, mask: &CpuMask) -> u32 {
    let count = topology
        .cores()
        .iter()
        .filter(|core| core.cpus.iter().any(|cpu| mask.contains(cpu)))
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

fn core_by_core(
    size: ComputationSize,
    set: InstructionSet,
    options: &CoreByCoreOptions,
    snapshot: &Snapshot,
    inventory: &Inventory,
    mask: &CpuMask,
) -> Result<Work, Unavailable> {
    let mlucas = mlucas(size, set, snapshot, inventory)?;
    let topology = &snapshot.topology;
    let mut turns = Vec::new();
    let mut ranks = Vec::new();
    for core in cores_in_sequence(topology) {
        let reference = CoreRef {
            package: core.package,
            core: core.id,
        };
        if options.skip.contains(&reference) {
            continue;
        }
        let allowed: Vec<u32> = core.cpus.iter().filter(|cpu| mask.contains(*cpu)).collect();
        let cpus = match options.threads {
            CoreThreads::One => allowed.first().copied().into_iter().collect(),
            CoreThreads::Both => allowed,
        };
        if cpus.is_empty() {
            continue;
        }
        ranks.push(core_rank(topology, &core));
        turns.push(Turn {
            core: reference,
            cpus,
        });
    }
    if turns.is_empty() {
        return Err(Unavailable::NoCpus);
    }
    Ok(Work::CoreByCore {
        mlucas,
        turns,
        order: options.order,
        ranks: topology.preference.is_some().then_some(ranks),
        time_on_each_core: options.time_on_each_core.duration(),
    })
}

/// "Alternating, distant cores": the list cut in two halves, the first the larger for an odd
/// count, taken from in turn.
fn alternating(turns: &[Turn]) -> Vec<Turn> {
    let (first, second) = turns.split_at(turns.len().div_ceil(2));
    let mut order = Vec::with_capacity(turns.len());
    for (index, turn) in first.iter().enumerate() {
        order.push(turn.clone());
        if let Some(other) = second.get(index) {
            order.push(other.clone());
        }
    }
    order
}

/// A shuffle of `turns`, the same for the same seed and round (Fisher-Yates over `SplitMix64`).
fn shuffled(turns: &[Turn], seed: u64, round: u64) -> Vec<Turn> {
    let mut state = seed ^ round.wrapping_mul(0xA076_1D64_78BD_642F);
    let mut next = move || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = state;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    };
    let mut order = turns.to_vec();
    for last in (1..order.len()).rev() {
        let bound = u64::try_from(last).unwrap_or(u64::MAX) + 1;
        let pick = usize::try_from(next() % bound).unwrap_or(0);
        order.swap(last, pick);
    }
    order
}

/// The headroom the memory worker always leaves: `min(1 GiB, MemTotal / 4)` (architecture.md,
/// "Size, filling and back-off"; ramtest/src/safety.rs).
#[must_use]
pub fn headroom(total: u64) -> u64 {
    GIB.min(total / 4)
}

/// The reserve of the default size: a tenth of `MemTotal`, at least the headroom.
#[must_use]
pub fn reserve(total: u64) -> u64 {
    (total / 10).max(headroom(total))
}

/// The memory test's default size and the most it may take, for `info`, after `other` bytes
/// that other processes of the plan will hold; `None` without `MemAvailable`.
#[must_use]
pub fn memory_sizes(info: &MemInfo, other: u64) -> Option<(u64, u64)> {
    let available = info.available_bytes?.saturating_sub(other);
    let maximum = available.saturating_sub(headroom(info.total_bytes));
    let default = available.saturating_sub(reserve(info.total_bytes));
    Some((default, maximum))
}

fn memory(
    options: &MemoryOptions,
    snapshot: &Snapshot,
    inventory: &Inventory,
    mask: &CpuMask,
    cores: u32,
    other: u64,
) -> Result<Memory, Unavailable> {
    let program = installed(inventory, Engine::Ramtest)?;
    let (default, maximum) = snapshot
        .memory
        .info
        .value()
        .and_then(|info| memory_sizes(info, other))
        .ok_or(Unavailable::MemoryUnknown)?;
    let asked = options.size.map_or(default, MemorySize::bytes);
    let size = asked.min(maximum) / (1 << 20) * (1 << 20);
    if size < MEMORY_MINIMUM {
        return Err(Unavailable::LittleMemory);
    }
    let online_allowed = snapshot
        .topology
        .cpus
        .iter()
        .filter(|cpu| mask.contains(cpu.id))
        .count();
    let cpus = u32::try_from(online_allowed).unwrap_or(u32::MAX);
    let threads = options
        .threads
        .map_or(cores, |threads| threads.get().min(cpus))
        .max(1);
    Ok(Memory {
        program,
        size_bytes: size,
        capped: asked > maximum,
        threads,
        patterns: options.patterns.clone(),
    })
}

/// The processor's temperature sensors: the temperature channels of
/// [`PROCESSOR_TEMPERATURE_DRIVERS`] that report a value.
#[must_use]
pub fn processor_temperatures(sensors: &Sensors) -> Vec<SensorId> {
    let Some(devices) = sensors.devices.value() else {
        return Vec::new();
    };
    devices
        .iter()
        .filter(|device| {
            device
                .driver
                .value()
                .is_some_and(|driver| PROCESSOR_TEMPERATURE_DRIVERS.contains(&driver.as_str()))
        })
        .filter_map(|device| device.channels.value())
        .flatten()
        .filter(|channel| {
            channel.kind == ChannelKind::Temperature && channel.value.value().is_some()
        })
        .filter_map(|channel| channel.id.clone())
        .collect()
}

/// Whether `id` is a temperature channel of this machine that reports a value.
fn has_temperature(sensors: &Sensors, id: &SensorId) -> bool {
    sensors.by_id().get(id).is_some_and(|channels: &Vec<_>| {
        channels.iter().any(|channel| {
            channel.kind == ChannelKind::Temperature && channel.value.value().is_some()
        })
    })
}

impl fmt::Display for Span {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Time(time) => write!(formatter, "for {} s", time.as_secs()),
            Self::Rounds(rounds) => write!(formatter, "for {rounds} rounds"),
            Self::UntilStopped => formatter.write_str("until stopped"),
            Self::Settle { maximum, .. } => {
                write!(formatter, "until settled, at most {} s", maximum.as_secs())
            }
        }
    }
}

/// A core's rank in the system's preference: the highest of its CPUs; 0 where there is none.
fn core_rank(topology: &Topology, core: &Core) -> u32 {
    topology.preference.as_ref().map_or(0, |preference| {
        core.cpus
            .iter()
            .filter_map(|cpu| preference.get(&cpu).copied())
            .max()
            .unwrap_or(0)
    })
}

/// The ranking of the cores where the system has one, by core: for the order "Preferred cores
/// first" and its description.
#[must_use]
pub fn core_ranks(topology: &Topology) -> Option<BTreeMap<CoreRef, u32>> {
    topology.preference.as_ref()?;
    Some(
        topology
            .cores()
            .iter()
            .map(|core| {
                (
                    CoreRef {
                        package: core.package,
                        core: core.id,
                    },
                    core_rank(topology, core),
                )
            })
            .collect(),
    )
}
