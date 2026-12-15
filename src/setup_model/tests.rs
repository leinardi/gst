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

use std::{path::Path, sync::Arc};

use engine::{
    estimate,
    inventory::{Engine, Inventory},
    test::{Kind, Length, Pattern, Rounds},
};

use super::*;
use crate::{
    demo::Machine,
    machine_source::Facts,
    words::{
        format::TemperatureUnit,
        setup::{self as words, RunChoice, StopForm},
    },
};

fn facts(machine: Machine) -> Arc<Facts> {
    Arc::new(Facts {
        snapshot: machine.snapshot(),
        inventory: Inventory::with(Path::new("/app/libexec"), Engine::ALL),
        mask: None,
        machine: Some(crate::demo::private::machine_id(machine)),
    })
}

fn setup(machine: Machine, kind: Kind) -> Setup {
    Setup::new(Test::default_for(kind), Mode::Run, facts(machine))
}

/// The groups a page shows, by their initials: D(uration), C(ooling duration),
/// P(rocessor), K (Core by Core), M(emory), S(afety).
fn groups(setup: &Setup) -> String {
    [
        (Group::Duration, 'D'),
        (Group::CoolingDuration, 'C'),
        (Group::Processor, 'P'),
        (Group::CoreByCore, 'K'),
        (Group::Memory, 'M'),
        (Group::Safety, 'S'),
    ]
    .into_iter()
    .filter(|(group, _)| setup.shows(*group))
    .map(|(_, letter)| letter)
    .collect()
}

#[test]
fn each_test_shows_its_groups() {
    let shown: Vec<String> = Kind::ALL
        .into_iter()
        .map(|kind| groups(&setup(Machine::Desktop, kind)))
        .collect();
    assert_eq!(shown, ["DPS", "DPKS", "DPS", "DMS", "CS", "DPMS"]);
    let step = Setup::new(
        Test::default_for(Kind::Memory),
        Mode::Step { last: true },
        facts(Machine::Desktop),
    );
    assert_eq!(
        groups(&step),
        "DM",
        "step mode leaves out the global groups"
    );
}

#[test]
fn each_test_shows_its_rows_on_each_machine() {
    for machine in Machine::ALL {
        for kind in Kind::ALL {
            let setup = setup(machine, kind);
            let processor = setup.shows(Group::Processor);
            assert_eq!(
                setup.shows_row(Row::Mlucas),
                processor && kind != Kind::ProcessorDiagnostic,
                "{machine:?} {kind}"
            );
            assert_eq!(
                setup.shows_row(Row::LogicalCpus),
                processor && kind != Kind::CoreByCore,
                "{machine:?} {kind}"
            );
            assert_eq!(
                setup.shows_row(Row::LoadBothThreads),
                kind == Kind::CoreByCore && machine != Machine::Virtual,
                "{machine:?} {kind}: two threads per core on all machines but E"
            );
            assert_eq!(setup.shows_row(Row::MemoryWorker), kind == Kind::Memory);
            assert_eq!(
                setup.shows_row(Row::StopOnBattery),
                matches!(machine, Machine::HybridLaptop | Machine::OlderLaptop),
                "{machine:?}: laptops only"
            );
        }
    }
}

#[test]
fn the_defaults_are_the_engine_s_and_so_are_the_estimates() {
    for machine in Machine::ALL {
        for kind in Kind::ALL {
            let setup = setup(machine, kind);
            assert_eq!(setup.test(), &Test::default_for(kind));
            let engine = setup
                .plan()
                .ok()
                .and_then(|plan| estimate::estimate(&plan))
                .filter(|_| kind != Kind::Cooling);
            assert_eq!(setup.estimate(), engine, "{machine:?} {kind}");
        }
    }
    let all_cores = setup(Machine::Desktop, Kind::AllCores);
    assert_eq!(all_cores.run_choice(), RunChoice::Hour);
    assert_eq!(
        words::run_subtitle(all_cores.run_choice(), all_cores.estimate(), false),
        "Takes about 1 h."
    );
    let core_by_core = setup(Machine::Desktop, Kind::CoreByCore);
    assert_eq!(core_by_core.run_choice(), RunChoice::Rounds);
    assert_eq!(core_by_core.rounds(), Some(1));
    assert_eq!(
        words::run_subtitle(core_by_core.run_choice(), core_by_core.estimate(), false),
        "Takes about 48 min."
    );
}

#[test]
fn only_e_cannot_run_the_diagnostic_and_the_cooling_test() {
    for machine in Machine::ALL {
        for kind in Kind::ALL {
            let unavailable = setup(machine, kind).unavailable();
            let expected = machine == Machine::Virtual
                && matches!(kind, Kind::ProcessorDiagnostic | Kind::Cooling);
            assert_eq!(
                unavailable.is_some(),
                expected,
                "{machine:?} {kind}: {unavailable:?}"
            );
        }
    }
}

#[test]
fn the_run_row_keeps_its_choices() {
    let mut setup = setup(Machine::Desktop, Kind::AllCores);
    assert_eq!(
        setup.run_choices(),
        [
            RunChoice::QuarterHour,
            RunChoice::Hour,
            RunChoice::EightHours,
            RunChoice::Custom,
            RunChoice::UntilStopped
        ]
    );
    setup.set_run(RunChoice::Custom).expect("a custom time");
    assert_eq!(
        setup.minutes(),
        Some(120),
        "a fixed time becomes 120 minutes"
    );
    setup.set_minutes(60).expect("60 minutes");
    assert_eq!(setup.run_choice(), RunChoice::Custom, "still a custom time");
    setup.set_run(RunChoice::Custom).expect("a custom time");
    assert_eq!(setup.minutes(), Some(60), "a custom time is kept");
    assert!(setup.set_minutes(0).is_err());
    assert!(setup.set_minutes(2881).is_err());
    setup
        .set_run(RunChoice::UntilStopped)
        .expect("until stopped");
    assert_eq!(
        words::run_subtitle(setup.run_choice(), setup.estimate(), false),
        "Stop it when you want; the result says how long it ran."
    );

    let mut memory = self::setup(Machine::Desktop, Kind::Memory);
    assert!(memory.run_choices().contains(&RunChoice::Rounds));
    assert!(memory.set_rounds(0).is_err());
    assert!(memory.set_rounds(101).is_err());
    memory.set_rounds(100).expect("100 rounds");
    memory.set_run(RunChoice::Hour).expect("an hour");
    memory.set_run(RunChoice::Rounds).expect("rounds");
    assert_eq!(memory.rounds(), Some(4), "the default rounds come back");
}

#[test]
fn a_step_that_is_not_last_cannot_run_until_stopped() {
    let mut step = Setup::new(
        Test::default_for(Kind::Memory),
        Mode::Step { last: true },
        facts(Machine::Desktop),
    );
    step.set_rounds(8).expect("8 rounds");
    step.set_run(RunChoice::UntilStopped)
        .expect("until stopped");
    // A pattern edited while it runs until stopped.
    step.set_pattern(7, false).expect("Hold off");
    // A step appended after it: the sequence gives it an end, and its page opens as not last.
    let step = Setup::new(
        step.test().clone(),
        Mode::Step { last: false },
        facts(Machine::Desktop),
    );
    assert_eq!(
        step.test().length(),
        Length::Rounds(Rounds::new(8).expect("8"))
    );
    assert!(!step.run_choices().contains(&RunChoice::UntilStopped));
    assert_eq!(
        step.patterns().iter().filter(|(_, on)| *on).count(),
        7,
        "the edit stays"
    );
    let all_cores = Setup::new(
        Test::default_for(Kind::AllCores)
            .with_length(Length::UntilStopped)
            .expect("until stopped"),
        Mode::Step { last: false },
        facts(Machine::Desktop),
    );
    assert_eq!(
        all_cores.run_choice(),
        RunChoice::Hour,
        "1 hour when it kept no time"
    );
}

#[test]
fn the_instruction_sets_are_those_of_the_processor() {
    let desktop = setup(Machine::Desktop, Kind::AllCores);
    assert_eq!(
        desktop.instruction_sets(),
        [
            InstructionSet::Automatic,
            InstructionSet::Sse2,
            InstructionSet::Avx2
        ]
    );
    assert_eq!(desktop.automatic_set(), InstructionSet::Avx2);
    assert_eq!(
        words::instruction_set_subtitle(&desktop.missing_sets()),
        "AVX-512: not on this processor"
    );
    let virtual_machine = setup(Machine::Virtual, Kind::AllCores);
    assert_eq!(
        virtual_machine.instruction_sets(),
        [InstructionSet::Automatic, InstructionSet::Sse2]
    );
    assert_eq!(
        words::instruction_set_choice(InstructionSet::Automatic, virtual_machine.automatic_set()),
        "Automatic (SSE2)"
    );
    assert_eq!(
        words::instruction_set_subtitle(&virtual_machine.missing_sets()),
        "AVX2 and AVX-512: not on this processor"
    );
}

#[test]
fn preferred_cores_first_only_where_the_system_ranks_them() {
    let subtitle = |machine: Machine| {
        let setup = setup(machine, Kind::CoreByCore);
        let ranks = setup.ranks();
        (
            setup.orders().contains(&CoreOrder::PreferredFirst),
            words::order_subtitle(ranks.as_ref(), |core| setup.performance(core)),
        )
    };
    assert_eq!(
        subtitle(Machine::Desktop),
        (
            true,
            "The system ranks the cores: from 236 (cores 0 and 3) down to 166".to_owned()
        )
    );
    assert_eq!(
        subtitle(Machine::HybridLaptop),
        (
            true,
            // The recording's own ranks; ui.md's 70 to 66 and 41 are the prototype's sample.
            "The system ranks the cores: performance cores first (64 to 61), efficiency cores 37"
                .to_owned()
        )
    );
    for machine in [Machine::OlderLaptop, Machine::Workstation, Machine::Virtual] {
        assert_eq!(
            subtitle(machine),
            (false, "The system does not rank these cores.".to_owned())
        );
    }
}

#[test]
fn the_cores_to_skip_name_their_package_on_d() {
    let mut setup = setup(Machine::Workstation, Kind::CoreByCore);
    let core = |package, core| CoreRef { package, core };
    let cores = setup.cores();
    setup
        .set_cores(CoreByCoreOptions {
            skip: [core(0, 3), core(1, 3)].into(),
            ..cores
        })
        .expect("two cores skipped");
    assert_eq!(
        words::skip_subtitle(&setup.cores().skip, setup.packages()),
        "Package 0: core 3 · Package 1: core 3"
    );
}

#[test]
fn the_spin_rows_offer_the_engine_s_ranges() {
    let setup = setup(Machine::Desktop, Kind::Memory);
    let range = |spin| {
        let range = setup.spin_range(spin);
        (range.lower, range.upper, range.step)
    };
    assert_eq!(range(Spin::Rounds), (1.0, 100.0, 1.0));
    assert_eq!(range(Spin::Minutes), (1.0, 2880.0, 5.0));
    assert_eq!(range(Spin::CoolingMaximum), (10.0, 180.0, 5.0));
    assert_eq!(range(Spin::CoreTime), (0.5, 30.0, 0.5));
    assert_eq!(range(Spin::Threads), (1.0, 32.0, 1.0));
    let (low, high) = setup.memory_range();
    #[expect(clippy::cast_precision_loss, reason = "a few hundred half GiB")]
    let memory = (low as f64 / 2.0, high as f64 / 2.0, 0.5);
    assert_eq!(range(Spin::MemorySize), memory);
    // Each is the engine's own.
    for (spin, engine, unit) in [
        (Spin::Rounds, &Rounds::RANGE, 1.0),
        (Spin::CoolingMaximum, &CoolingMaximum::RANGE, 1.0),
        (Spin::CoreTime, &CoreTime::RANGE, 60.0),
    ] {
        let range = setup.spin_range(spin);
        #[expect(clippy::cast_precision_loss, reason = "small whole numbers")]
        let expected = (
            engine.low as f64 / unit,
            engine.high as f64 / unit,
            engine.step as f64 / unit,
        );
        assert_eq!((range.lower, range.upper, range.step), expected, "{spin:?}");
    }
    let minutes = setup.spin_range(Spin::Minutes);
    #[expect(clippy::cast_precision_loss, reason = "small whole numbers")]
    let expected = (Minutes::RANGE.low as f64, Minutes::RANGE.high as f64);
    assert_eq!((minutes.lower, minutes.upper), expected);
}

#[test]
fn a_sensor_this_machine_lacks_settles_on_the_slowest() {
    let unknown = SensorId {
        driver: "nct6798".to_owned(),
        device: "nowhere".to_owned(),
        channel: "temp9".to_owned(),
    };
    let test = Test::default_for(Kind::Cooling)
        .with_options(Options::Cooling {
            maximum: CoolingMaximum::DEFAULT,
            settle: SettleSensor::Sensor(unknown),
        })
        .expect("Cooling options");
    let setup = Setup::new(test, Mode::Run, facts(Machine::Desktop));
    assert_eq!(setup.settle(), SettleSensor::Automatic);
}

#[test]
fn the_core_by_core_rows_keep_their_ranges() {
    let mut setup = setup(Machine::Desktop, Kind::CoreByCore);
    assert!(setup.set_core_time(0).is_err());
    assert!(setup.set_core_time(61).is_err());
    setup.set_core_time(1).expect("half a minute");
    assert_eq!(setup.cores().time_on_each_core.secs(), 30);
    setup.set_core_time(60).expect("30 minutes");
}

#[test]
fn the_memory_rows_follow_the_machine() {
    let desktop = setup(Machine::Desktop, Kind::Memory);
    let (low, high) = desktop.memory_range();
    assert_eq!(low, 2, "1 GiB");
    let (total, free) = desktop.memory_info().expect("A's memory");
    let maximum = plan::memory_sizes(
        desktop
            .facts()
            .snapshot
            .memory
            .info
            .value()
            .expect("MemInfo"),
        0,
    )
    .expect("sizes")
    .1;
    assert_eq!(
        high,
        maximum / GIB * 2,
        "the most the worker may take, in whole GiB"
    );
    assert!(desktop.memory_size() <= high);
    assert_eq!(
        words::memory_subtitle(free, total),
        // The recording's own values; ui.md's 34.2 of 64.0 GiB are the prototype's sample.
        "Default: most of what is free. 26.1 GiB free of 60.7 GiB."
    );
    assert_eq!(desktop.threads(), 16, "one thread per physical core");
    assert_eq!(desktop.threads_range(), (1, 32));
    let virtual_machine = setup(Machine::Virtual, Kind::Memory);
    assert_eq!(virtual_machine.threads(), 2);
}

#[test]
fn the_last_pattern_test_on_stays_on_and_a_move_keeps_the_check_mark() {
    let mut setup = setup(Machine::Desktop, Kind::Memory);
    assert!(setup.patterns().iter().all(|(_, on)| *on));
    for index in 0..7 {
        assert_eq!(setup.set_pattern(index, false), Ok(true));
    }
    assert_eq!(
        setup.set_pattern(7, false),
        Ok(false),
        "the last one on stays"
    );
    assert_eq!(setup.move_pattern(7, true), Ok(true));
    assert_eq!(setup.patterns()[6], (Pattern::Hold, true));
    assert_eq!(setup.patterns()[7], (Pattern::WalkingBits, false));
    assert_eq!(
        setup.move_pattern(0, true),
        Ok(false),
        "the first row has no Move Up"
    );
    assert_eq!(words::patterns_subtitle(1, false), "1 of 8, in your order");
}

#[test]
fn settled_when_offers_every_temperature_with_a_value() {
    let counts: Vec<usize> = Machine::ALL
        .into_iter()
        .map(|machine| setup(machine, Kind::Cooling).settle_sensors().len())
        .collect();
    assert_eq!(counts, [22, 21, 10, 4, 0]);
    let desktop = setup(Machine::Desktop, Kind::Cooling);
    let choices: Vec<String> = desktop
        .settle_sensors()
        .iter()
        .map(|(_, name, driver)| words::sensor_choice(name, &words::device_title(driver)))
        .collect();
    assert!(
        choices.contains(&"Tctl · Processor".to_owned()),
        "{choices:?}"
    );
}

#[test]
fn the_temperature_stop_has_the_form_of_the_machine() {
    let forms: Vec<StopForm> = Machine::ALL
        .into_iter()
        .map(|machine| setup(machine, Kind::AllCores).stop_form())
        .collect();
    assert!(matches!(
        forms.as_slice(),
        [
            StopForm::Sensor,
            StopForm::Reported(_),
            StopForm::Reported(_),
            StopForm::Sensor,
            StopForm::NoSensor
        ]
    ));
    assert_eq!(
        words::stop_subtitle(forms[1], TemperatureUnit::Celsius),
        "This processor reports a limit of 100.0 °C."
    );
}
