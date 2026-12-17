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

use std::{collections::BTreeMap, path::Path};

use engine::{
    inventory::{Engine, Inventory},
    state::Verdict,
};

use super::*;
use crate::{demo::Machine, history_index::LastRun};

fn now() -> ZonedDateTime {
    "2026-12-01T10:15[Europe/Berlin]"
        .parse()
        .expect("a valid date")
}

fn facts(machine: Machine) -> Facts {
    Facts {
        snapshot: machine.snapshot(),
        inventory: Inventory::with(Path::new("/app/libexec"), Engine::ALL),
        mask: None,
        machine: Some(crate::demo::private::machine_id(machine)),
    }
}

fn subtitles(model: &Model) -> Vec<(&str, &str)> {
    model
        .tests
        .iter()
        .map(|row| (row.title.as_str(), row.subtitle.as_str()))
        .collect()
}

#[test]
fn a_row_says_its_summary_its_last_run_or_why_it_cannot_run() {
    let last = LastRun {
        verdict: Verdict::Failed,
        // Monday 30 November 2026, 19:51 in Berlin.
        started_unix_ms: 1_796_064_660_000,
    };
    let row = test_row(Kind::CoreByCore, None, Some(&last), &now());
    assert_eq!(row.title, "Core by Core");
    assert_eq!(
        row.subtitle,
        "One core at a time, at its highest clock and voltage, where many undervolts fail. Last run: failed, yesterday 19:51."
    );
    assert_eq!(row.icon, "cautes-cores-symbolic");
    assert!(row.available);
    let row = test_row(
        Kind::Cooling,
        Some(&Unavailable::NoTemperatureSensor),
        Some(&last),
        &now(),
    );
    assert_eq!(
        row.subtitle,
        "Not available on this machine. Needs a processor temperature sensor, and this machine has none."
    );
    assert_eq!(row.icon, "action-unavailable-symbolic");
    assert!(!row.available);
}

#[test]
fn the_virtual_machine_cannot_run_the_diagnostic_or_the_cooling_test() {
    // ui.md 1059 to 1064: both apply to machine E only.
    let model = build(
        &facts(Machine::Virtual),
        &HistoryIndex::default(),
        &[],
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    );
    let unavailable: Vec<_> = model
        .tests
        .iter()
        .filter(|row| !row.available)
        .map(|row| (row.kind, row.subtitle.as_str()))
        .collect();
    assert_eq!(
        unavailable,
        [
            (
                Kind::ProcessorDiagnostic,
                "Not available on this machine. Needs a 64-bit x86 processor with AVX2. This one has SSE2 only."
            ),
            (
                Kind::Cooling,
                "Not available on this machine. Needs a processor temperature sensor, and this machine has none."
            ),
        ]
    );
}

#[test]
fn the_desktop_shows_every_test_and_the_first_start_wording() {
    let model = build(
        &facts(Machine::Desktop),
        &HistoryIndex::default(),
        &[],
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    );
    assert!(model.tests.iter().all(|row| row.available));
    assert_eq!(
        subtitles(&model).first(),
        Some(&(
            "All Cores",
            "Every logical CPU at once: the most load and heat. A result per logical CPU."
        ))
    );
    assert_eq!(
        model.quick_check.title,
        "Is Anything Broken in This Machine?"
    );
    assert!(
        model
            .quick_check
            .text
            .starts_with("Cautes loads the processor")
    );
    assert!(model.quick_check.text.ends_with(", then a plain answer."));
    assert_eq!(model.quick_check.caption, None);
    assert_eq!(model.interrupted, None);
    let names: Vec<&str> = model
        .sequences
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    assert_eq!(names, ["Quick Check", "Overnight", "Undervolt Check"]);
    assert!(model.sequences.iter().all(SequenceRow::built_in));
    assert_eq!(
        model.sequences.first().map(|row| (
            row.icon,
            row.subtitle
                .starts_with("Built in · All Cores, Memory · about ")
        )),
        Some(("cautes-quick-symbolic", true))
    );
}

#[test]
fn a_history_ends_the_first_start_and_captions_the_last_quick_check() {
    let history = HistoryIndex {
        has_runs: true,
        last_tests: BTreeMap::from([(
            Kind::Memory,
            LastRun {
                verdict: Verdict::Passed,
                started_unix_ms: 1_796_064_660_000,
            },
        )]),
        last_quick_check: Some(LastRun {
            verdict: Verdict::Passed,
            started_unix_ms: 1_796_064_660_000,
        }),
        interrupted: None,
    };
    let model = build(
        &facts(Machine::Desktop),
        &history,
        &[],
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    );
    assert_eq!(model.quick_check.title, "Check This Machine");
    assert_eq!(
        model.quick_check.caption.as_deref(),
        Some("Last quick check: passed, yesterday 19:51")
    );
    let memory = model
        .tests
        .iter()
        .find(|row| row.kind == Kind::Memory)
        .expect("a memory row");
    assert!(
        memory
            .subtitle
            .ends_with(" Last run: passed, yesterday 19:51.")
    );
}

#[test]
fn a_user_s_sequence_follows_the_built_ins_with_its_own_icon() {
    let stored = Stored {
        file: PathBuf::from("/sequences/a.toml"),
        sequence: crate::demo::seed::curve_tuning().expect("the sample sequence"),
    };
    let model = build(
        &facts(Machine::Virtual),
        &HistoryIndex::default(),
        std::slice::from_ref(&stored),
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    );
    let row = model.sequences.last().expect("the user's row");
    assert_eq!(row.name, "Curve Tuning");
    assert_eq!(row.icon, "view-list-ordered-symbolic");
    assert!(!row.built_in());
    assert!(
        row.subtitle.starts_with(
            "Core by Core, All Cores, Processor Diagnostic, repeated 2 times · about "
        ),
        "{}",
        row.subtitle
    );
    assert_eq!(row.id, SequenceId::File(stored.file));
}

/// The card of the interrupted run the demo's state 13 seeds on `machine`.
fn interrupted_card(machine: Machine) -> InterruptedCard {
    interrupted_card_named(machine, &SensorSettings::default())
}

/// The demo's time, Tuesday 1 December 2026, 10:15 in Berlin.
const NOW_MS: u64 = 1_796_116_500_000;

/// The same, with the user's `names`.
fn interrupted_card_named(machine: Machine, names: &SensorSettings) -> InterruptedCard {
    interrupted_card_of(
        machine,
        names,
        crate::demo::seed::interrupted(machine, NOW_MS),
    )
}

/// The card of the interrupted run `seeded` on `machine`, with the user's `names`.
fn interrupted_card_of(
    machine: Machine,
    names: &SensorSettings,
    seeded: crate::demo::seed::Seeded,
) -> InterruptedCard {
    let runs = tempfile::TempDir::new().expect("a temporary directory");
    let facts = facts(machine);
    crate::demo::seed::write_runs(
        runs.path(),
        machine,
        &facts.snapshot,
        &[seeded],
        &engine::session::SensorChoice {
            pinned: crate::demo::pins::pins_of(machine, &facts.snapshot),
            derived: None,
        },
        &crate::demo::private::private(machine, &facts.snapshot),
    )
    .expect("the run is written");
    let history = crate::history_index::scan(runs.path(), "");
    build(
        &facts,
        &history,
        &[],
        &now(),
        TemperatureUnit::Celsius,
        names,
    )
    .interrupted
    .expect("the card")
}

#[test]
fn the_interrupted_card_offers_to_retest_the_core_whose_turn_the_freeze_cut() {
    let card = interrupted_card(Machine::Desktop);
    let crate::retest::Offer::Ready(retest) = &card.retest else {
        panic!("{:?}", card.retest);
    };
    let cores: Vec<u32> = retest.targets.iter().map(|core| core.core).collect();
    assert_eq!(cores, [5], "the card's \"Running\": Core 5");
    // The same record on another machine is refused, with its reason.
    let runs = tempfile::TempDir::new().expect("a temporary directory");
    let snapshot = Machine::Desktop.snapshot();
    crate::demo::seed::write_runs(
        runs.path(),
        Machine::Desktop,
        &snapshot,
        &[crate::demo::seed::interrupted(
            Machine::Desktop,
            1_796_116_500_000,
        )],
        &engine::session::SensorChoice::default(),
        &crate::demo::private::private(Machine::Desktop, &snapshot),
    )
    .expect("the run is written");
    let history = crate::history_index::scan(runs.path(), "");
    let elsewhere = build(
        &facts(Machine::Workstation),
        &history,
        &[],
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    )
    .interrupted
    .expect("the card");
    assert_eq!(
        elsewhere.retest,
        crate::retest::Offer::Refused(engine::retest::Refusal::OtherMachine)
    );
    assert!(elsewhere.retest.tooltip().is_some());
}

#[test]
fn the_interrupted_card_names_the_run_where_it_was_and_its_last_values() {
    let card = interrupted_card(Machine::Desktop).card;
    assert_eq!(
        card.text,
        "The machine froze or restarted while “Core by Core” was running. Cautes found its log when it started again. For someone tuning a processor, that is a result too."
    );
    let pairs: Vec<(&str, &str)> = card
        .pairs
        .iter()
        .map(|(label, value)| (label.as_str(), value.as_str()))
        .collect();
    // ui.md 941 to 957, with what A's recording reads.
    assert_eq!(
        pairs,
        [
            ("Test", "Core by Core, started Today 07:15"),
            ("When the log ended", "17 min 40 s into the run"),
            (
                "Running",
                "Core by Core, Core 5 (CPUs 5 and 21), 2 min 40 s into its turn"
            ),
            ("Last Tctl", "70.4 °C"),
            ("Last Core 5 clock", "3.75 GHz"),
            ("Last CPU Core Voltage", "1.395 V"),
            ("Last Water In", "32.0 °C"),
            ("Last CPU VRM Temperature", "41.0 °C"),
        ]
    );
}

#[test]
fn the_interrupted_card_names_the_pinned_sensors_as_the_user_does() {
    // ui.md 961 to 969: the first two pinned sensors, by the user's names, in the unit shown.
    let snapshot = Machine::Desktop.snapshot();
    let mut names = SensorSettings::default();
    let target = names
        .target(
            &snapshot.sensors,
            &crate::demo::pins::pins_of(Machine::Desktop, &snapshot)[0],
            "Water In",
        )
        .expect("a sensor of its own");
    names.rename(&target, "Loop In");
    let card = interrupted_card_named(Machine::Desktop, &names).card;
    assert!(
        card.pairs
            .iter()
            .any(|(label, value)| label == "Last Loop In" && value == "32.0 °C"),
        "{:?}",
        card.pairs
    );
    // C: a pinned fan reads in RPM.
    let card = interrupted_card(Machine::OlderLaptop).card;
    let (_, value) = card
        .pairs
        .iter()
        .find(|(label, _)| label == "Last fan1")
        .expect("the pinned fan's last value");
    assert!(value.ends_with(" RPM"), "{value}");
}

#[test]
fn the_card_s_badge_is_failed_s_when_its_run_had_found_an_error() {
    // Rule 47: the demo's interrupted runs found no error, and their badge is Interrupted's.
    for machine in Machine::ALL {
        let card = interrupted_card(machine).card;
        assert!(!card.failed, "{machine:?}: {}", card.text);
    }
    // The same run on A with an error on CPU 5 before the freeze: Failed, then interrupted.
    let seeded = crate::demo::seed::Seeded {
        end: crate::demo::seed::End::FrozenAfterError(5),
        ..crate::demo::seed::interrupted(Machine::Desktop, NOW_MS)
    };
    let card = interrupted_card_of(Machine::Desktop, &SensorSettings::default(), seeded).card;
    assert!(card.failed, "{}", card.text);
    assert!(
        card.text
            .ends_with("It had already found an error, so the run is failed."),
        "{}",
        card.text
    );
}

#[test]
fn the_virtual_machine_s_card_has_no_last_values() {
    // ui.md 959 to 960: E has no temperature sensor and no readable clock.
    let card = interrupted_card(Machine::Virtual).card;
    let labels: Vec<&str> = card.pairs.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(labels, ["Test", "When the log ended", "Running"]);
    assert_eq!(
        card.pairs.last().map(|(_, value)| value.as_str()),
        Some("All Cores")
    );
}

#[test]
fn only_the_load_asked_for_last_is_shown() {
    let loads = Loads::default();
    assert!(!loads.settled(), "nothing shown yet");
    let older = loads.ask();
    let newer = loads.ask();
    assert!(loads.answer(newer), "the last one asked for is shown");
    assert!(loads.settled());
    assert!(
        !loads.answer(older),
        "an older one answering late is dropped"
    );
    assert!(loads.settled(), "and leaves the newer one shown");
    // A load asked before a change, answering after a newer one was asked: dropped too.
    let before = loads.ask();
    let after = loads.ask();
    assert!(!loads.settled());
    assert!(!loads.answer(before));
    assert!(!loads.settled(), "not settled until the last one answers");
    assert!(loads.answer(after));
    assert!(loads.settled());
}

#[test]
fn a_sequence_s_target_names_it_again() {
    for id in [
        SequenceId::BuiltIn(BuiltIn::QuickCheck),
        SequenceId::BuiltIn(BuiltIn::Overnight),
        SequenceId::File(PathBuf::from("/data/sequences/0f.toml")),
    ] {
        assert_eq!(SequenceId::from_target(&id.to_target()), Some(id));
    }
    assert_eq!(SequenceId::from_target("file:"), None);
    assert_eq!(SequenceId::from_target("other"), None);
}

fn facts_with(machine: Machine, engines: &[Engine]) -> Facts {
    Facts {
        inventory: Inventory::with(Path::new("/app/libexec"), engines.iter().copied()),
        ..facts(machine)
    }
}

fn model_of(facts: &Facts) -> Model {
    build(
        facts,
        &HistoryIndex::default(),
        &[],
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    )
}

#[test]
fn while_the_machine_is_read_every_row_waits_and_the_quick_check_cannot_start() {
    // ui.md, "Loading": the rows are in place with their summaries, waiting.
    let model = checking(
        &HistoryIndex::default(),
        &[],
        &now(),
        TemperatureUnit::Celsius,
        &SensorSettings::default(),
    );
    assert!(model.checking);
    assert!(model.no_runs, "no history: the first start");
    assert!(model.tests.iter().all(|row| row.checking && !row.available));
    assert_eq!(
        model.tests[0].subtitle,
        "Every logical CPU at once: the most load and heat. A result per logical CPU."
    );
    assert_eq!(
        model
            .sequences
            .iter()
            .map(|row| (row.name.as_str(), row.subtitle.as_str(), row.checking))
            .collect::<Vec<_>>(),
        [
            ("Quick Check", "Built in · All Cores, Memory", true),
            (
                "Overnight",
                "Built in · All Cores, Core by Core, Memory, Processor and Memory",
                true
            ),
            (
                "Undervolt Check",
                "Built in · Core by Core, All Cores, Processor and Memory",
                true
            ),
        ]
    );
    assert!(!model.quick_check.startable);
    assert_eq!(
        model.quick_check.caption.as_deref(),
        Some("Checking this machine and its test engines…")
    );
    assert!(!model.quick_check.text.contains("About"), "no length yet");
    let read = model_of(&facts(Machine::Desktop));
    assert!(!read.checking && read.quick_check.startable);
    assert!(read.tests.iter().all(|row| !row.checking));
    assert!(read.sequences.iter().all(|row| !row.checking));
}

#[test]
fn without_any_engine_the_view_lists_the_engines_instead_of_the_tests() {
    // ui.md, "No test engine".
    let model = model_of(&facts_with(Machine::Desktop, &[]));
    let page = model.no_engines.expect("the page of no engine");
    assert!(
        page.description
            .contains("none of them was found in /app/libexec."),
        "{}",
        page.description
    );
    let mut expected = vec![(
        "Mlucas".to_owned(),
        "Not installed · runs All Cores, Core by Core, Cooling, Processor and Memory".to_owned(),
    )];
    if cfg!(target_arch = "x86_64") {
        expected.push((
            "OpenDCDiag".to_owned(),
            "Not installed · runs Processor Diagnostic".to_owned(),
        ));
    }
    expected.push((
        "Cautes memory engine".to_owned(),
        "Not installed · runs Memory, Processor and Memory".to_owned(),
    ));
    assert_eq!(page.engines, expected);
    assert!(!model.quick_check.startable);
    assert!(
        model_of(&facts_with(Machine::Desktop, &[Engine::Ramtest]))
            .no_engines
            .is_none(),
        "one engine is enough for the tests"
    );
}

#[test]
fn the_quick_check_says_which_step_it_skips_and_why() {
    let model = model_of(&facts_with(
        Machine::Desktop,
        &[Engine::Mlucas(machine::features::MlucasBuild::Avx2)],
    ));
    assert!(model.no_engines.is_none());
    assert!(model.quick_check.startable);
    assert_eq!(
        model.quick_check.caption.as_deref(),
        Some("The quick check skips Memory. The Cautes memory engine is not installed.")
    );
    let model = model_of(&facts_with(Machine::Desktop, &[Engine::OpenDcDiag]));
    assert!(!model.quick_check.startable, "neither step can run");
    assert_eq!(
        model.quick_check.caption.as_deref(),
        Some("Not available on this machine. The Mlucas engine is not installed.")
    );
}
