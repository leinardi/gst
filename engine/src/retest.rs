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

//! "Retest Affected Cores…" (docs/architecture.md, "Retesting the affected cores"): the one rule
//! the window and `cautes run core-by-core --retest` share for what a retest of a past run tests,
//! with which workload, and whether the run's record belongs to this machine at all.
//!
//! A record names its cores as `(package, core)`, which another machine has too, so a retest asks
//! first whether the record is this machine's: by the app-specific ID kept in the record's
//! `private.json`, and for a record from before it was kept by the processor model and the logical
//! CPUs of every affected core.

use std::{collections::BTreeSet, fs::File, io::Read as _, path::Path};

use hmac::{Hmac, KeyInit, Mac as _};
use machine::{
    Reading, Snapshot,
    features::CpuInfo,
    topology::{Core, Topology},
};
use sha2::Sha256;

use crate::{
    inventory::CpuMask,
    record::{Definition, RunInfo},
    state::RunState,
    test::{
        ComputationSize, CoreByCoreOptions, CoreOrder, CoreRef, InstructionSet, Kind, Options,
        Processor, Test,
    },
};

/// Where the machine's ID is read: readable inside the Flatpak too.
pub const MACHINE_ID: &str = "/etc/machine-id";

/// The key of the app-specific ID: Cautes's application ID, the same for every profile.
const APP_ID: &[u8] = b"com.leinardi.Cautes";

/// The most of `/etc/machine-id` that is read.
const MAX_MACHINE_ID: u64 = 64;

/// The digits of the ID's text.
const HEX: &[u8; 16] = b"0123456789abcdef";

/// This machine's app-specific ID, read from `path` (`/etc/machine-id`, [`MACHINE_ID`]); none
/// when it cannot be read or is not 32 hexadecimal digits. Blocks on file I/O.
#[must_use]
pub fn machine_id(path: &Path) -> Option<String> {
    // The file holds 32 digits and a newline; more is not a machine ID.
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_MACHINE_ID)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = std::str::from_utf8(&bytes).ok()?.trim();
    if text.len() != 32 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut raw = [0_u8; 16];
    for (index, byte) in raw.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(app_specific(&raw))
}

/// The app-specific ID of the machine whose ID is `raw`, after the scheme of systemd's
/// `sd_id128_get_machine_app_specific`: the first 16 bytes of HMAC-SHA256 keyed with the machine
/// ID over the text of the application's ID (systemd takes a 128-bit one, so the values differ),
/// marked as a version 4 UUID, in 32 hexadecimal digits. The machine ID itself cannot be read
/// back from it, and another application gets another ID.
#[must_use]
pub fn app_specific(raw: &[u8; 16]) -> String {
    // A key shorter than SHA-256's block is padded with zeros to it (RFC 2104).
    let mut key = [0_u8; 64];
    key[..raw.len()].copy_from_slice(raw);
    let mut mac = <Hmac<Sha256> as KeyInit>::new(&key.into());
    mac.update(APP_ID);
    let digest = mac.finalize().into_bytes();
    let mut id = [0_u8; 16];
    id.copy_from_slice(&digest[..16]);
    id[6] = (id[6] & 0x0F) | 0x40;
    id[8] = (id[8] & 0x3F) | 0x80;
    let mut text = String::with_capacity(32);
    for byte in id {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0x0F)]));
    }
    text
}

/// How a record was found to be this machine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// By the machine's ID, and every affected core has the logical CPUs it had.
    Machine,
    /// A record from before the ID was kept: by the processor model and the logical CPUs of every
    /// affected core. The setup page says that the cores are matched by number.
    ByNumber,
}

/// Why a record cannot be retested here.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The run has no affected core.
    #[error("the run has no affected core")]
    NothingAffected,
    /// The record does not tell the machine's cores.
    #[error("the record does not tell the machine's cores")]
    NoSetup,
    /// The record is another machine's, or this machine's ID cannot be read.
    #[error("the run was recorded on another machine")]
    OtherMachine,
    /// The processor is another model.
    #[error("the run was recorded on another processor")]
    OtherProcessor,
    /// An affected core is not here, or has other logical CPUs now.
    #[error("core {} of package {} is not what it was", .0.core, .0.package)]
    TopologyChanged(CoreRef),
    /// The record's cores cannot be told apart: a logical CPU without its package or core.
    #[error("the record's cores cannot be told apart")]
    Ambiguous,
}

/// What a retest is asked about a record.
#[derive(Clone, Copy, Debug)]
pub struct Recorded<'record> {
    /// The record's snapshot, as `run.json` keeps it.
    pub snapshot: &'record serde_json::Value,
    /// The ID its `private.json` keeps.
    pub machine: Option<&'record str>,
    /// Its affected cores ([`crate::state::RunState::affected_cores`]).
    pub affected: &'record BTreeSet<CoreRef>,
}

/// This machine, as a retest compares it with a record.
#[derive(Clone, Copy, Debug)]
pub struct Here<'here> {
    /// Its snapshot.
    pub snapshot: &'here Snapshot,
    /// Its ID ([`machine_id`]).
    pub machine: Option<&'here str>,
}

/// Whether `record` can be retested `here`. Both IDs known: only when they are equal and every
/// affected core has the same logical CPUs (a processor swapped under the same installation is
/// refused). A record without an ID: when the processor model and the logical CPUs of every
/// affected core match. Anything else is refused: another ID, an ID here unknown, a mapping that
/// cannot be told, a record without the machine's cores.
///
/// # Errors
///
/// The [`Refusal`].
pub fn applies(record: &Recorded<'_>, here: &Here<'_>) -> Result<Match, Refusal> {
    if record.affected.is_empty() {
        return Err(Refusal::NothingAffected);
    }
    let then: Topology = record
        .snapshot
        .get("topology")
        .and_then(|topology| serde_json::from_value(topology.clone()).ok())
        .ok_or(Refusal::NoSetup)?;
    let found = match (record.machine, here.machine) {
        (Some(recorded), Some(current)) if recorded == current => Match::Machine,
        (Some(_), _) => return Err(Refusal::OtherMachine),
        (None, _) => {
            let model_then = record
                .snapshot
                .get("features")
                .and_then(|features| features.get("cpu"))
                .and_then(|cpu| serde_json::from_value::<Reading<CpuInfo>>(cpu.clone()).ok())
                .and_then(|cpu| model(&cpu));
            match (model_then, model(&here.snapshot.features.cpu)) {
                (Some(then), Some(now)) if then == now => Match::ByNumber,
                _ => return Err(Refusal::OtherProcessor),
            }
        }
    };
    if then
        .cpus
        .iter()
        .any(|cpu| cpu.package.value().is_none() || cpu.core.value().is_none())
    {
        return Err(Refusal::Ambiguous);
    }
    let cores_then = then.cores();
    let cores_now = here.snapshot.topology.cores();
    for core in record.affected {
        let then = find(&cores_then, *core).ok_or(Refusal::Ambiguous)?;
        if find(&cores_now, *core).is_none_or(|now| now.cpus != then.cpus) {
            return Err(Refusal::TopologyChanged(*core));
        }
    }
    Ok(found)
}

/// A retest made ready: the test before its cores to skip, the cores it tests, and how the
/// record was found to be this machine's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retest {
    /// The Core by Core test ([`workload`]), its cores to skip still empty.
    pub test: Test,
    /// The affected cores, which the retest tests.
    pub targets: BTreeSet<CoreRef>,
    /// How the record was matched.
    pub matched: Match,
}

/// The retest of the run whose `run.json` is `info`, replayed to `state`, whose `private.json`
/// keeps the ID `machine`, on the machine `here`: what the window's button and
/// `cautes run core-by-core --retest` both start from.
///
/// # Errors
///
/// The [`Refusal`] of [`applies`].
pub fn prepare(
    info: &RunInfo,
    state: &RunState,
    machine: Option<&str>,
    here: &Here<'_>,
) -> Result<Retest, Refusal> {
    let affected = state.affected_cores();
    let matched = applies(
        &Recorded {
            snapshot: &info.snapshot,
            machine,
            affected,
        },
        here,
    )?;
    Ok(Retest {
        test: workload(info.definition.as_ref(), state.affected_step()),
        targets: affected.clone(),
        matched,
    })
}

/// The test of a retest with its cores to skip, computed at the start ([`skip_for`]).
///
/// # Errors
///
/// As [`skip_for`].
pub fn with_skip(
    test: &Test,
    targets: &BTreeSet<CoreRef>,
    topology: &Topology,
    mask: &CpuMask,
) -> Result<Test, Refusal> {
    let skip = skip_for(targets, topology, mask)?;
    let Options::CoreByCore {
        size,
        instruction_set,
        cores,
    } = test.options()
    else {
        return Ok(test.clone());
    };
    let options = Options::CoreByCore {
        size: *size,
        instruction_set: *instruction_set,
        cores: CoreByCoreOptions {
            skip,
            ..cores.clone()
        },
    };
    Ok(test.with_options(options).unwrap_or_else(|_| test.clone()))
}

/// What names a processor model: the model name on x86-64, the implementer, part and variant on
/// aarch64.
fn model(cpu: &Reading<CpuInfo>) -> Option<String> {
    match cpu.value()? {
        CpuInfo::X86_64(x86) => Some(x86.name.clone()).filter(|name| !name.is_empty()),
        CpuInfo::Aarch64(arm) => Some(format!(
            "{:#x}:{:#x}:{:?}",
            arm.implementer, arm.part, arm.variant
        )),
    }
}

fn find(cores: &[Core], core: CoreRef) -> Option<&Core> {
    cores
        .iter()
        .find(|found| found.package == core.package && found.id == core.core)
}

/// The Core by Core test a retest of a run starts, before its cores to skip. It copies the step
/// during which the first affected core was found, `step` of `definition`: a Core by Core step
/// whole; for another kind, the first Core by Core step of the run, or Core by Core's defaults
/// when it had none, with the computation size and the instruction set of the step where the core
/// was found when that step had them (All Cores, Processor and Memory). Of the group "Core by
/// Core" it keeps the time on each core, the threads (and the load pattern); the order becomes "In
/// sequence" and the length one round.
#[must_use]
pub fn workload(definition: Option<&Definition>, step: Option<usize>) -> Test {
    let tests = definition.map_or(&[][..], |definition| definition.tests.as_slice());
    let core_by_core = |options: &Options| match options {
        Options::CoreByCore {
            size,
            instruction_set,
            cores,
        } => Some((*size, *instruction_set, cores.clone())),
        Options::AllCores(_)
        | Options::ProcessorDiagnostic { .. }
        | Options::Memory(_)
        | Options::Cooling { .. }
        | Options::ProcessorAndMemory { .. } => None,
    };
    let first = tests
        .iter()
        .find_map(|test| core_by_core(test.options()))
        .unwrap_or((
            ComputationSize::default(),
            InstructionSet::default(),
            CoreByCoreOptions::default(),
        ));
    let found = step.and_then(|step| tests.get(step)).map(Test::options);
    let (size, instruction_set, cores) = match found {
        Some(options @ Options::CoreByCore { .. }) => core_by_core(options).unwrap_or(first),
        Some(
            Options::AllCores(Processor {
                size,
                instruction_set,
                ..
            })
            | Options::ProcessorAndMemory {
                processor:
                    Processor {
                        size,
                        instruction_set,
                        ..
                    },
                ..
            },
        ) => (*size, *instruction_set, first.2),
        Some(
            Options::ProcessorDiagnostic { .. } | Options::Memory(_) | Options::Cooling { .. },
        )
        | None => first,
    };
    let options = Options::CoreByCore {
        size,
        instruction_set,
        cores: CoreByCoreOptions {
            order: CoreOrder::InSequence,
            skip: BTreeSet::new(),
            ..cores
        },
    };
    // Core by Core's default length is one round; its options are of its own kind.
    let one_round = Test::default_for(Kind::CoreByCore);
    one_round.with_options(options).unwrap_or(one_round)
}

/// The cores to skip for a retest of `targets` on a machine of `topology` whose CPUs Cautes may use
/// are `mask`: every core of the machine but the targets, computed at the start so that a core
/// that came online since is skipped, not tested.
///
/// # Errors
///
/// [`Refusal::TopologyChanged`] for a target that is not here or has no CPU in `mask`.
pub fn skip_for(
    targets: &BTreeSet<CoreRef>,
    topology: &Topology,
    mask: &CpuMask,
) -> Result<BTreeSet<CoreRef>, Refusal> {
    let cores = topology.cores();
    for target in targets {
        let usable = find(&cores, *target)
            .is_some_and(|core| core.cpus.iter().any(|cpu| mask.contains(cpu)));
        if !usable {
            return Err(Refusal::TopologyChanged(*target));
        }
    }
    Ok(cores
        .iter()
        .map(|core| CoreRef {
            package: core.package,
            core: core.id,
        })
        .filter(|core| !targets.contains(core))
        .collect())
}
