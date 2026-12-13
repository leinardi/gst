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

//! A past run as its shared text tells it (ui.md, "Text format"): made from what its result page
//! shows ([`super::finished`]), so the page and the text cannot disagree, with the private values
//! the record kept; [`crate::words::share::text`] lays it out.

use jiff::{Timestamp, ZonedDateTime};

use super::{FinishedInput, errors::Errors, finished};
use crate::{
    run::Past,
    sensor_settings::SensorSettings,
    words::{
        format::{self, TemperatureUnit},
        run::map::Value,
        share::{self as words, Shared, SharedError, SharedSensor},
    },
};

/// `past` as the shared text tells it, in `unit`, its sensors under the user's `names` (rule 5),
/// dated in the zone of `now`.
pub(crate) fn shared(
    past: &Past,
    unit: TemperatureUnit,
    names: &SensorSettings,
    now: &ZonedDateTime,
) -> Shared {
    let started = i64::try_from(past.outline.started_unix_ms)
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH);
    let shown = finished(&FinishedInput {
        title: &past.info.title,
        state: &past.state,
        outline: &past.outline,
        snapshot: &past.snapshot,
        chosen: Value::Clock,
        unit,
        names,
        now,
    });
    let (verdict, sentence) = shown
        .verdict
        .map(|card| (card.title, card.sentence))
        .unwrap_or_default();
    let errors = match shown.errors {
        Errors::Rows(rows) => rows
            .into_iter()
            .map(|row| SharedError {
                title: row.title,
                details: row.shared,
            })
            .collect(),
        Errors::None(_) => Vec::new(),
    };
    let private = past.private.as_ref();
    let frame = past.outline.result.as_ref();
    let machine = frame
        .and_then(|frame| frame.machine.clone())
        .map(|mut machine| {
            machine.serials = private
                .map(|private| {
                    private
                        .modules
                        .iter()
                        .enumerate()
                        .filter_map(|(index, module)| {
                            let serial = module.serial.as_deref()?;
                            let slot = module
                                .slot
                                .clone()
                                .unwrap_or_else(|| words::unnamed_slot(index + 1));
                            Some(words::serial_line(&slot, serial))
                        })
                        .collect()
                })
                .unwrap_or_default();
            machine
        });
    let sensors = shown
        .sections
        .and_then(|sections| sections.statistics)
        .unwrap_or_default()
        .into_iter()
        .map(|row| SharedSensor {
            name: row.name,
            device: row.device,
            minimum: row.minimum,
            average: row.average,
            maximum: row.maximum,
        })
        .collect();
    Shared {
        title: past.info.title.clone(),
        verdict,
        sentence,
        started: format::absolute_date(started, now.time_zone()),
        ran: past
            .state
            .outcome()
            .map(|outcome| outcome.duration)
            .unwrap_or_default(),
        host_name: private.and_then(|private| private.host_name.clone()),
        steps: frame
            .map(|frame| frame.shared_steps.clone())
            .unwrap_or_default(),
        errors,
        cooling: shown.cooling.map(|card| card.shared),
        machine,
        sensors,
    }
}
