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

//! What the processor is and can do: `/proc/cpuinfo` and the kernel's mitigations, and the
//! choices that follow from them (the Mlucas build, whether the diagnostic can run).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    reading::{Reading, Reason},
    root::{Bound, Root},
};

const CPUINFO: &str = "/proc/cpuinfo";
const VULNERABILITIES: &str = "/sys/devices/system/cpu/vulnerabilities";
/// The flags OpenDCDiag needs.
const DIAGNOSTIC_FLAGS: [&str; 3] = ["avx2", "bmi2", "fma"];

/// What the processor is and can do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Features {
    /// The processor as `/proc/cpuinfo` describes it.
    pub cpu: Reading<CpuInfo>,
    /// The state of each mitigation (`cpu/vulnerabilities`), by name.
    pub vulnerabilities: Reading<BTreeMap<String, Reading<String>>>,
    /// The Mlucas build for this processor; `None` when there is none or the processor is unknown.
    pub mlucas: Option<MlucasBuild>,
    /// Whether the processor diagnostic (OpenDCDiag) can run.
    pub diagnostic: Diagnostic,
}

/// The processor as `/proc/cpuinfo` describes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuInfo {
    /// An x86-64 processor.
    X86_64(X86Cpu),
    /// An aarch64 processor.
    Aarch64(ArmCpu),
}

/// An x86-64 processor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct X86Cpu {
    /// `vendor_id`: `AuthenticAMD`, `GenuineIntel`.
    pub vendor: String,
    /// The model name.
    pub name: String,
    /// `cpu family`.
    pub family: u32,
    /// `model`.
    pub model: u32,
    /// `stepping`.
    pub stepping: Option<u32>,
    /// `microcode`, as the kernel writes it.
    pub microcode: Option<String>,
    /// The flags every logical CPU has.
    pub flags: BTreeSet<String>,
    /// The same flags in the kernel's order, as the first CPU lists them. Not serialised: the
    /// published snapshots of the captures are kept byte for byte as captured.
    #[serde(skip)]
    pub flags_in_order: Vec<String>,
}

/// An aarch64 processor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmCpu {
    /// `CPU implementer`: `0x41` is Arm.
    pub implementer: u32,
    /// `CPU part` of the first logical CPU.
    pub part: u32,
    /// `CPU variant`.
    pub variant: Option<u32>,
    /// `CPU revision`.
    pub revision: Option<u32>,
    /// The `Features` every logical CPU has.
    pub features: BTreeSet<String>,
}

/// A build of Mlucas, by the instructions it uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MlucasBuild {
    /// x86-64 with `avx512f`.
    Avx512,
    /// x86-64 with `avx2` and `fma`.
    Avx2,
    /// Any x86-64.
    Sse2,
    /// aarch64 with `asimd`.
    Asimd,
}

/// Whether the processor diagnostic can run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Diagnostic {
    /// It can.
    Available,
    /// An x86-64 processor without the flags it needs, named.
    MissingFlags {
        /// The flags missing, sorted.
        missing: Vec<String>,
    },
    /// It runs on x86-64 only.
    NotX86,
    /// The processor is unknown: `/proc/cpuinfo` gave no value.
    Unknown,
}

impl Features {
    /// Reads the features through `root`; `/proc/cpuinfo` is bounded per possible CPU.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        let bound = root.per_cpu_bound(Bound::bytes(0), Bound::CPUINFO_PER_CPU);
        let cpu = match root.read_text(CPUINFO, bound) {
            Ok(text) => {
                parse_cpuinfo(&text).map_or(Reading::NoValue(Reason::Malformed), Reading::Value)
            }
            Err(failure) => Reading::NoValue(failure.into()),
        };
        let mlucas = cpu.value().and_then(mlucas_build);
        let diagnostic = cpu.value().map_or(Diagnostic::Unknown, diagnostic);
        Self {
            cpu,
            vulnerabilities: read_vulnerabilities(root),
            mlucas,
            diagnostic,
        }
    }
}

fn read_vulnerabilities(root: &Root) -> Reading<BTreeMap<String, Reading<String>>> {
    let names = match root.read_dir(VULNERABILITIES) {
        Ok(names) => names,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let states = names
        .into_iter()
        .map(|name| {
            let state = root
                .read_text(&format!("{VULNERABILITIES}/{name}"), Bound::ATTRIBUTE)
                .map(|text| text.trim().to_owned());
            (name, Reading::from(state))
        })
        .collect();
    Reading::Value(states)
}

/// The blocks of `/proc/cpuinfo`, each a map of its `key: value` lines.
fn blocks(text: &str) -> Vec<BTreeMap<&str, &str>> {
    text.split("\n\n")
        .map(|block| {
            block
                .lines()
                .filter_map(|line| line.split_once(':'))
                .map(|(key, value)| (key.trim(), value.trim()))
                .collect::<BTreeMap<_, _>>()
        })
        .filter(|block| !block.is_empty())
        .collect()
}

/// A number as `cpuinfo` writes it: decimal, or hexadecimal with `0x`.
fn number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The words of `key` that every block having it has.
fn common_words(blocks: &[BTreeMap<&str, &str>], key: &str) -> BTreeSet<String> {
    let mut lists = blocks.iter().filter_map(|block| block.get(key));
    let Some(first) = lists.next() else {
        return BTreeSet::new();
    };
    let mut common: BTreeSet<&str> = first.split_whitespace().collect();
    for list in lists {
        let words: BTreeSet<&str> = list.split_whitespace().collect();
        common.retain(|word| words.contains(word));
    }
    common.into_iter().map(str::to_owned).collect()
}

/// The words of `common` in the order `list` gives them.
fn in_order(list: Option<&&str>, common: &BTreeSet<String>) -> Vec<String> {
    list.map_or_else(Vec::new, |list| {
        list.split_whitespace()
            .filter(|word| common.contains(*word))
            .map(str::to_owned)
            .collect()
    })
}

/// The processor described by `text`, the whole of `/proc/cpuinfo`; `None` when it describes
/// neither an x86-64 nor an aarch64 processor in the expected form.
#[must_use]
pub fn parse_cpuinfo(text: &str) -> Option<CpuInfo> {
    let blocks = blocks(text);
    if let Some(first) = blocks.iter().find(|block| block.contains_key("vendor_id")) {
        return Some(CpuInfo::X86_64(X86Cpu {
            vendor: (*first.get("vendor_id")?).to_owned(),
            name: first
                .get("model name")
                .map_or_else(String::new, |name| (*name).to_owned()),
            family: number(first.get("cpu family")?)?,
            model: number(first.get("model")?)?,
            stepping: first.get("stepping").and_then(|value| number(value)),
            microcode: first.get("microcode").map(|value| (*value).to_owned()),
            flags_in_order: in_order(first.get("flags"), &common_words(&blocks, "flags")),
            flags: common_words(&blocks, "flags"),
        }));
    }
    let first = blocks
        .iter()
        .find(|block| block.contains_key("CPU implementer"))?;
    Some(CpuInfo::Aarch64(ArmCpu {
        implementer: number(first.get("CPU implementer")?)?,
        part: number(first.get("CPU part")?)?,
        variant: first.get("CPU variant").and_then(|value| number(value)),
        revision: first.get("CPU revision").and_then(|value| number(value)),
        features: common_words(&blocks, "Features"),
    }))
}

/// The Mlucas build for `cpu`: the widest vectors it has.
#[must_use]
pub fn mlucas_build(cpu: &CpuInfo) -> Option<MlucasBuild> {
    match cpu {
        CpuInfo::X86_64(x86) => Some(if x86.flags.contains("avx512f") {
            MlucasBuild::Avx512
        } else if x86.flags.contains("avx2") && x86.flags.contains("fma") {
            MlucasBuild::Avx2
        } else {
            MlucasBuild::Sse2
        }),
        CpuInfo::Aarch64(arm) => arm.features.contains("asimd").then_some(MlucasBuild::Asimd),
    }
}

/// Whether the diagnostic can run on `cpu`: x86-64 with AVX2, FMA and BMI2.
#[must_use]
pub fn diagnostic(cpu: &CpuInfo) -> Diagnostic {
    match cpu {
        CpuInfo::X86_64(x86) => {
            let missing: Vec<String> = DIAGNOSTIC_FLAGS
                .iter()
                .filter(|flag| !x86.flags.contains(**flag))
                .map(|flag| (*flag).to_owned())
                .collect();
            if missing.is_empty() {
                Diagnostic::Available
            } else {
                Diagnostic::MissingFlags { missing }
            }
        }
        CpuInfo::Aarch64(_) => Diagnostic::NotX86,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x86(flags: &str) -> CpuInfo {
        parse_cpuinfo(&format!(
            "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 85\n\
             model name\t: Test CPU\nflags\t\t: {flags}\n"
        ))
        .unwrap()
    }

    #[test]
    fn the_flags_keep_the_kernel_s_order_and_only_the_common_ones() {
        let info = parse_cpuinfo(
            "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 85\n\
             flags\t\t: fpu sse2 hypervisor avx2 fma\n\n\
             processor\t: 1\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 85\n\
             flags\t\t: avx2 fma fpu sse2\n",
        );
        let Some(CpuInfo::X86_64(cpu)) = info else {
            panic!("an x86-64 processor: {info:?}");
        };
        assert_eq!(cpu.flags_in_order, ["fpu", "sse2", "avx2", "fma"]);
        assert!(!cpu.flags.contains("hypervisor"));
    }

    #[test]
    fn chooses_the_mlucas_build() {
        assert_eq!(
            mlucas_build(&x86("fpu sse2 avx2 fma avx512f")),
            Some(MlucasBuild::Avx512)
        );
        assert_eq!(
            mlucas_build(&x86("fpu sse2 avx2 fma")),
            Some(MlucasBuild::Avx2)
        );
        assert_eq!(mlucas_build(&x86("fpu sse2 avx2")), Some(MlucasBuild::Sse2));
        assert_eq!(mlucas_build(&x86("fpu sse2")), Some(MlucasBuild::Sse2));
    }

    #[test]
    fn names_the_flags_the_diagnostic_misses() {
        assert_eq!(diagnostic(&x86("avx2 fma bmi2")), Diagnostic::Available);
        assert_eq!(
            diagnostic(&x86("sse2 fma")),
            Diagnostic::MissingFlags {
                missing: vec!["avx2".to_owned(), "bmi2".to_owned()]
            }
        );
    }

    #[test]
    fn keeps_only_the_flags_every_cpu_has() {
        let text = "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 186\n\
                    flags\t\t: fpu avx2 fma bmi2 avx_vnni\n\n\
                    processor\t: 1\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 186\n\
                    flags\t\t: fpu avx2 fma bmi2\n\n";
        let Some(CpuInfo::X86_64(cpu)) = parse_cpuinfo(text) else {
            panic!("not x86-64");
        };
        assert_eq!(
            cpu.flags,
            ["avx2", "bmi2", "fma", "fpu"].map(str::to_owned).into()
        );
    }

    #[test]
    fn rejects_what_is_neither_x86_nor_arm() {
        assert_eq!(parse_cpuinfo(""), None);
        assert_eq!(parse_cpuinfo("processor\t: 0\nisa\t\t: rv64imafdc\n"), None);
        assert_eq!(
            parse_cpuinfo("vendor_id\t: GenuineIntel\ncpu family\t: six\nmodel\t: 1\n"),
            None
        );
    }
}
