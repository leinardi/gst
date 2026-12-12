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

//! Reading a past run back: the journal's valid prefix, checked event by event before any reducer
//! sees it ([`validate_events`]), and `samples.csv` by column identity. A record is untrusted
//! input: a file cut short, edited or written by a broken writer ends its usable prefix where it
//! stops making sense, and nothing in it can make a reader allocate without bound.

use std::{
    collections::BTreeSet,
    fs::File,
    io::{self, Read as _},
    path::{Path, PathBuf},
    time::Duration,
};

use machine::sensors::SensorId;

use super::{
    Checkpoint, JOURNAL, Line, LoadError, MAX_FILE, RESULT, RUN, ResultFile, RunInfo, SAMPLES,
    SAVE_BOUND,
};
use crate::{
    state::{Layout, RunState},
    supervisor::{ErrorDetail, EventKind, RunEvent, Unit},
    test::CoreRef,
};

/// The largest journal or `samples.csv` a reader takes: what is past it is not read.
pub const MAX_READ: u64 = 64 << 20;

/// Reads at most `cap` bytes of `name` in `directory`; `None` when it does not exist.
pub(super) fn read_capped(
    directory: &Path,
    name: &str,
    cap: u64,
) -> Result<Option<Vec<u8>>, LoadError> {
    let path = directory.join(name);
    match File::open(&path) {
        Ok(file) => {
            let mut bytes = Vec::new();
            file.take(cap)
                .read_to_end(&mut bytes)
                .map_err(|source| LoadError::Io { path, source })?;
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(LoadError::Io { path, source }),
    }
}

/// Reads and parses `run.json`.
pub(super) fn read_info(directory: &Path) -> Result<RunInfo, LoadError> {
    let path: PathBuf = directory.join(RUN);
    let run = read_capped(directory, RUN, MAX_FILE)?.ok_or_else(|| LoadError::Io {
        path: path.clone(),
        source: io::ErrorKind::NotFound.into(),
    })?;
    serde_json::from_slice(&run).map_err(|source| LoadError::Run { path, source })
}

/// Reads `result.json`: `None` when it is absent or does not parse.
pub(super) fn read_result(directory: &Path) -> Result<Option<ResultFile>, LoadError> {
    Ok(read_capped(directory, RESULT, MAX_FILE)?
        .and_then(|bytes| serde_json::from_slice::<ResultFile>(&bytes).ok()))
}

/// The journal's lines up to the first that does not parse or does not validate.
#[derive(Clone, Debug, Default)]
pub(super) struct Journal {
    /// The valid lines, in order.
    pub(super) lines: Vec<Line>,
    /// The lines past them, ignored.
    pub(super) ignored_lines: usize,
}

/// Reads the journal of the record in `directory` whose `run.json` is `info` and whose result
/// (if any) is `result`: its valid prefix, every line checked by a [`Validator`].
pub(super) fn read_journal(
    directory: &Path,
    info: &RunInfo,
    result: Option<&ResultFile>,
) -> Result<Journal, LoadError> {
    let bytes = read_capped(directory, JOURNAL, MAX_READ)?.unwrap_or_default();
    let mut validator = Validator::new(info, result);
    let mut journal = Journal::default();
    let mut lines = bytes.split_inclusive(|byte| *byte == b'\n');
    for line in lines.by_ref() {
        let parsed = line
            .strip_suffix(b"\n")
            .and_then(|line| serde_json::from_slice::<Line>(line).ok())
            .filter(|parsed| validator.take(parsed));
        let Some(parsed) = parsed else {
            journal.ignored_lines = 1;
            break;
        };
        journal.lines.push(parsed);
    }
    journal.ignored_lines += lines.count();
    Ok(journal)
}

/// The events of a past run: the journal's valid prefix, checked by [`validate_events`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Events {
    /// The events, in the journal's order.
    pub events: Vec<RunEvent>,
    /// The checkpoints, in order.
    pub checkpoints: Vec<Checkpoint>,
    /// The lines past the valid prefix, ignored.
    pub ignored_lines: usize,
}

/// Reads the events of the record in `directory`: at most [`MAX_READ`] of its journal, up to
/// the first line that does not parse or does not validate.
///
/// # Errors
///
/// `run.json` or the journal cannot be read, or `run.json` does not parse.
pub fn events(directory: &Path) -> Result<Events, LoadError> {
    let info = read_info(directory)?;
    let result = read_result(directory)?;
    let journal = read_journal(directory, &info, result.as_ref())?;
    let mut events = Events {
        ignored_lines: journal.ignored_lines,
        ..Events::default()
    };
    for line in journal.lines {
        match line {
            Line::Event(event) => events.events.push(event),
            Line::Checkpoint(checkpoint) => events.checkpoints.push(checkpoint),
        }
    }
    Ok(events)
}

/// How many events of `events`, from the first, can be handed to a reducer: the record's
/// `info` and its `result` (if any) bound them. An event is refused, and ends the prefix, when:
///
/// - its time lies before the run's start (its first event, a start), or past the end the
///   result gives plus [`SAVE_BOUND`];
/// - it goes back in time from the events written before it: the recorder writes starts, steps,
///   turns, errors, stops, aborts and ends in order. [`EventKind::MemoryProgress`] is exempt,
///   since the recorder holds it back and writes it after newer events, or again at a checkpoint
///   with its own time;
/// - it names a step, a turn or a CPU the record's setup does not have;
/// - it is a memory round outside `1 <= first <= last`, or past the step's rounds when its layout
///   has a ceiling;
/// - it is [`EventKind::Interrupted`], which only the loader adds.
#[must_use]
pub fn validate_events(info: &RunInfo, result: Option<&ResultFile>, events: &[RunEvent]) -> usize {
    let mut validator = Validator::new(info, result);
    events
        .iter()
        .take_while(|event| validator.event(event))
        .count()
}

/// Checks a journal line after line (see [`validate_events`]).
pub(super) struct Validator<'info> {
    info: &'info RunInfo,
    cpus: BTreeSet<u32>,
    /// The run's state from the lines taken so far: the step that runs.
    state: RunState,
    start: Option<Duration>,
    /// The time of the last line written in order.
    latest: Duration,
    /// The result's duration: no line lies past the start plus it plus the save bound.
    duration: Option<Duration>,
}

impl<'info> Validator<'info> {
    pub(super) fn new(info: &'info RunInfo, result: Option<&ResultFile>) -> Self {
        Self {
            info,
            cpus: info.setup.cpus.iter().copied().collect(),
            state: RunState::new(info.setup.clone()),
            start: None,
            latest: Duration::ZERO,
            duration: result.map(|result| result.outcome.duration),
        }
    }

    /// Whether `line` is valid after the lines taken so far; a valid line is taken.
    pub(super) fn take(&mut self, line: &Line) -> bool {
        match line {
            Line::Event(event) => self.event(event),
            Line::Checkpoint(checkpoint) => self.checkpoint(checkpoint),
        }
    }

    fn checkpoint(&mut self, checkpoint: &Checkpoint) -> bool {
        if !self.in_time(checkpoint.at) || checkpoint.at < self.latest {
            return false;
        }
        self.latest = checkpoint.at;
        true
    }

    /// Whether `at` lies within the run: from its start to its end plus the save bound.
    fn in_time(&self, at: Duration) -> bool {
        let Some(start) = self.start else {
            return false;
        };
        at >= start
            && self.duration.is_none_or(|duration| {
                at <= start.saturating_add(duration).saturating_add(SAVE_BOUND)
            })
    }

    pub(super) fn event(&mut self, event: &RunEvent) -> bool {
        if self.start.is_none() {
            if event.kind != EventKind::Started {
                return false;
            }
            self.start = Some(event.at);
        }
        if !self.in_time(event.at) {
            return false;
        }
        let ordered = !matches!(event.kind, EventKind::MemoryProgress { .. });
        if ordered && event.at < self.latest {
            return false;
        }
        if !self.fits(&event.kind) {
            return false;
        }
        if ordered {
            self.latest = event.at;
        }
        self.state.apply(event);
        true
    }

    fn unit(&self, unit: Unit) -> bool {
        match unit {
            Unit::Cpu(cpu) => self.cpus.contains(&cpu),
            Unit::Diagnostic | Unit::Memory | Unit::Machine => true,
        }
    }

    /// The layout of the step that runs.
    fn layout(&self) -> Option<&Layout> {
        let step = self.state.step()?;
        self.info.setup.steps.get(step)?.layout.as_ref()
    }

    /// Whether what `kind` names exists in the record's setup.
    fn fits(&self, kind: &EventKind) -> bool {
        match kind {
            EventKind::Started => self.state.next_step().is_some(),
            EventKind::Interrupted | EventKind::Sample(_) => false,
            EventKind::EngineStarted { unit, .. }
            | EventKind::Verified { unit }
            | EventKind::Ended { unit, .. } => self.unit(*unit),
            EventKind::Error(error) => {
                self.unit(error.unit)
                    && match &error.detail {
                        ErrorDetail::Diagnostic { cpus, .. } => {
                            cpus.iter().all(|cpu| self.cpus.contains(cpu))
                        }
                        ErrorDetail::None
                        | ErrorDetail::Code(_)
                        | ErrorDetail::Signal(_)
                        | ErrorDetail::Exit(_)
                        | ErrorDetail::Memory(_)
                        | ErrorDetail::Kernel { .. } => true,
                    }
            }
            EventKind::TurnStarted { round, core, cpus }
            | EventKind::TurnEnded {
                round, core, cpus, ..
            } => self.turn(*round, *core, cpus),
            EventKind::MemoryRound { first, last } => {
                *first >= 1
                    && first <= last
                    && match self.layout() {
                        Some(Layout::Memory {
                            rounds: Some(rounds),
                            ..
                        }) => last <= rounds,
                        _ => true,
                    }
            }
            EventKind::SelfTests(tally) => tally.iter().all(|tests| self.cpus.contains(&tests.cpu)),
            EventKind::MemoryPreparing { .. }
            | EventKind::MemoryTaken { .. }
            | EventKind::MemoryProgress { .. }
            | EventKind::Stopping(_)
            | EventKind::Aborted(_)
            | EventKind::Throttled { .. }
            | EventKind::Settled(_)
            | EventKind::SwitchedToBattery
            | EventKind::Finished => true,
        }
    }

    /// Whether a turn of `core` on `cpus` in `round` is one of the step's: its core has a turn
    /// in the step's layout, and its CPUs are the machine's.
    fn turn(&self, round: u64, core: CoreRef, cpus: &[u32]) -> bool {
        if !cpus.iter().all(|cpu| self.cpus.contains(cpu)) {
            return false;
        }
        match self.layout() {
            Some(Layout::CoreByCore { turns, rounds, .. }) => {
                rounds.is_none_or(|rounds| round < rounds)
                    && turns.iter().any(|turn| turn.core == core)
            }
            _ => false,
        }
    }
}

/// A column of `samples.csv`, by the identity of its sensor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleColumn {
    /// The sensor.
    pub id: SensorId,
    /// Its position among the columns of the same identity, from 0.
    pub position: usize,
    /// One value a line; none where the line has none.
    pub values: Vec<Option<i64>>,
}

/// `samples.csv` read back: its valid prefix, by column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Samples {
    /// The seconds into the run of each line.
    pub seconds: Vec<u64>,
    /// The mean clock of each line, in kHz.
    pub clock_mean_khz: Vec<Option<u64>>,
    /// The sensors' columns.
    pub columns: Vec<SampleColumn>,
    /// The lines past the valid prefix, ignored.
    pub ignored_lines: usize,
}

/// Reads `samples.csv` of the record in `directory`: at most [`MAX_READ`] of it, up to the
/// first line that is cut, has another number of fields than the header, holds something other
/// than a number, or goes back in time. A file without a valid header gives no samples.
///
/// # Errors
///
/// The file exists and cannot be read.
pub fn samples(directory: &Path) -> Result<Samples, LoadError> {
    let bytes = read_capped(directory, SAMPLES, MAX_READ)?.unwrap_or_default();
    Ok(parse_samples(&bytes))
}

fn parse_samples(bytes: &[u8]) -> Samples {
    let mut samples = Samples::default();
    let mut lines = bytes.split_inclusive(|byte| *byte == b'\n');
    let Some(columns) = lines
        .next()
        .and_then(|line| line.strip_suffix(b"\n"))
        .and_then(|line| std::str::from_utf8(line).ok())
        .and_then(parse_header)
    else {
        return samples;
    };
    samples.columns = columns;
    for line in lines.by_ref() {
        if !parse_row(line, &mut samples) {
            samples.ignored_lines = 1;
            break;
        }
    }
    samples.ignored_lines += lines.count();
    samples
}

/// The sensors' columns a header names: `seconds,clock_mean_khz`, then `driver/device/channel`
/// with `#n` for the second channel of one identity on.
fn parse_header(header: &str) -> Option<Vec<SampleColumn>> {
    let mut fields = header.split(',');
    if fields.next() != Some("seconds") || fields.next() != Some("clock_mean_khz") {
        return None;
    }
    fields
        .map(|field| {
            let (name, position) = match field.rsplit_once('#') {
                Some((name, number)) => {
                    let number: usize = number.parse().ok()?;
                    (
                        name,
                        number.checked_sub(1).filter(|position| *position > 0)?,
                    )
                }
                None => (field, 0),
            };
            let (driver, rest) = name.split_once('/')?;
            let (device, channel) = rest.rsplit_once('/')?;
            Some(SampleColumn {
                id: SensorId {
                    driver: driver.to_owned(),
                    device: device.to_owned(),
                    channel: channel.to_owned(),
                },
                position,
                values: Vec::new(),
            })
        })
        .collect()
}

/// Takes one line into `samples`; whether it was valid.
fn parse_row(line: &[u8], samples: &mut Samples) -> bool {
    let Some(text) = line
        .strip_suffix(b"\n")
        .and_then(|line| std::str::from_utf8(line).ok())
    else {
        return false;
    };
    let fields: Vec<&str> = text.split(',').collect();
    if fields.len() != samples.columns.len() + 2 {
        return false;
    }
    let Ok(seconds) = fields[0].parse::<u64>() else {
        return false;
    };
    if samples.seconds.last().is_some_and(|last| seconds < *last) {
        return false;
    }
    let Ok(clock) = optional::<u64>(fields[1]) else {
        return false;
    };
    let Ok(values) = fields[2..]
        .iter()
        .map(|field| optional::<i64>(field))
        .collect::<Result<Vec<_>, _>>()
    else {
        return false;
    };
    samples.seconds.push(seconds);
    samples.clock_mean_khz.push(clock);
    for (column, value) in samples.columns.iter_mut().zip(values) {
        column.values.push(value);
    }
    true
}

/// An empty field as no value, else a number; an error for anything else.
fn optional<T: std::str::FromStr>(field: &str) -> Result<Option<T>, T::Err> {
    if field.is_empty() {
        Ok(None)
    } else {
        field.parse().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_names_its_columns_by_identity() {
        let columns = parse_header("seconds,clock_mean_khz,k10temp/pci0000:00/0000:00:18.3/temp1,nct/platform/nct6775.656/temp2#2")
            .expect("a header");
        assert_eq!(columns.len(), 2);
        assert_eq!(columns[0].id.device, "pci0000:00/0000:00:18.3");
        assert_eq!(columns[0].id.channel, "temp1");
        assert_eq!(columns[1].position, 1);
        assert!(parse_header("seconds,clock_mean_khz,a/b/c#1").is_none());
        assert!(parse_header("time,clock_mean_khz").is_none());
    }

    #[test]
    fn a_samples_file_cut_at_every_byte_keeps_its_whole_lines() {
        let whole =
            b"seconds,clock_mean_khz,k10temp/pci/temp1\n0,4000000,45000\n1,,46000\n2,4100000,\n";
        let full = parse_samples(whole);
        assert_eq!(full.seconds, [0, 1, 2]);
        assert_eq!(full.columns[0].values, [Some(45_000), Some(46_000), None]);
        for cut in 0..whole.len() {
            let samples = parse_samples(&whole[..cut]);
            let complete = whole[..cut].split(|byte| *byte == b'\n').count() - 1;
            assert_eq!(
                samples.seconds.len(),
                complete.saturating_sub(1),
                "cut at {cut}"
            );
            assert!(samples.ignored_lines <= 1, "cut at {cut}");
        }
    }

    #[test]
    fn a_line_that_goes_back_or_holds_text_ends_the_prefix() {
        let samples = parse_samples(b"seconds,clock_mean_khz,a/b/c\n5,1,1\n4,1,1\n6,1,1\n");
        assert_eq!(samples.seconds, [5]);
        assert_eq!(samples.ignored_lines, 2);
        let samples = parse_samples(b"seconds,clock_mean_khz,a/b/c\n5,1,x\n");
        assert!(samples.seconds.is_empty());
    }
}
