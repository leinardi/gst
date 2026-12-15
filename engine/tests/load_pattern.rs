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

//! The load pattern's schedule: its windows, its boundaries, the next switch and the idle between
//! two moments; and the option, which a test, a record or a file from before it reads as "Steady".

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::time::Duration;

use engine::{
    schedule::{At, MAX_IDLE, MIN_LOAD, Phase, Schedule, ScheduleError},
    test::{CoreByCoreOptions, LoadPattern},
};

const fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

#[test]
fn the_patterns_are_corecycler_s() {
    assert_eq!(LoadPattern::Steady.schedule(), None);
    let load_and_idle = LoadPattern::LoadAndIdle.schedule().unwrap();
    assert_eq!(
        (load_and_idle.load(), load_and_idle.idle()),
        (ms(10_000), ms(1_000))
    );
    let rapid = LoadPattern::RapidLoadAndIdle.schedule().unwrap();
    assert_eq!((rapid.load(), rapid.idle()), (ms(500), ms(500)));
    for pattern in LoadPattern::ALL {
        if let Some(schedule) = pattern.schedule() {
            assert_eq!(
                Schedule::new(schedule.load(), schedule.idle()),
                Ok(schedule),
                "{pattern:?}"
            );
        }
    }
}

#[test]
fn a_schedule_out_of_bounds_is_refused() {
    assert_eq!(
        Schedule::new(MIN_LOAD.checked_sub(ms(1)).unwrap(), ms(100)),
        Err(ScheduleError::LoadTooShort(
            MIN_LOAD.checked_sub(ms(1)).unwrap()
        ))
    );
    assert_eq!(
        Schedule::new(MIN_LOAD, Duration::ZERO),
        Err(ScheduleError::IdleOutOfRange(Duration::ZERO))
    );
    assert_eq!(
        Schedule::new(MIN_LOAD, MAX_IDLE + ms(1)),
        Err(ScheduleError::IdleOutOfRange(MAX_IDLE + ms(1)))
    );
    assert!(Schedule::new(MIN_LOAD, MAX_IDLE).is_ok());
}

#[test]
fn every_moment_has_its_window_and_its_next_switch() {
    let schedule = Schedule::new(ms(300), ms(100)).unwrap();
    let at = |millis| schedule.at(ms(millis));
    let expect = |phase, window, next| At {
        phase,
        window,
        next_switch: ms(next),
    };
    // The epoch opens a load window; the idle window starts where the load ends, and the next
    // cycle where the idle ends.
    assert_eq!(at(0), expect(Phase::Load, 0, 300));
    assert_eq!(at(299), expect(Phase::Load, 0, 300));
    assert_eq!(at(300), expect(Phase::Idle, 0, 400));
    assert_eq!(at(399), expect(Phase::Idle, 0, 400));
    assert_eq!(at(400), expect(Phase::Load, 1, 700));
    assert_eq!(at(4_350), expect(Phase::Idle, 10, 4_400));
    // A nanosecond before a boundary is still the window before it.
    assert_eq!(
        schedule
            .at(ms(300).checked_sub(Duration::from_nanos(1)).unwrap())
            .phase,
        Phase::Load
    );
}

#[test]
fn the_idle_between_two_moments_counts_each_window_once() {
    let schedule = Schedule::new(ms(300), ms(100)).unwrap();
    let idle = |from, to| schedule.idle_between(ms(from), ms(to));
    assert_eq!(idle(0, 300), Duration::ZERO);
    assert_eq!(idle(0, 400), ms(100));
    assert_eq!(idle(350, 380), ms(30));
    assert_eq!(idle(350, 750), ms(100));
    assert_eq!(idle(0, 4_000), ms(1_000));
    assert_eq!(idle(100, 4_100), ms(1_000));
    // Split anywhere, the parts add up to the whole.
    for cut in (0..=1_200).step_by(37) {
        assert_eq!(idle(0, cut) + idle(cut, 1_200), idle(0, 1_200), "{cut}");
    }
    // An interval that does not go forward has no idle.
    assert_eq!(idle(700, 350), Duration::ZERO);
}

#[test]
fn options_from_before_the_load_pattern_read_as_steady_and_steady_is_not_written() {
    // Options as written before the load pattern: every key but `load`.
    let old = serde_json::to_string(&CoreByCoreOptions::default()).unwrap();
    assert!(!old.contains("load"), "{old}");
    let options: CoreByCoreOptions = serde_json::from_str(&old).unwrap();
    assert_eq!(options.load, LoadPattern::Steady);
    assert_eq!(serde_json::to_string(&options).unwrap(), old);
    let patterned = CoreByCoreOptions {
        load: LoadPattern::LoadAndIdle,
        ..options
    };
    let text = serde_json::to_string(&patterned).unwrap();
    assert!(text.contains(r#""load":"load_and_idle""#), "{text}");
    assert_eq!(
        serde_json::from_str::<CoreByCoreOptions>(&text).unwrap(),
        patterned
    );
}

#[test]
fn a_turn_s_pauses_round_trip_and_a_turn_from_before_has_none() {
    use engine::supervisor::{EventKind, LoadIdle};
    let turn = EventKind::TurnEnded {
        round: 0,
        core: engine::test::CoreRef {
            package: 0,
            core: 3,
        },
        cpus: vec![3],
        completed: true,
        load: Some(LoadIdle {
            pattern: LoadPattern::LoadAndIdle,
            pauses: 17,
        }),
    };
    let text = serde_json::to_string(&turn).unwrap();
    assert_eq!(serde_json::from_str::<EventKind>(&text).unwrap(), turn);
    let old =
        r#"{"turn_ended":{"round":0,"core":{"package":0,"core":3},"cpus":[3],"completed":true}}"#;
    let EventKind::TurnEnded { load, .. } = serde_json::from_str(old).unwrap() else {
        panic!("{old}");
    };
    assert_eq!(load, None);
}
