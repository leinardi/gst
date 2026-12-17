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

//! The errors section as plain data (ui.md 2066 to 2130): a row per error, oldest first, the wrong
//! words of one pattern test and round together in one row with their bit histogram; built from the
//! run's state and outline without a display; `widgets::ErrorsSection` lays it out.

use engine::{
    driver::ramtest::MemoryError,
    state::{ErrorEntry, Phase, RunState, Verdict},
    supervisor::{Bounds, ErrorDetail, ErrorKind},
};

use crate::{
    run::Outline,
    words::{
        format::{self, TemperatureUnit},
        kinds,
        run::{
            errors::{self as words, CpuPlace, Empty, KernelKind, Row},
            temperature,
        },
        share::{self as share_words, Details},
    },
};

/// A property row's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    /// A value: "CPU 19".
    Text(String),
    /// What stands where nothing is known, drawn as a placeholder: "Not known: no clock
    /// information".
    Placeholder(String),
}

/// A property row of an expanded error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Property {
    /// "Logical CPU".
    pub(crate) title: String,
    /// "CPU 19".
    pub(crate) value: Value,
}

/// The bit histogram of a memory error's row (ui.md 2121 to 2130).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Histogram {
    /// How often each bit position was wrong, by bit.
    pub(crate) counts: [u64; 64],
    /// The accessible label: "Wrong bit positions: bit 14 3 times. …".
    pub(crate) label: String,
}

impl Histogram {
    /// The histogram of these differences.
    fn of(differences: impl IntoIterator<Item = u64>) -> Self {
        let mut counts = [0_u64; 64];
        for difference in differences {
            for bit in words::bits(difference) {
                if let Some(count) = usize::try_from(bit)
                    .ok()
                    .and_then(|bit| counts.get_mut(bit))
                {
                    *count += 1;
                }
            }
        }
        let wrong: Vec<(u32, u64)> = (0..64_u32)
            .rev()
            .zip(counts.iter().rev())
            .filter(|(_, count)| **count > 0)
            .map(|(bit, count)| (bit, *count))
            .collect();
        Self {
            counts,
            label: words::histogram_label(&wrong),
        }
    }
}

/// One error's row: an expander with its title, subtitle and properties.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ErrorRow {
    /// "CPU 19 (core 3, second thread): wrong result after 41 min 12 s".
    pub(crate) title: String,
    /// "Size 128K, AVX2. 90.3 °C, 3.70 GHz.".
    pub(crate) subtitle: String,
    /// The rows it opens into.
    pub(crate) properties: Vec<Property>,
    /// Below the rows of a memory error, its bit histogram.
    pub(crate) histogram: Option<Histogram>,
    /// What the shared text tells under its title.
    pub(crate) shared: Details,
}

/// The section's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Errors {
    /// No error: the empty card's sentence.
    None(String),
    /// The rows, oldest first.
    Rows(Vec<ErrorRow>),
}

/// What the errors are made from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ErrorsInput<'run> {
    /// The run's state.
    pub(crate) state: &'run RunState,
    /// Its outline.
    pub(crate) outline: &'run Outline,
    /// The temperature unit.
    pub(crate) unit: TemperatureUnit,
}

/// The errors section of `input`'s run.
pub(crate) fn errors(input: &ErrorsInput<'_>) -> Errors {
    let (entries, _dropped) = input.state.errors();
    if entries.is_empty() {
        let when = match input.state.phase() {
            Phase::Done
                if input
                    .state
                    .outcome()
                    .is_some_and(|outcome| outcome.verdict == Verdict::Passed) =>
            {
                Empty::Passed
            }
            Phase::Done => Empty::Ended,
            Phase::Preparing | Phase::Running | Phase::Stopping => Empty::Live,
        };
        return Errors::None(words::none(when));
    }
    let mut rows = Vec::with_capacity(entries.len());
    let mut group: Vec<(&ErrorEntry, &MemoryError)> = Vec::new();
    for entry in entries {
        if let ErrorDetail::Memory(error) = &entry.error.detail {
            if group
                .first()
                .is_some_and(|(_, first)| (first.test, first.round) != (error.test, error.round))
            {
                rows.push(memory_row(&group));
                group.clear();
            }
            group.push((entry, error));
            continue;
        }
        if !group.is_empty() {
            rows.push(memory_row(&group));
            group.clear();
        }
        rows.push(match &entry.error.detail {
            ErrorDetail::Kernel { counter, by } => kernel_row(entry, counter, *by),
            ErrorDetail::None
            | ErrorDetail::Code(_)
            | ErrorDetail::Signal(_)
            | ErrorDetail::Exit(_)
            | ErrorDetail::Diagnostic { .. }
            | ErrorDetail::Memory(_) => processor_row(entry, input),
        });
    }
    if !group.is_empty() {
        rows.push(memory_row(&group));
    }
    Errors::Rows(rows)
}

/// A property with a value.
fn text(row: Row, value: String) -> Property {
    Property {
        title: words::row(row),
        value: Value::Text(value),
    }
}

/// Where a processor error happened: its CPU's core, thread and kind of core, as far as the
/// outline's map tells.
fn place(cpu: u32, input: &ErrorsInput<'_>) -> CpuPlace {
    let found = input
        .outline
        .map
        .as_ref()
        .and_then(|frame| frame.layout.cells().find(|(_, cell)| cell.cpu == cpu));
    match found {
        Some((core_box, cell)) => CpuPlace {
            cpu,
            core: core_box.core.core,
            thread: cell.thread,
            kind: core_box.kind,
        },
        None => CpuPlace {
            cpu,
            core: input
                .state
                .setup()
                .cores
                .get(&cpu)
                .map_or(cpu, |core| core.core),
            thread: None,
            kind: None,
        },
    }
}

/// A processor error's row (ui.md 2078 to 2100).
fn processor_row(entry: &ErrorEntry, input: &ErrorsInput<'_>) -> ErrorRow {
    let error = &entry.error;
    let cpu = entry.cpus.first().copied().unwrap_or_default();
    let place = place(cpu, input);
    let step = input.outline.steps.get(entry.step);
    let after = entry.into_step;
    let silence = step
        .and_then(|step| step.silence)
        .unwrap_or_else(|| Bounds::DEFAULT.mlucas_watchdog(entry.fft_kilo.unwrap_or(u32::MAX)));
    let set = step.and_then(|step| step.build).map(kinds::build);
    let size = entry.fft_kilo.map(|kilo| format!("{kilo}K"));
    let reading = entry
        .temperature
        .map(|millidegrees| temperature(millidegrees, input.unit));
    let subtitle = match &error.detail {
        ErrorDetail::Diagnostic { test, .. } => words::diagnostic_subtitle(test, None),
        ErrorDetail::None
        | ErrorDetail::Code(_)
        | ErrorDetail::Signal(_)
        | ErrorDetail::Exit(_)
        | ErrorDetail::Memory(_)
        | ErrorDetail::Kernel { .. } => {
            words::processor_subtitle(size.as_deref(), set, reading.as_deref(), entry.clock_khz)
        }
    };
    let mut properties = vec![
        text(Row::LogicalCpu, words::logical_cpu(cpu)),
        text(
            Row::PhysicalCore,
            words::physical_core(place.core, place.thread),
        ),
    ];
    if let Some(kind) = place.kind {
        properties.push(text(Row::KindOfCore, words::kind_of_core(kind)));
    }
    properties.push(text(Row::TimeIntoTest, format::duration(after)));
    if let ErrorDetail::Diagnostic { test, .. } = &error.detail {
        properties.push(text(Row::DiagnosticTest, test.clone()));
    } else {
        if let Some(size) = size {
            properties.push(text(Row::ComputationSize, size));
        }
        if let Some(set) = set {
            properties.push(text(Row::InstructionSet, set.to_owned()));
        }
    }
    properties.push(Property {
        title: words::row(Row::Temperature),
        value: reading.map_or_else(
            || Value::Placeholder(words::no_temperature()),
            // The supervisor stamps an error with the processor's temperature, not its core's.
            |reading| Value::Text(words::temperature_row(&reading, false)),
        ),
    });
    properties.push(Property {
        title: words::row(Row::Clock),
        value: entry.clock_khz.map_or_else(
            || Value::Placeholder(words::no_clock()),
            |khz| Value::Text(words::clock(khz)),
        ),
    });
    match (error.kind, &error.detail) {
        (ErrorKind::Crash, ErrorDetail::Signal(signal)) => {
            properties.push(text(Row::Signal, words::signal_name(*signal)));
        }
        (ErrorKind::Hang, _) => properties.push(text(Row::NoProgressFor, words::silence(silence))),
        _ => {}
    }
    ErrorRow {
        title: words::processor_title(&place, error.kind, after, &error.detail, silence),
        shared: Details::Line(subtitle.clone()),
        subtitle,
        properties,
        histogram: None,
    }
}

/// The row of the wrong words of one pattern test and round (ui.md 2102 to 2117): the first one's
/// properties, the bits of all of them.
fn memory_row(group: &[(&ErrorEntry, &MemoryError)]) -> ErrorRow {
    let Some((entry, first)) = group.first() else {
        return ErrorRow {
            title: String::new(),
            subtitle: String::new(),
            properties: Vec::new(),
            histogram: None,
            shared: Details::None,
        };
    };
    let round = first.round + 1;
    let mut bits: Vec<u32> = group
        .iter()
        .flat_map(|(_, error)| words::bits(error.difference))
        .collect();
    bits.sort_unstable_by(|left, right| right.cmp(left));
    bits.dedup();
    let count = u64::try_from(group.len()).unwrap_or(u64::MAX);
    ErrorRow {
        title: words::memory_title(count, first.test, round),
        subtitle: words::memory_subtitle(entry.into_step, &bits),
        properties: vec![
            text(Row::Address, words::address(first.address)),
            text(Row::Expected, words::word(first.expected)),
            text(Row::Read, words::word(first.actual)),
            text(
                Row::BitsThatDiffer,
                words::memory_bits(&words::bits(first.difference)),
            ),
            text(Row::SecondRead, words::second_read(first.reread_kind)),
            text(Row::PatternTest, words::pattern_round(first.test, round)),
            // The worker counts its threads from 0, the row from 1.
            text(Row::Thread, words::memory_thread(first.thread + 1)),
        ],
        histogram: Some(Histogram::of(
            group.iter().map(|(_, error)| error.difference),
        )),
        shared: Details::Labelled(
            share_words::memory_labels()
                .into_iter()
                .zip([
                    words::address(first.address),
                    words::word(first.expected),
                    words::word(first.actual),
                    words::memory_bits(&words::bits(first.difference)),
                    share_words::second_read(first.reread_kind),
                ])
                .collect(),
        ),
    }
}

/// An error the kernel counted (ui.md 2119 to 2125).
fn kernel_row(entry: &ErrorEntry, counter: &str, by: u64) -> ErrorRow {
    let kind = KernelKind::of(counter);
    ErrorRow {
        title: words::kernel_title(by, kind),
        subtitle: words::kernel_subtitle(entry.into_step),
        properties: vec![
            text(Row::Kind, words::kernel_kind(kind)),
            text(Row::Count, format::integer(by)),
        ],
        histogram: None,
        shared: Details::None,
    }
}

/// The short text of an error, for the events and the graph's marks: "CPU 19 (core 3): wrong
/// result".
pub(crate) fn short(entry: &ErrorEntry, state: &RunState) -> String {
    match &entry.error.detail {
        ErrorDetail::Memory(error) => words::memory_short(1, error.test),
        ErrorDetail::Kernel { counter, by } => words::kernel_short(*by, KernelKind::of(counter)),
        ErrorDetail::None
        | ErrorDetail::Code(_)
        | ErrorDetail::Signal(_)
        | ErrorDetail::Exit(_)
        | ErrorDetail::Diagnostic { .. } => {
            let cpu = entry.cpus.first().copied().unwrap_or_default();
            let core = state.setup().cores.get(&cpu).map_or(cpu, |core| core.core);
            let kind = if entry.error.kind == ErrorKind::Memory {
                ErrorKind::WrongResult
            } else {
                entry.error.kind
            };
            words::processor_short(cpu, core, kind)
        }
    }
}

#[cfg(test)]
mod tests;
