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

//! The outline of a run from its request and its plans.

use std::time::Duration;

use engine::{
    inventory::{CpuMask, Engine, Inventory},
    sequence::Sequence,
    session::Planned,
    supervisor::FirstError,
};

use super::*;
use crate::{
    demo::Machine,
    settings::TemperatureStop,
    start::{Preferences, StartInput},
};

/// The start, in milliseconds since the Unix epoch.
const STARTED: u64 = 1_796_116_500_000;

/// `input` planned on `machine` as the demo plans it.
fn planned(input: &StartInput, machine: Machine) -> (Request, Planned) {
    let snapshot = machine.snapshot();
    let request = input.request(STARTED);
    let inventory = Inventory::with(std::path::Path::new(crate::config::LIBEXECDIR), Engine::ALL);
    let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let planned = Planned::new(&request, &snapshot, &inventory, &mask);
    (request, planned)
}

fn safety(machine: Machine) -> crate::start::SafetySettings {
    Preferences {
        stop: TemperatureStop::Machine,
        limit_celsius: None,
        stop_on_battery: true,
        first_error: FirstError::GoOn,
    }
    .resolve_on(&machine.snapshot().sensors)
}

#[test]
fn the_quick_check_tells_its_steps_and_its_expected_time() {
    let input = StartInput::sequence(Sequence::quick_check(), safety(Machine::Desktop));
    let (request, planned) = planned(&input, Machine::Desktop);
    let outline = Outline::new(&request, &planned, &Machine::Desktop.snapshot());
    assert!(outline.sequence);
    assert_eq!(outline.started_unix_ms, STARTED);
    let titles: Vec<_> = outline
        .steps
        .iter()
        .map(|step| step.title.as_str())
        .collect();
    assert_eq!(titles, ["All Cores", "Memory"]);
    assert_eq!(outline.steps[0].summary, "10 minutes");
    assert_eq!(outline.steps[0].expected, Some(Duration::from_secs(600)));
    let memory = outline.steps[1].expected.unwrap();
    assert_eq!(outline.expected(), Some(Duration::from_secs(600) + memory));
    assert_eq!(outline.request, Some(request));
}

#[test]
fn a_run_until_stopped_has_no_expected_time() {
    let test = engine::test::Test::default_for(engine::test::Kind::AllCores)
        .with_length(engine::test::Length::UntilStopped)
        .unwrap();
    let input = StartInput::test(test, safety(Machine::Virtual));
    let (request, planned) = planned(&input, Machine::Virtual);
    let outline = Outline::new(&request, &planned, &Machine::Virtual.snapshot());
    assert!(!outline.sequence);
    assert!(outline.map.as_ref().is_some_and(|map| !map.has_clock));
    assert!(outline.steps[0].until_stopped);
    assert_eq!(outline.expected(), None);
}

#[test]
fn preferred_cores_first_ranks_the_cores_where_the_system_ranks_them() {
    let ranked = |machine: Machine, order: engine::test::CoreOrder| {
        let test = engine::test::Test::default_for(engine::test::Kind::CoreByCore);
        let engine::test::Options::CoreByCore {
            size,
            instruction_set,
            cores,
        } = test.options().clone()
        else {
            unreachable!("the options of Core by Core");
        };
        let options = engine::test::Options::CoreByCore {
            size,
            instruction_set,
            cores: engine::test::CoreByCoreOptions { order, ..cores },
        };
        let input = StartInput::test(test.with_options(options).unwrap(), safety(machine));
        let (request, planned) = planned(&input, machine);
        Outline::new(&request, &planned, &machine.snapshot()).steps[0]
            .ranks
            .clone()
    };
    let ranks = ranked(Machine::Desktop, engine::test::CoreOrder::PreferredFirst).unwrap();
    assert_eq!(ranks.len(), 16);
    assert_eq!(
        ranked(Machine::Desktop, engine::test::CoreOrder::InSequence),
        None
    );
    assert_eq!(
        ranked(Machine::Virtual, engine::test::CoreOrder::PreferredFirst),
        None
    );
}

#[test]
fn a_run_known_by_its_setup_tells_its_titles() {
    let input = StartInput::sequence(Sequence::quick_check(), safety(Machine::Desktop));
    let (_, planned) = planned(&input, Machine::Desktop);
    let outline = Outline::of_setup(&planned.info.setup, 7);
    assert!(outline.sequence);
    assert_eq!(outline.steps[1].title, "Memory");
    assert_eq!(outline.expected(), None);
    assert_eq!(outline.started_unix_ms, 7);
}
