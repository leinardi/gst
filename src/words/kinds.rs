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

//! The six tests in words: titles, summaries, descriptions, engine lines, and why a test cannot
//! run here (ui.md, "The six tests").

use engine::{
    inventory::Engine,
    plan::Unavailable,
    test::{InstructionSet, Kind},
};

use machine::features::MlucasBuild;

use crate::i18n::gettext_f;

/// The test's title: "All Cores".
pub(crate) fn title(kind: Kind) -> String {
    match kind {
        Kind::AllCores => gettextrs::gettext("All Cores"),
        Kind::CoreByCore => gettextrs::gettext("Core by Core"),
        Kind::ProcessorDiagnostic => gettextrs::gettext("Processor Diagnostic"),
        Kind::Memory => gettextrs::gettext("Memory"),
        Kind::Cooling => gettextrs::gettext("Cooling"),
        Kind::ProcessorAndMemory => gettextrs::gettext("Processor and Memory"),
    }
}

/// The test's summary, the subtitle of its row in the Test view.
pub(crate) fn summary(kind: Kind) -> String {
    match kind {
        Kind::AllCores => gettextrs::gettext(
            "Every logical CPU at once: the most load and heat. A result per logical CPU.",
        ),
        Kind::CoreByCore => gettextrs::gettext(
            "One core at a time, at its highest clock and voltage, where many undervolts fail.",
        ),
        Kind::ProcessorDiagnostic => gettextrs::gettext(
            "Many small tests of instruction groups: less heat, the most detailed error reports.",
        ),
        Kind::Memory => gettextrs::gettext(
            "Writes patterns over most of the free memory and reads them back, in rounds.",
        ),
        Kind::Cooling => gettextrs::gettext(
            "Full load until the temperatures settle. Tells which limit holds the processor back.",
        ),
        Kind::ProcessorAndMemory => gettextrs::gettext(
            "Large computations next to the memory test, for a machine that fails only when everything is hot.",
        ),
    }
}

/// The test's longer description, on its setup page.
pub(crate) fn description(kind: Kind) -> String {
    match kind {
        Kind::AllCores => gettextrs::gettext(
            "One verifying worker runs on every logical CPU at the same time. Each computes something whose answer is known; a wrong answer, a crash or a hang is an error, named by the CPU it ran on.",
        ),
        Kind::CoreByCore => gettextrs::gettext(
            "Loads one physical core at a time and steps through the cores. A core that works alone runs at its highest clock and voltage, which is where many undervolted processors fail.",
        ),
        Kind::ProcessorDiagnostic => gettextrs::gettext(
            "A battery of many small tests, each for a group of instructions. Less heat than the other tests, and the most detailed error reports: the failing test, the expected and the actual value.",
        ),
        Kind::Memory => gettextrs::gettext(
            "Eight pattern tests over most of the free memory, in rounds. An error reports the address and the bits that differed. The test cannot tell which module holds that address.",
        ),
        Kind::Cooling => gettextrs::gettext(
            "The hottest load on every logical CPU until the slowest temperature stops rising. Under full load a processor reaches one of three limits within seconds, so the result names the limit and what the processor sustained there, not a maximum temperature. It also checks its computations.",
        ),
        Kind::ProcessorAndMemory => gettextrs::gettext(
            "The processor test with large computations, next to the memory test. For a machine that fails only when everything is hot.",
        ),
    }
}

/// The versions the engine line names, as the build installed them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EngineVersions {
    /// Mlucas's release: "21.0.2".
    pub(crate) mlucas: String,
    /// The Mlucas commit built: "e89657d".
    pub(crate) mlucas_snapshot: String,
    /// The OpenDCDiag commit built: "2fb0a49".
    pub(crate) opendcdiag_snapshot: String,
    /// The memory worker's version: "1.0.0".
    pub(crate) memory: String,
}

/// The Mlucas release the pinned development snapshot follows.
const MLUCAS_VERSION: &str = "21.0.2";
/// The Mlucas commit `build-aux/modules/mlucas.json` builds.
const MLUCAS_COMMIT: &str = "e89657d68159c745c388d6f66ebb3b63f6ba449b";
/// The OpenDCDiag commit `build-aux/modules/opendcdiag.json` builds.
const OPENDCDIAG_COMMIT: &str = "2fb0a499cd29e642394fdb41dec42029314c69d8";

/// The versions of the engines this build of Cautes brings; the memory engine is Cautes's own, of
/// `version`.
pub(crate) fn built_versions(version: &str) -> EngineVersions {
    EngineVersions {
        mlucas: MLUCAS_VERSION.to_owned(),
        mlucas_snapshot: MLUCAS_COMMIT[..7].to_owned(),
        opendcdiag_snapshot: OPENDCDIAG_COMMIT[..7].to_owned(),
        memory: version.to_owned(),
    }
}

/// The versions a run's record keeps (`RunInfo.versions`): Cautes's, `version`, and its engines'.
pub(crate) fn version_map(version: &str) -> std::collections::BTreeMap<String, String> {
    let built = built_versions(version);
    [
        ("cautes", version.to_owned()),
        ("mlucas", built.mlucas),
        ("mlucas_snapshot", built.mlucas_snapshot),
        ("opendcdiag_snapshot", built.opendcdiag_snapshot),
    ]
    .into_iter()
    .map(|(name, version)| (name.to_owned(), version))
    .collect()
}

/// The engines' versions a run's record names ([`version_map`]), rule 4; a record older than them
/// names only Cautes's, and one that names none is taken as `version`'s: then the engines built into
/// this Cautes stand in.
pub(crate) fn recorded_versions(
    versions: &std::collections::BTreeMap<String, String>,
    version: &str,
) -> EngineVersions {
    let cautes = versions.get("cautes").map_or(version, String::as_str);
    let built = built_versions(cautes);
    let named = |name: &str, built: String| versions.get(name).cloned().unwrap_or(built);
    EngineVersions {
        mlucas: named("mlucas", built.mlucas),
        mlucas_snapshot: named("mlucas_snapshot", built.mlucas_snapshot),
        opendcdiag_snapshot: named("opendcdiag_snapshot", built.opendcdiag_snapshot),
        memory: built.memory,
    }
}

/// The engine line of the setup page: "Run by OpenDCDiag (snapshot 2fb0a49)." (ui.md 1044 to 1051).
pub(crate) fn engine_line(kind: Kind, versions: &EngineVersions) -> String {
    let engine = match kind {
        Kind::AllCores | Kind::CoreByCore | Kind::Cooling => mlucas_name(versions),
        Kind::ProcessorDiagnostic => opendcdiag_name(versions),
        Kind::Memory => memory_name(versions),
        Kind::ProcessorAndMemory => {
            return gettext_f(
                // Translators: the engine line of a test two engines run.
                "Run by {first} and {second}.",
                &[
                    ("first", &mlucas_name(versions)),
                    ("second", &memory_name(versions)),
                ],
            );
        }
    };
    gettext_f(
        // Translators: the engine line of a test; {engine} is a name and a version.
        "Run by {engine}.",
        &[("engine", &engine)],
    )
}

/// Mlucas by its version: "Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches)".
pub(crate) fn mlucas_name(versions: &EngineVersions) -> String {
    gettext_f(
        // Translators: an engine and its version; "Cautes’s patches" are the changes Cautes makes.
        "Mlucas {version} (development snapshot {snapshot}, with Cautes’s patches)",
        &[
            ("version", &versions.mlucas),
            ("snapshot", &versions.mlucas_snapshot),
        ],
    )
}

/// OpenDCDiag by its version: "OpenDCDiag (snapshot 2fb0a49)".
pub(crate) fn opendcdiag_name(versions: &EngineVersions) -> String {
    gettext_f(
        "OpenDCDiag (snapshot {snapshot})",
        &[("snapshot", &versions.opendcdiag_snapshot)],
    )
}

/// The memory engine without its version: "Cautes memory engine".
pub(crate) fn memory_engine() -> String {
    gettextrs::gettext("Cautes memory engine")
}

/// The memory engine by its version: "Cautes memory engine 1.0.0".
pub(crate) fn memory_name(versions: &EngineVersions) -> String {
    gettext_f(
        // Translators: the memory test engine Cautes brings, and its version.
        "Cautes memory engine {version}",
        &[("version", &versions.memory)],
    )
}

/// The instruction set of a Mlucas build: "AVX2".
pub(crate) const fn build(build: MlucasBuild) -> &'static str {
    match build {
        MlucasBuild::Sse2 => "SSE2",
        MlucasBuild::Avx2 => "AVX2",
        MlucasBuild::Avx512 => "AVX-512",
        MlucasBuild::Asimd => "ASIMD",
    }
}

/// An instruction set's name: "AVX2"; "Automatic" for the processor's choice.
pub(crate) fn instruction_set(set: InstructionSet) -> String {
    match set {
        InstructionSet::Automatic => gettextrs::gettext("Automatic"),
        InstructionSet::Sse2 => "SSE2".to_owned(),
        InstructionSet::Avx2 => "AVX2".to_owned(),
        InstructionSet::Avx512 => "AVX-512".to_owned(),
    }
}

/// Why a test cannot run on this machine (ui.md 1053 to 1073): the reason after "Not available on
/// this machine.".
pub(crate) fn unavailable(reason: &Unavailable) -> String {
    match reason {
        Unavailable::EngineMissing(engine) => gettext_f(
            // Translators: {engine} is "Mlucas", "OpenDCDiag" or "Cautes memory".
            "The {engine} engine is not installed.",
            &[("engine", &engine_name(*engine))],
        ),
        Unavailable::DiagnosticFlags { missing } => {
            if missing.iter().any(|flag| flag == "avx2") {
                gettextrs::gettext(
                    "Needs a 64-bit x86 processor with AVX2. This one has SSE2 only.",
                )
            } else {
                let flags: Vec<String> = missing.iter().map(|flag| flag.to_uppercase()).collect();
                gettext_f(
                    // Translators: {flags} are instruction set extensions, as in "FMA, BMI2".
                    "Needs a 64-bit x86 processor with AVX2. This one lacks {flags}.",
                    &[("flags", &flags.join(", "))],
                )
            }
        }
        Unavailable::DiagnosticNotX86 => gettextrs::gettext(
            "Needs a 64-bit x86 processor with AVX2. This one is not an x86 processor.",
        ),
        Unavailable::ProcessorUnknown => {
            gettextrs::gettext("The processor could not be identified.")
        }
        Unavailable::NoMlucasBuild => {
            gettextrs::gettext("No build of Mlucas runs on this processor.")
        }
        Unavailable::InstructionSetMissing(set) => gettext_f(
            // Translators: {set} is an instruction set, as in "AVX-512".
            "This processor has no {set}.",
            &[("set", &instruction_set(*set))],
        ),
        Unavailable::NoTemperatureSensor => {
            gettextrs::gettext("Needs a processor temperature sensor, and this machine has none.")
        }
        Unavailable::TopologyUnknown => gettextrs::gettext("The logical CPUs could not be read."),
        Unavailable::NoCpus => {
            gettextrs::gettext("None of the chosen logical CPUs is available to Cautes.")
        }
        Unavailable::MemoryUnknown => gettextrs::gettext("The free memory could not be read."),
        Unavailable::LittleMemory => gettextrs::gettext("Too little memory is free to test."),
    }
}

/// An engine's name as the missing-engine reason gives it.
fn engine_name(engine: Engine) -> String {
    match engine {
        Engine::Mlucas(_) => "Mlucas".to_owned(),
        Engine::OpenDcDiag => "OpenDCDiag".to_owned(),
        Engine::Ramtest => gettextrs::gettext("Cautes memory"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_versions_are_the_commits_the_manifests_build() {
        for (manifest, commit) in [
            (
                include_str!("../../build-aux/modules/mlucas.json"),
                MLUCAS_COMMIT,
            ),
            (
                include_str!("../../build-aux/modules/opendcdiag.json"),
                OPENDCDIAG_COMMIT,
            ),
        ] {
            assert!(
                manifest.contains(&format!("\"commit\": \"{commit}\"")),
                "{commit}"
            );
        }
        assert_eq!(built_versions("1.0.0").mlucas_snapshot, "e89657d");
    }

    fn versions() -> EngineVersions {
        EngineVersions {
            mlucas: "21.0.2".to_owned(),
            mlucas_snapshot: "e89657d".to_owned(),
            opendcdiag_snapshot: "2fb0a49".to_owned(),
            memory: "1.0.0".to_owned(),
        }
    }

    #[test]
    fn titles_and_summaries() {
        // ui.md 1016 to 1023.
        let expected = [
            (
                "All Cores",
                "Every logical CPU at once: the most load and heat. A result per logical CPU.",
            ),
            (
                "Core by Core",
                "One core at a time, at its highest clock and voltage, where many undervolts fail.",
            ),
            (
                "Processor Diagnostic",
                "Many small tests of instruction groups: less heat, the most detailed error reports.",
            ),
            (
                "Memory",
                "Writes patterns over most of the free memory and reads them back, in rounds.",
            ),
            (
                "Cooling",
                "Full load until the temperatures settle. Tells which limit holds the processor back.",
            ),
            (
                "Processor and Memory",
                "Large computations next to the memory test, for a machine that fails only when everything is hot.",
            ),
        ];
        for (kind, (want_title, want_summary)) in Kind::ALL.into_iter().zip(expected) {
            assert_eq!(title(kind), want_title);
            assert_eq!(summary(kind), want_summary, "{kind:?}");
        }
    }

    #[test]
    fn descriptions() {
        // ui.md 1027 to 1042.
        let expected = [
            "One verifying worker runs on every logical CPU at the same time. Each computes something whose answer is known; a wrong answer, a crash or a hang is an error, named by the CPU it ran on.",
            "Loads one physical core at a time and steps through the cores. A core that works alone runs at its highest clock and voltage, which is where many undervolted processors fail.",
            "A battery of many small tests, each for a group of instructions. Less heat than the other tests, and the most detailed error reports: the failing test, the expected and the actual value.",
            "Eight pattern tests over most of the free memory, in rounds. An error reports the address and the bits that differed. The test cannot tell which module holds that address.",
            "The hottest load on every logical CPU until the slowest temperature stops rising. Under full load a processor reaches one of three limits within seconds, so the result names the limit and what the processor sustained there, not a maximum temperature. It also checks its computations.",
            "The processor test with large computations, next to the memory test. For a machine that fails only when everything is hot.",
        ];
        for (kind, want) in Kind::ALL.into_iter().zip(expected) {
            assert_eq!(description(kind), want, "{kind:?}");
        }
    }

    #[test]
    fn engine_lines() {
        // ui.md 1044 to 1051.
        let mlucas = "Run by Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches).";
        let expected = [
            mlucas,
            mlucas,
            "Run by OpenDCDiag (snapshot 2fb0a49).",
            "Run by Cautes memory engine 1.0.0.",
            mlucas,
            "Run by Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches) and Cautes memory engine 1.0.0.",
        ];
        for (kind, want) in Kind::ALL.into_iter().zip(expected) {
            assert_eq!(engine_line(kind, &versions()), want, "{kind:?}");
        }
    }

    #[test]
    fn every_reason_a_test_is_unavailable() {
        // ui.md 1055 to 1073; "No build of Mlucas" is the application's own, added to ui.md.
        let flags = |missing: &[&str]| Unavailable::DiagnosticFlags {
            missing: missing.iter().map(|flag| (*flag).to_owned()).collect(),
        };
        let cases = [
            (
                Unavailable::EngineMissing(Engine::ALL[0]),
                "The Mlucas engine is not installed.",
            ),
            (
                Unavailable::EngineMissing(Engine::OpenDcDiag),
                "The OpenDCDiag engine is not installed.",
            ),
            (
                Unavailable::EngineMissing(Engine::Ramtest),
                "The Cautes memory engine is not installed.",
            ),
            (
                flags(&["avx2", "bmi2", "fma"]),
                "Needs a 64-bit x86 processor with AVX2. This one has SSE2 only.",
            ),
            (
                flags(&["bmi2", "fma"]),
                "Needs a 64-bit x86 processor with AVX2. This one lacks BMI2, FMA.",
            ),
            (
                Unavailable::DiagnosticNotX86,
                "Needs a 64-bit x86 processor with AVX2. This one is not an x86 processor.",
            ),
            (
                Unavailable::ProcessorUnknown,
                "The processor could not be identified.",
            ),
            (
                Unavailable::NoMlucasBuild,
                "No build of Mlucas runs on this processor.",
            ),
            (
                Unavailable::InstructionSetMissing(InstructionSet::Avx512),
                "This processor has no AVX-512.",
            ),
            (
                Unavailable::NoTemperatureSensor,
                "Needs a processor temperature sensor, and this machine has none.",
            ),
            (
                Unavailable::TopologyUnknown,
                "The logical CPUs could not be read.",
            ),
            (
                Unavailable::NoCpus,
                "None of the chosen logical CPUs is available to Cautes.",
            ),
            (
                Unavailable::MemoryUnknown,
                "The free memory could not be read.",
            ),
            (
                Unavailable::LittleMemory,
                "Too little memory is free to test.",
            ),
        ];
        for (reason, want) in cases {
            assert_eq!(unavailable(&reason), want, "{reason:?}");
        }
    }

    #[test]
    fn the_words_match_the_engines_english() {
        // The engine's Display is for logs and the harness; both say the same in English.
        for reason in [
            Unavailable::EngineMissing(Engine::OpenDcDiag),
            Unavailable::DiagnosticFlags {
                missing: vec!["fma".to_owned()],
            },
            Unavailable::InstructionSetMissing(InstructionSet::Sse2),
            Unavailable::NoCpus,
        ] {
            assert_eq!(unavailable(&reason), reason.to_string());
        }
    }
}
