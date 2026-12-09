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
//! A start, the same for the window and the harness (ui.md, "Warnings before a start"): what runs,
//! with the safety settings in force, made into the engine's request and given the warnings that
//! apply on the machine. The window fills a [`StartInput`] from a setup page or a sequence and the
//! preferences, the harness from its arguments; both call [`prepare`] with the conditions of
//! `machine_source::gather`.

use std::collections::BTreeMap;

use engine::{
    inventory::CpuMask,
    plan::{self, Plan, Span, Unavailable},
    record::Origin,
    safety::{self, TemperaturePreference, Warning},
    sequence::{OnFailure, Sequence},
    session::{Request, SensorChoice},
    supervisor::FirstError,
    test::{Kind, Test},
};

use crate::{config, machine_source::Facts, settings::TemperatureStop};

/// What a start runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Startable {
    /// A test on its own.
    Test(Test),
    /// A sequence, built in or the user's.
    Sequence(Sequence),
}

/// The safety settings in force, concrete: the window resolves the temperature stop that was never
/// set against the machine before it fills them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SafetySettings {
    /// The temperature stop.
    pub(crate) temperature: TemperaturePreference,
    /// "Stop When Switched to Battery".
    pub(crate) stop_on_battery: bool,
    /// "When an Error Is Found".
    pub(crate) first_error: FirstError,
}

/// The safety preferences as the window stores them, the temperature stop possibly never set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Preferences {
    /// The temperature stop.
    pub(crate) stop: TemperatureStop,
    /// The user's stop temperature, in degrees Celsius, if they set one.
    pub(crate) limit_celsius: Option<f64>,
    /// "Stop When Switched to Battery".
    pub(crate) stop_on_battery: bool,
    /// "When an Error Is Found".
    pub(crate) first_error: FirstError,
}

impl Preferences {
    /// The settings in force on the machine of `facts`: a temperature stop never set is on where
    /// the processor reports a limit and off where it does not (ui.md 1337 to 1346).
    pub(crate) fn resolve(&self, facts: &Facts) -> SafetySettings {
        self.resolve_on(&facts.snapshot.sensors)
    }

    /// The same on a machine whose sensors are `sensors`.
    pub(crate) fn resolve_on(&self, sensors: &machine::sensors::Sensors) -> SafetySettings {
        let reported = safety::reported_limit(sensors, &plan::processor_temperatures(sensors));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a limit of 50 to 110 °C in millidegrees is far inside an i64"
        )]
        let user_limit = self
            .limit_celsius
            .map(|celsius| (celsius * 1000.0).round() as i64);
        SafetySettings {
            temperature: TemperaturePreference {
                enabled: self.stop.enabled(reported),
                user_limit,
            },
            stop_on_battery: self.stop_on_battery,
            first_error: self.first_error,
        }
    }
}

/// What a start asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartInput {
    /// The test or the sequence.
    pub(crate) what: Startable,
    /// Where the run comes from, kept in its record.
    pub(crate) origin: Origin,
    /// The safety settings.
    pub(crate) safety: SafetySettings,
    /// What every step runs for instead of its own length: only the harness sets it.
    pub(crate) span: Option<Span>,
    /// The user's pins and derived pair.
    pub(crate) sensors: SensorChoice,
}

impl StartInput {
    /// A test started from its setup page.
    pub(crate) fn test(test: Test, safety: SafetySettings) -> Self {
        Self {
            origin: Origin::Test(test.kind()),
            what: Startable::Test(test),
            safety,
            span: None,
            sensors: SensorChoice::default(),
        }
    }

    /// A sequence: a built-in one with its own origin, the user's as one of theirs.
    pub(crate) fn sequence(sequence: Sequence, safety: SafetySettings) -> Self {
        Self {
            origin: sequence
                .built_in()
                .map_or(Origin::Sequence, Origin::BuiltIn),
            what: Startable::Sequence(sequence),
            safety,
            span: None,
            sensors: SensorChoice::default(),
        }
    }

    /// The same start with every step running for `span` instead (the harness's short runs).
    pub(crate) fn with_span(self, span: Option<Span>) -> Self {
        Self { span, ..self }
    }

    /// The same start with the user's pins and derived pair.
    #[expect(
        dead_code,
        reason = "the window and the harness pass the sensor settings in M6a task 5"
    )]
    pub(crate) fn with_sensors(self, sensors: SensorChoice) -> Self {
        Self { sensors, ..self }
    }

    /// The steps, once each: a test, or a sequence's list without its repeats.
    fn steps(&self) -> &[Test] {
        match &self.what {
            Startable::Test(test) => std::slice::from_ref(test),
            Startable::Sequence(sequence) => sequence.steps(),
        }
    }

    /// The engine's request, started at `started_unix_ms`.
    pub(crate) fn request(&self, started_unix_ms: u64) -> Request {
        let (title, tests, on_failure) = match &self.what {
            Startable::Test(test) => (test.kind().to_string(), vec![test.clone()], OnFailure::GoOn),
            Startable::Sequence(sequence) => (
                sequence.name().to_owned(),
                sequence.runs().cloned().collect(),
                sequence.on_failure(),
            ),
        };
        Request {
            title,
            tests,
            on_failure,
            first_error: self.safety.first_error,
            temperature: self.safety.temperature,
            stop_on_battery: self.safety.stop_on_battery,
            span: self.span.clone(),
            started_unix_ms,
            versions: BTreeMap::from([("gst".to_owned(), config::VERSION.to_owned())]),
            origin: self.origin,
            sensors: self.sensors.clone(),
        }
    }
}

/// A start made ready: the engine's request and the warnings that apply.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Prepared {
    /// What the engine runs.
    pub(crate) request: Request,
    /// The warnings, in the order ui.md lists them.
    pub(crate) warnings: Vec<Warning>,
}

impl Prepared {
    /// The line the harness prints and the window logs: `{"prepared": {...}}`.
    pub(crate) fn json_line(&self) -> serde_json::Value {
        serde_json::json!({
            "prepared": {
                "request": &self.request,
                "warnings": &self.warnings,
            }
        })
    }

    /// Whether another run holds the lock: nothing may start then (rule 20).
    pub(crate) fn already_running(&self) -> bool {
        self.warnings.contains(&Warning::AlreadyRunning)
    }
}

/// The logical CPUs GST may use on the machine of `facts`: all of them when the affinity could
/// not be read, so that the run itself finds out.
pub(crate) fn mask(facts: &Facts) -> CpuMask {
    facts.mask.clone().unwrap_or_else(|| {
        CpuMask::new(
            facts
                .snapshot
                .topology
                .cpus
                .iter()
                .map(|cpu| cpu.id)
                .collect(),
        )
    })
}

/// Whether the test, or a step of the sequence that runs on this machine, tests the memory: the
/// warning about little free memory applies only then (ui.md 1162).
pub(crate) fn tests_memory(input: &StartInput, facts: &Facts) -> bool {
    let mask = mask(facts);
    input.steps().iter().any(|test| {
        matches!(test.kind(), Kind::Memory | Kind::ProcessorAndMemory)
            && Plan::new(test, &facts.snapshot, &facts.inventory, &mask).is_ok()
    })
}

/// The warnings of `input` under `conditions`, whose `tests_memory` is decided here.
pub(crate) fn warnings(
    input: &StartInput,
    facts: &Facts,
    conditions: &safety::Conditions,
) -> Vec<Warning> {
    safety::warnings(&safety::Conditions {
        tests_memory: tests_memory(input, facts),
        ..conditions.clone()
    })
}

/// Why no step of `input` can run on the machine of `facts`, the reason of its first step as
/// `Planned::refused` gives it; `None` when one can. Only the steps are planned, without the run's
/// information, so a page can ask at each edit.
pub(crate) fn refused(input: &StartInput, facts: &Facts) -> Option<Unavailable> {
    let mask = mask(facts);
    let mut first = None;
    for test in input.steps() {
        match Plan::new(test, &facts.snapshot, &facts.inventory, &mask) {
            Ok(_) => return None,
            Err(reason) => {
                first.get_or_insert(reason);
            }
        }
    }
    first
}

/// Makes `input` ready on the machine of `facts` under `conditions`, started at
/// `started_unix_ms`. It plans every step, so it runs off the main thread.
pub(crate) fn prepare(
    input: &StartInput,
    facts: &Facts,
    conditions: &safety::Conditions,
    started_unix_ms: u64,
) -> Prepared {
    Prepared {
        request: input.request(started_unix_ms),
        warnings: warnings(input, facts, conditions),
    }
}
