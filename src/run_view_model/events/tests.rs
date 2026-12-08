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

use std::collections::{BTreeMap, BTreeSet};

use engine::{
    sequence::OnFailure,
    state::{Setup, StepSetup, Verdict},
    supervisor::{ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, Unit, UnitResult},
    test::{CoreRef, Kind},
};

use super::*;
use crate::run::StepOutline;

fn at(millis: u64, kind: LogKind) -> LogEntry {
    LogEntry {
        at: Duration::from_millis(millis),
        kind,
    }
}

#[test]
fn within_one_second_started_comes_first_and_ended_last() {
    let entries = [
        at(
            4_200,
            LogKind::Throttled {
                duration: Duration::from_secs(14),
            },
        ),
        at(5_000, LogKind::Ended(Verdict::Passed)),
        at(5_100, LogKind::StepFinished { step: 0 }),
        at(5_200, LogKind::Started),
        at(5_300, LogKind::StepSkipped { step: 1 }),
    ];
    let order: Vec<&LogKind> = newest_first(entries.iter().map(|entry| (entry, ())).collect())
        .into_iter()
        .map(|(entry, ())| &entry.kind)
        .collect();
    assert_eq!(
        order,
        [
            &LogKind::Ended(Verdict::Passed),
            &LogKind::StepSkipped { step: 1 },
            &LogKind::StepFinished { step: 0 },
            &LogKind::Started,
            &LogKind::Throttled {
                duration: Duration::from_secs(14)
            },
        ]
    );
}

#[test]
fn a_line_keeps_its_step_after_the_head_of_the_log_was_dropped() {
    let turn = |core| LogKind::TurnEnded {
        core: CoreRef { package: 0, core },
        round: 2,
        failed: false,
    };
    // The lines of step 1, its start dropped, then the end of step 1, a skipped step 2 and the
    // lines of step 3.
    let entries = [
        at(1_000, turn(4)),
        at(2_000, turn(5)),
        at(3_000, LogKind::StepFinished { step: 1 }),
        at(3_000, LogKind::StepSkipped { step: 2 }),
        at(4_000, turn(0)),
    ];
    let lines: Vec<&LogEntry> = entries.iter().collect();
    assert_eq!(steps_of(&lines, Some(3)), [1, 1, 1, 2, 3]);
    // Without a step's line kept, the lines are the current step's.
    assert_eq!(steps_of(&lines[..2], Some(1)), [1, 1]);
    assert_eq!(steps_of(&lines[4..], Some(3)), [3]);
}

#[test]
fn the_lines_of_a_run_are_newest_first_with_their_time_glyph_and_text() {
    let setup = Setup {
        steps: vec![StepSetup {
            kind: Kind::AllCores,
            layout: Some(Layout::Selected {
                cpus: BTreeSet::from([0, 1]),
            }),
        }],
        on_failure: OnFailure::GoOn,
        cpus: vec![0, 1],
        cores: BTreeMap::from([
            (
                0,
                CoreRef {
                    package: 0,
                    core: 0,
                },
            ),
            (
                1,
                CoreRef {
                    package: 0,
                    core: 1,
                },
            ),
        ]),
    };
    let mut state = RunState::new(setup);
    let happened = [
        (0, EventKind::Started),
        (
            2_472_400,
            EventKind::Error(RunError {
                kind: ErrorKind::WrongResult,
                unit: Unit::Cpu(1),
                detail: ErrorDetail::None,
                output: None,
                temperature: None,
                clock_khz: None,
            }),
        ),
        (
            3_600_000,
            EventKind::Ended {
                unit: Unit::Cpu(0),
                result: UnitResult::Passed,
            },
        ),
        (
            3_600_000,
            EventKind::Ended {
                unit: Unit::Cpu(1),
                result: UnitResult::Failed,
            },
        ),
        (3_600_000, EventKind::Finished),
    ];
    for (millis, kind) in happened {
        state.apply(&RunEvent {
            generation: 1,
            at: Duration::from_millis(millis),
            kind,
        });
    }
    let outline = Outline {
        steps: vec![StepOutline {
            kind: Kind::AllCores,
            title: "All Cores".to_owned(),
            summary: String::new(),
            expected: None,
            until_stopped: false,
            cooling_maximum: None,
            ranks: None,
            memory_bytes: None,
            build: None,
            silence: None,
        }],
        ..Outline::default()
    };
    let shown = events(&state, &outline, "All Cores");
    assert_eq!(shown.total, 3);
    let rows = shown.rows;
    let lines: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.time.as_str(), row.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            ("1:00:00", "Ended: failed"),
            ("0:41:12", "CPU 1 (core 1): wrong result"),
            ("0:00:00", "Started All Cores"),
        ]
    );
    assert_eq!((rows[0].glyph, rows[0].tone), (Glyph::Cross, Tone::Error));
    assert_eq!(
        (rows[2].glyph, rows[2].tone),
        (Glyph::Triangle, Tone::Neutral)
    );
}
