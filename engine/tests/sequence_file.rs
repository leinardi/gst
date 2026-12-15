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

//! Version 1 of the sequence file: round trips, and the errors of malformed, oversized and future
//! files.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::fs;

use engine::{
    sequence::{
        OnFailure, Repeat, Sequence,
        file::{MAX_BYTES, ReadError, from_toml, load, save, to_toml},
    },
    test::{
        ComputationSize, CoolingMaximum, CoreByCoreOptions, CoreOrder, CoreRef, CoreThreads,
        CoreTime, CpuChoice, InstructionSet, Kind, Length, LoadPattern, MemoryOptions, MemorySize,
        Minutes, Options, Pattern, Patterns, Processor, Rounds, SettleSensor, Test, Threads,
    },
};
use machine::sensors::SensorId;

/// A sequence with a step of every kind and every option away from its default.
fn everything() -> Sequence {
    let steps = vec![
        Test::new(
            Length::Minutes(Minutes::new(15).unwrap()),
            Options::AllCores(Processor {
                size: ComputationSize::Small,
                instruction_set: InstructionSet::Sse2,
                cpus: CpuChoice::only("0-3,8".parse().unwrap()).unwrap(),
            }),
        )
        .unwrap(),
        Test::new(
            Length::Rounds(Rounds::new(3).unwrap()),
            Options::CoreByCore {
                size: ComputationSize::Medium,
                instruction_set: InstructionSet::Avx2,
                cores: CoreByCoreOptions {
                    time_on_each_core: CoreTime::from_secs(150).unwrap(),
                    order: CoreOrder::PreferredFirst,
                    threads: CoreThreads::Both,
                    skip: [
                        CoreRef {
                            package: 0,
                            core: 3,
                        },
                        CoreRef {
                            package: 1,
                            core: 0,
                        },
                    ]
                    .into(),
                    load: LoadPattern::RapidLoadAndIdle,
                },
            },
        )
        .unwrap(),
        Test::new(
            Length::Minutes(Minutes::new(20).unwrap()),
            Options::ProcessorDiagnostic {
                cpus: CpuChoice::only("2".parse().unwrap()).unwrap(),
            },
        )
        .unwrap(),
        Test::new(
            Length::Minutes(Minutes::new(120).unwrap()),
            Options::Memory(MemoryOptions {
                size: Some(MemorySize::from_half_gib(61).unwrap()),
                threads: Some(Threads::new(6).unwrap()),
                patterns: Patterns::new(vec![Pattern::Hold, Pattern::Random]).unwrap(),
            }),
        )
        .unwrap(),
        Test::new(
            Length::UntilStopped,
            Options::Cooling {
                maximum: CoolingMaximum::new(90).unwrap(),
                settle: SettleSensor::Sensor(SensorId {
                    driver: "k10temp".to_owned(),
                    device: "/sys/devices/pci0000:00/0000:00:18.3".to_owned(),
                    channel: "temp1".to_owned(),
                }),
            },
        )
        .unwrap(),
        // Until stopped, keeping the 90 minutes it had (rule 17).
        Test::new(
            Length::Minutes(Minutes::new(90).unwrap()),
            Options::ProcessorAndMemory {
                processor: Processor {
                    size: ComputationSize::All,
                    ..Processor::default()
                },
                size: Some(MemorySize::from_half_gib(8).unwrap()),
            },
        )
        .unwrap()
        .with_length(Length::UntilStopped)
        .unwrap(),
    ];
    Sequence::new(
        "Everything",
        steps,
        Repeat::new(7).unwrap(),
        OnFailure::Stop,
    )
    .unwrap()
}

fn field_error(text: &str) -> (String, String) {
    match from_toml(text) {
        Err(ReadError::Field { path, message }) => (path, message),
        other => panic!("not a field error: {other:?}"),
    }
}

#[test]
fn sequences_round_trip() {
    for sequence in [
        everything(),
        Sequence::quick_check()
            .duplicate("Quick Check (Copy)")
            .unwrap(),
        Sequence::overnight().duplicate("Overnight (Copy)").unwrap(),
    ] {
        let text = to_toml(&sequence).unwrap();
        assert_eq!(from_toml(&text).unwrap(), sequence, "{text}");
    }
    let text = to_toml(&everything()).unwrap();
    assert!(
        text.contains("minutes = 90\nuntil_stopped = true\n"),
        "{text}"
    );
    let loaded = from_toml(&text).unwrap();
    assert_eq!(
        loaded.steps()[5].kept(),
        Some(Length::Minutes(Minutes::new(90).unwrap()))
    );
}

#[test]
fn a_kept_value_must_be_the_one_its_test_keeps() {
    let (path, _) = field_error(
        "format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nminutes = 5\nuntil_stopped = true\n",
    );
    assert_eq!(path, "step[0]");
    let loaded = from_toml(
        "format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nrounds = 8\nuntil_stopped = true\n",
    )
    .unwrap();
    assert_eq!(
        loaded.steps()[0].with_an_end().length(),
        Length::Rounds(Rounds::new(8).unwrap())
    );
}

#[test]
fn a_step_stores_only_what_differs_from_its_defaults() {
    let mut sequence = Sequence::new(
        "Defaults",
        vec![Test::default_for(Kind::Memory)],
        Repeat::ONCE,
        OnFailure::GoOn,
    )
    .unwrap();
    for kind in Kind::ALL {
        sequence.push(Test::default_for(kind)).unwrap();
    }
    let text = to_toml(&sequence).unwrap();
    let steps: Vec<&str> = text
        .split("[[step]]\n")
        .skip(1)
        .map(str::trim_end)
        .collect();
    assert!(
        text.starts_with("format = 1\nname = \"Defaults\"\n"),
        "{text}"
    );
    assert_eq!(
        steps,
        [
            "test = \"memory\"",
            "test = \"all_cores\"",
            "test = \"core_by_core\"",
            "test = \"processor_diagnostic\"",
            "test = \"memory\"",
            "test = \"cooling\"",
            "test = \"processor_and_memory\"",
        ]
    );
    let overnight = to_toml(&Sequence::overnight().duplicate("Mine").unwrap()).unwrap();
    assert!(
        overnight.contains("test = \"core_by_core\"\nrounds = 2\n"),
        "{overnight}"
    );
}

#[test]
fn unknown_and_inapplicable_keys_name_their_path() {
    let (path, message) =
        field_error("format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nbogus = 1\n");
    assert_eq!(path, "step[0].bogus");
    assert!(message.contains("unknown field `bogus`"), "{message}");
    let (path, message) = field_error(
        "format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\n[[step]]\ntest = \
         \"all_cores\"\nrounds = 2\n",
    );
    assert_eq!(path, "step[1].rounds");
    assert_eq!(message, "does not apply to All Cores");
    let (path, _) = field_error("format = 1\nname = \"A\"\nextra = true\n");
    assert_eq!(path, "extra");
    let (path, message) =
        field_error("format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nmemory_threads = 0\n");
    assert_eq!(path, "step[0].memory_threads");
    assert!(message.contains("1 to 8192"), "{message}");
    let (path, _) =
        field_error("format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nmemory_mib = 700\n");
    assert_eq!(path, "step[0].memory_mib");
    let (path, _) = field_error(
        "format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nminutes = 5\nrounds = 2\n",
    );
    assert_eq!(path, "step[0]");
    let (path, message) = field_error(
        "format = 1\nname = \"A\"\n[[step]]\ntest = \"all_cores\"\nload_pattern = \"load_and_idle\"\n",
    );
    assert_eq!(path, "step[0].load_pattern");
    assert_eq!(message, "does not apply to All Cores");
    let (path, _) = field_error("format = 1\nname = \"A\"\n[[step]]\ntest = \"warp\"\n");
    assert_eq!(path, "step[0].test");
}

#[test]
fn malformed_future_and_invalid_files_give_their_errors() {
    assert!(matches!(
        from_toml("format = 1\nname = "),
        Err(ReadError::Syntax(_))
    ));
    assert!(matches!(
        from_toml("name = \"A\"\n"),
        Err(ReadError::NoFormat)
    ));
    assert!(matches!(
        from_toml("format = 2\nname = \"A\"\nnew_key = 1\n"),
        Err(ReadError::Future(2))
    ));
    assert!(matches!(
        from_toml("format = 0\nname = \"A\"\n"),
        Err(ReadError::UnknownFormat(0))
    ));
    assert_eq!(field_error("format = \"1\"\nname = \"A\"\n").0, "format");
    assert_eq!(
        field_error("format = 1\nname = \" \"\n[[step]]\ntest = \"memory\"\n").0,
        "name"
    );
    assert_eq!(field_error("format = 1\nname = \"A\"\n").0, "step");
    assert_eq!(
        field_error("format = 1\nname = \"A\"\nrepeat = 51\n[[step]]\ntest = \"memory\"\n").0,
        "repeat"
    );
    let (path, message) = field_error(
        "format = 1\nname = \"A\"\n[[step]]\ntest = \"memory\"\nuntil_stopped = true\n[[step]]\ntest \
         = \"memory\"\n",
    );
    assert_eq!(path, "step");
    assert!(message.contains("step 1"), "{message}");
}

#[test]
fn files_are_read_with_a_cap_and_written_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("everything.toml");
    save(&path, &everything()).unwrap();
    assert_eq!(load(&path).unwrap(), everything());
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["everything.toml"], "no temporary file is left");

    let large = dir.path().join("large.toml");
    let padding = "#".repeat(usize::try_from(MAX_BYTES).unwrap());
    fs::write(&large, format!("format = 1\nname = \"A\"\n{padding}\n")).unwrap();
    assert!(matches!(load(&large), Err(ReadError::TooLarge)));
    let binary = dir.path().join("binary.toml");
    fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(load(&binary), Err(ReadError::NotText)));
    assert!(matches!(
        load(&dir.path().join("missing.toml")),
        Err(ReadError::Io(_))
    ));
    // A file that does not load is left as it is.
    let broken = dir.path().join("broken.toml");
    fs::write(&broken, "format = 1\nname = ").unwrap();
    assert!(load(&broken).is_err());
    assert_eq!(fs::read_to_string(&broken).unwrap(), "format = 1\nname = ");
}

#[test]
fn a_load_pattern_is_read_written_and_left_out_when_steady() {
    let text = "format = 1\nname = \"A\"\n[[step]]\ntest = \"core_by_core\"\nload_pattern = \
                \"rapid_load_and_idle\"\n";
    let sequence = from_toml(text).unwrap();
    let Options::CoreByCore { cores, .. } = sequence.steps()[0].options() else {
        panic!("{sequence:?}");
    };
    assert_eq!(cores.load, LoadPattern::RapidLoadAndIdle);
    let written = to_toml(&sequence).unwrap();
    assert!(
        written.contains("load_pattern = \"rapid_load_and_idle\""),
        "{written}"
    );
    let steady = to_toml(&Sequence::overnight().duplicate("Mine").unwrap()).unwrap();
    assert!(!steady.contains("load_pattern"), "{steady}");
}
