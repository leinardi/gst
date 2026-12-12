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

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use engine::{
    driver::ramtest::Reread,
    sequence::OnFailure,
    state::{Layout, Setup, StepSetup},
    supervisor::{EventKind, RunError, RunEvent, Unit, UnitResult},
    test::{CoreRef, Kind, Pattern},
};
use machine::features::MlucasBuild;

use super::*;
use crate::{run::StepOutline, run_view_model::map::MapFrame};

fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// Eight cores of two threads: CPU n and n + 8 on core n.
fn setup(kind: Kind, layout: Layout) -> Setup {
    Setup {
        steps: vec![StepSetup {
            kind,
            layout: Some(layout),
        }],
        on_failure: OnFailure::GoOn,
        cpus: (0..16).collect(),
        cores: (0..16)
            .map(|cpu| {
                (
                    cpu,
                    CoreRef {
                        package: 0,
                        core: cpu % 8,
                    },
                )
            })
            .collect(),
    }
}

fn all_cores() -> Setup {
    setup(
        Kind::AllCores,
        Layout::Selected {
            cpus: (0..16).collect(),
        },
    )
}

fn memory() -> Setup {
    setup(
        Kind::Memory,
        Layout::Memory {
            threads: 4,
            rounds: Some(4),
            patterns: Vec::new(),
        },
    )
}

fn outline(build: Option<MlucasBuild>, silence: Option<Duration>) -> Outline {
    Outline {
        steps: vec![StepOutline {
            kind: Kind::AllCores,
            title: "All Cores".to_owned(),
            summary: String::new(),
            expected: None,
            until_stopped: true,
            cooling_maximum: None,
            ranks: None,
            memory_bytes: None,
            build,
            silence,
        }],
        sequence: false,
        started_unix_ms: 0,
        request: None,
        map: Some(Arc::new(MapFrame::synthetic(1, 8))),
        cards: None,
        graph: None,
        result: None,
        sensors: None,
    }
}

fn run(setup: Setup, events: Vec<(u64, EventKind)>) -> RunState {
    let mut state = RunState::new(setup);
    for (at, kind) in events {
        state.apply(&RunEvent {
            generation: 1,
            at: secs(at),
            kind,
        });
    }
    state
}

fn cpu_error(cpu: u32, kind: ErrorKind, detail: ErrorDetail) -> EventKind {
    EventKind::Error(RunError {
        kind,
        unit: Unit::Cpu(cpu),
        detail,
        output: None,
        temperature: Some(90_300),
        clock_khz: Some(3_700_000),
    })
}

fn wrong_word(pattern: Pattern, round: u64, difference: u64) -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::Memory,
        unit: Unit::Memory,
        detail: ErrorDetail::Memory(Box::new(MemoryError {
            test: pattern,
            thread: 3,
            round,
            address: 0x7f3a_5c2e_1040,
            source: None,
            expected: u64::MAX,
            actual: u64::MAX ^ difference,
            difference,
            reread: u64::MAX,
            reread_kind: Reread::Correct,
        })),
        output: None,
        temperature: None,
        clock_khz: None,
    })
}

fn rows(state: &RunState, outline: &Outline) -> Vec<ErrorRow> {
    let input = ErrorsInput {
        state,
        outline,
        unit: TemperatureUnit::Celsius,
    };
    match errors(&input) {
        Errors::Rows(rows) => rows,
        Errors::None(sentence) => panic!("no errors: {sentence}"),
    }
}

fn properties(row: &ErrorRow) -> Vec<(&str, &str)> {
    row.properties
        .iter()
        .map(|property| match &property.value {
            Value::Text(value) | Value::Placeholder(value) => {
                (property.title.as_str(), value.as_str())
            }
        })
        .collect()
}

#[test]
fn without_errors_the_card_tells_whether_the_run_passed() {
    let live = run(all_cores(), vec![(0, EventKind::Started)]);
    let none = |state: &RunState| {
        errors(&ErrorsInput {
            state,
            outline: &outline(None, None),
            unit: TemperatureUnit::Celsius,
        })
    };
    assert_eq!(
        none(&live),
        Errors::None(
            "None so far. Every worker checks its results against known answers.".to_owned()
        )
    );
    let mut events = vec![(0, EventKind::Started)];
    events.extend((0..16).map(|cpu| {
        (
            60,
            EventKind::Ended {
                unit: Unit::Cpu(cpu),
                result: UnitResult::Passed,
            },
        )
    }));
    events.push((60, EventKind::Finished));
    assert_eq!(
        none(&run(all_cores(), events)),
        Errors::None("None. Every result matched its known answer.".to_owned())
    );
}

#[test]
fn a_wrong_result_names_its_cpu_size_and_instruction_set() {
    let state = run(
        all_cores(),
        vec![
            (0, EventKind::Started),
            (
                1,
                EventKind::EngineStarted {
                    unit: Unit::Cpu(11),
                    pid: 100,
                    fft_kilo: Some(128),
                },
            ),
            (
                2472,
                cpu_error(
                    11,
                    ErrorKind::WrongResult,
                    ErrorDetail::Code("ERR_CARRY".to_owned()),
                ),
            ),
        ],
    );
    let rows = rows(&state, &outline(Some(MlucasBuild::Avx2), Some(secs(30))));
    let [row] = rows.as_slice() else {
        panic!("one row: {rows:?}");
    };
    assert_eq!(
        row.title,
        "CPU 11 (core 3, second thread): wrong result after 41 min 12 s"
    );
    assert_eq!(row.subtitle, "Size 128K, AVX2. 90.3 °C, 3.70 GHz.");
    assert_eq!(
        properties(row),
        [
            ("Logical CPU", "CPU 11"),
            ("Physical core", "Core 3, second thread"),
            ("Time into the test", "41 min 12 s"),
            ("Computation size", "128K"),
            ("Instruction set", "AVX2"),
            ("Temperature", "90.3 °C, package"),
            ("Clock", "3.70 GHz"),
        ]
    );
    assert_eq!(row.histogram, None);
}

#[test]
fn a_crash_names_its_signal_and_a_hang_its_silence() {
    let state = run(
        all_cores(),
        vec![
            (0, EventKind::Started),
            (
                2706,
                cpu_error(5, ErrorKind::Crash, ErrorDetail::Signal(11)),
            ),
            (2400, cpu_error(2, ErrorKind::Hang, ErrorDetail::None)),
        ],
    );
    let rows = rows(&state, &outline(Some(MlucasBuild::Avx2), Some(secs(30))));
    assert_eq!(
        rows[0].title,
        "CPU 5 (core 5, first thread): worker crashed after 45 min 06 s (segmentation fault)"
    );
    assert_eq!(rows[0].subtitle, "AVX2. 90.3 °C, 3.70 GHz.");
    assert!(properties(&rows[0]).contains(&("Signal", "segmentation fault")));
    assert_eq!(
        rows[1].title,
        "CPU 2 (core 2, first thread): worker hung after 40 min (no progress for 30 s)"
    );
    assert!(properties(&rows[1]).contains(&("No progress for", "30 s")));
}

#[test]
fn without_readings_the_rows_hold_placeholders() {
    let mut error = cpu_error(0, ErrorKind::WrongResult, ErrorDetail::None);
    if let EventKind::Error(run_error) = &mut error {
        run_error.temperature = None;
        run_error.clock_khz = None;
    }
    let state = run(all_cores(), vec![(0, EventKind::Started), (60, error)]);
    let rows = rows(&state, &outline(None, None));
    let row = &rows[0];
    assert_eq!(row.subtitle, "");
    let placeholders: Vec<&Property> = row
        .properties
        .iter()
        .filter(|property| matches!(property.value, Value::Placeholder(_)))
        .collect();
    assert_eq!(placeholders.len(), 2);
    assert_eq!(
        placeholders[0].value,
        Value::Placeholder("Not measured: no temperature sensor".to_owned())
    );
}

#[test]
fn the_wrong_words_of_a_pattern_and_round_share_a_row_and_a_histogram() {
    let state = run(
        memory(),
        vec![
            (0, EventKind::Started),
            (252, wrong_word(Pattern::MovingInversions, 1, 1 << 14)),
            (
                253,
                wrong_word(Pattern::MovingInversions, 1, 1 << 14 | 1 << 3),
            ),
            (254, wrong_word(Pattern::MovingInversions, 1, 1 << 14)),
            (300, wrong_word(Pattern::MovingInversions, 2, 1 << 63)),
        ],
    );
    let rows = rows(&state, &outline(None, None));
    assert_eq!(rows.len(), 2);
    let first = &rows[0];
    assert_eq!(
        first.title,
        "Memory: 3 errors in “Moving inversions”, round 2"
    );
    assert_eq!(
        first.subtitle,
        "First after 4 min 12 s. Bit 14, bit 3. The test cannot tell which module holds the address."
    );
    assert_eq!(
        properties(first),
        [
            ("Address", "0x7f3a5c2e1040"),
            ("Expected", "0xffffffffffffffff"),
            ("Read", "0xffffffffffffbfff"),
            ("Bits that differ", "bit 14"),
            ("Second read", "Correct: the error did not repeat"),
            ("Pattern test", "Moving inversions, round 2"),
            ("Thread", "Memory thread 4"),
        ]
    );
    let histogram = first.histogram.as_ref().unwrap();
    assert_eq!((histogram.counts[14], histogram.counts[3]), (3, 1));
    assert_eq!(histogram.counts.iter().sum::<u64>(), 4);
    assert_eq!(
        histogram.label,
        "Wrong bit positions: bit 14 3 times and bit 3 1 time. Bit 63 on the left, bit 0 on the right."
    );
    assert_eq!(
        rows[1].title,
        "Memory: 1 error in “Moving inversions”, round 3"
    );
}

#[test]
fn an_error_the_kernel_counted_has_its_kind_and_count() {
    let state = run(
        all_cores(),
        vec![
            (0, EventKind::Started),
            (
                600,
                EventKind::Error(RunError {
                    kind: ErrorKind::ReportedByKernel,
                    unit: Unit::Machine,
                    detail: ErrorDetail::Kernel {
                        counter: "machine check".to_owned(),
                        by: 1,
                    },
                    output: None,
                    temperature: None,
                    clock_khz: None,
                }),
            ),
        ],
    );
    let rows = rows(&state, &outline(None, None));
    assert_eq!(rows[0].title, "Reported by the kernel: 1 machine check");
    assert_eq!(
        rows[0].subtitle,
        "Counted during the run, 10 min in. The kernel does not say which core."
    );
    assert_eq!(
        properties(&rows[0]),
        [("Kind", "Machine check"), ("Count", "1")]
    );
}

#[test]
fn a_diagnostic_failure_names_its_test() {
    let state = run(
        setup(
            Kind::ProcessorDiagnostic,
            Layout::Selected {
                cpus: BTreeSet::from([4]),
            },
        ),
        vec![
            (0, EventKind::Started),
            (
                300,
                EventKind::Error(RunError {
                    kind: ErrorKind::DiagnosticFailure,
                    unit: Unit::Diagnostic,
                    detail: ErrorDetail::Diagnostic {
                        test: "FMA3, double precision, 256-bit".to_owned(),
                        cpus: vec![4],
                    },
                    output: None,
                    temperature: None,
                    clock_khz: None,
                }),
            ),
        ],
    );
    let rows = rows(&state, &outline(Some(MlucasBuild::Avx2), None));
    assert_eq!(
        rows[0].title,
        "CPU 4 (core 4, first thread): diagnostic test failed after 5 min"
    );
    assert_eq!(rows[0].subtitle, "FMA3, double precision, 256-bit.");
    assert!(properties(&rows[0]).contains(&("Diagnostic test", "FMA3, double precision, 256-bit")));
    assert!(
        !properties(&rows[0])
            .iter()
            .any(|(title, _)| *title == "Computation size")
    );
}

#[test]
fn the_short_texts_name_the_cpu_and_core() {
    let state = run(
        all_cores(),
        vec![
            (0, EventKind::Started),
            (60, cpu_error(11, ErrorKind::WrongResult, ErrorDetail::None)),
        ],
    );
    let (entries, _) = state.errors();
    assert_eq!(short(&entries[0], &state), "CPU 11 (core 3): wrong result");
}
