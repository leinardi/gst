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

use machine::{
    derived,
    sensors::{ChannelKind, SensorId},
};

use super::{
    Checkpoint, Clock, JOURNAL, Latest, Line, LoadError, MAX_FILE, OwnSensors, RESULT, RUN,
    ResultFile, Row, RunInfo, SAMPLES, SAMPLES_HEADER, SAVE_BOUND, Throttled,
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
    /// The number of each line, in step with `lines`; none in a record older than the numbers.
    pub(super) seqs: Vec<Option<u64>>,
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
        // The number is read on its own: a line's fields are not flattened into another type, which
        // would read the CPUs' map keys as text.
        let parsed = line.strip_suffix(b"\n").and_then(|line| {
            let parsed = serde_json::from_slice::<Line>(line).ok()?;
            let seq = serde_json::from_slice::<Seq>(line).ok()?.seq;
            (numbered_after(&journal.seqs, seq) && validator.take(&parsed)).then_some((parsed, seq))
        });
        let Some((parsed, seq)) = parsed else {
            journal.ignored_lines = 1;
            break;
        };
        journal.seqs.push(seq);
        journal.lines.push(parsed);
    }
    journal.ignored_lines += lines.count();
    Ok(journal)
}

/// The number of a journal line, read on its own.
#[derive(serde::Deserialize)]
struct Seq {
    #[serde(default)]
    seq: Option<u64>,
}

/// Whether a line numbered `seq` may follow the lines numbered `before`: the numbers grow, and a
/// record has them on every line or on none.
fn numbered_after(before: &[Option<u64>], seq: Option<u64>) -> bool {
    match (before.last(), seq) {
        (None, _) | (Some(None), None) => true,
        (Some(Some(last)), Some(seq)) => seq > *last,
        (Some(None), Some(_)) | (Some(Some(_)), None) => false,
    }
}

/// The events of a past run: the journal's valid prefix, checked by [`validate_events`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Events {
    /// The events, in the journal's order.
    pub events: Vec<RunEvent>,
    /// The number of each event, in step with `events`; none in a record older than the numbers.
    pub seqs: Vec<Option<u64>>,
    /// Each step's last values of each CPU, with their numbers, in order.
    pub latest: Vec<(Option<u64>, Latest)>,
    /// The checkpoints, in order.
    pub checkpoints: Vec<Checkpoint>,
    /// The number of each checkpoint, in step with `checkpoints`; none likewise.
    pub checkpoint_seqs: Vec<Option<u64>>,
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
    for (line, seq) in journal.lines.into_iter().zip(journal.seqs) {
        match line {
            Line::Event(event) => {
                events.events.push(event);
                events.seqs.push(seq);
            }
            Line::Checkpoint(checkpoint) => {
                events.checkpoints.push(checkpoint);
                events.checkpoint_seqs.push(seq);
            }
            Line::Latest(latest) => events.latest.push((seq, latest)),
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
            Line::Latest(latest) => self.latest(latest),
        }
    }

    /// Each CPU's last values: at the run's latest time, and only of the CPUs the setup has.
    fn latest(&mut self, latest: &Latest) -> bool {
        self.in_time(latest.at)
            && latest.at >= self.latest
            && latest.cpus.iter().all(|cpu| {
                self.cpus.contains(&cpu.cpu)
                    && cpu
                        .load
                        .is_none_or(|load| load.is_finite() && (0.0..=1.0).contains(&load))
            })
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

/// One line of `samples.csv` read back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleRow {
    /// The seconds into the run.
    pub seconds: u64,
    /// When it was taken on the run's clock, in ms; none in a record older than the column.
    pub ms: Option<u64>,
    /// Its number in the order of everything the recorder took; none likewise.
    pub seq: Option<u64>,
    /// What the window keeps of it.
    pub row: Row,
}

/// `samples.csv` read back: its valid prefix.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Samples {
    /// The lines, in order.
    pub rows: Vec<SampleRow>,
    /// Whether the file has every column of [`SAMPLES_HEADER`]: a record older than them has only
    /// the mean clock, and no highest clock, clock of each kind or throttle counts.
    pub numbered: bool,
    /// The lines past the valid prefix, ignored.
    pub ignored_lines: usize,
}

/// Reads `samples.csv` of the record in `directory`, whose own sensors are `own`: at most
/// [`MAX_READ`] of it, up to the first line that is cut, has another number of fields than the
/// header, holds something a column cannot hold, or goes back in time or in number. A file without
/// a valid header gives no samples.
///
/// # Errors
///
/// The file exists and cannot be read.
pub fn samples(directory: &Path, own: &OwnSensors) -> Result<Samples, LoadError> {
    let bytes = read_capped(directory, SAMPLES, MAX_READ)?.unwrap_or_default();
    Ok(parse_samples(&bytes, own))
}

/// What a sensor's column of `samples.csv` holds.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Field {
    /// A channel that is not one of the run's own sensors.
    Channel(ChannelKind, SensorId),
    /// One of the run's own sensors, by its place in [`OwnSensors::unique`].
    Own(usize, ChannelKind),
    /// The derived power.
    Derived,
    /// A column of nothing the reader knows: read as a number, and left.
    Other,
}

/// The header's columns: how many come before the sensors', and the sensors'.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Header {
    numbered: bool,
    sensors: Vec<Field>,
}

impl Header {
    /// How many columns come before the sensors'.
    fn leading(&self) -> usize {
        if self.numbered {
            SAMPLES_HEADER.split(',').count()
        } else {
            2
        }
    }
}

fn parse_samples(bytes: &[u8], own: &OwnSensors) -> Samples {
    let mut samples = Samples::default();
    let mut lines = bytes.split_inclusive(|byte| *byte == b'\n');
    let Some(header) = lines
        .next()
        .and_then(|line| line.strip_suffix(b"\n"))
        .and_then(|line| std::str::from_utf8(line).ok())
        .and_then(|header| parse_header(header, own))
    else {
        return samples;
    };
    samples.numbered = header.numbered;
    for line in lines.by_ref() {
        match parse_row(line, &header, own) {
            Some(row) if follows(samples.rows.last(), &row) => samples.rows.push(row),
            Some(_) | None => {
                samples.ignored_lines = 1;
                break;
            }
        }
    }
    samples.ignored_lines += lines.count();
    samples
}

/// Whether `row` may come after `last`: never back in time, and with a greater number.
fn follows(last: Option<&SampleRow>, row: &SampleRow) -> bool {
    let Some(last) = last else {
        return true;
    };
    row.seconds >= last.seconds
        && row.ms >= last.ms
        && match (last.seq, row.seq) {
            (Some(last), Some(seq)) => seq > last,
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        }
}

/// The columns a header names: [`SAMPLES_HEADER`], or in an older record `seconds,clock_mean_khz`
/// alone; then the sensors' columns, `driver/device/channel` with `#n` for the second channel of
/// one identity on.
fn parse_header(header: &str, own: &OwnSensors) -> Option<Header> {
    let (numbered, rest) = if let Some(rest) = header.strip_prefix(SAMPLES_HEADER) {
        (true, rest)
    } else {
        (false, header.strip_prefix("seconds,clock_mean_khz")?)
    };
    if rest.is_empty() {
        return Some(Header {
            numbered,
            sensors: Vec::new(),
        });
    }
    let derived = derived::sensor_id();
    let sensors: Vec<Field> = rest
        .strip_prefix(',')?
        .split(',')
        .map(|field| sensor_field(field, own, &derived))
        .collect::<Option<_>>()?;
    (sensors
        .iter()
        .filter(|field| **field == Field::Derived)
        .count()
        <= 1)
        .then_some(Header { numbered, sensors })
}

/// A sensor's column.
fn sensor_field(field: &str, own: &OwnSensors, derived: &SensorId) -> Option<Field> {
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
    let id = SensorId {
        driver: driver.to_owned(),
        device: device.to_owned(),
        channel: channel.to_owned(),
    };
    if id == *derived {
        return Some(if own.pair.is_some() && position == 0 {
            Field::Derived
        } else {
            Field::Other
        });
    }
    let Some(kind) = ChannelKind::of_channel(&id.channel) else {
        return Some(Field::Other);
    };
    Some(match own.unique.iter().position(|unique| *unique == id) {
        Some(place) if position == 0 => Field::Own(place, kind),
        Some(_) => Field::Other,
        None => Field::Channel(kind, id),
    })
}

/// One line read against `header`; none when it is not valid.
fn parse_row(line: &[u8], header: &Header, own: &OwnSensors) -> Option<SampleRow> {
    let text = line
        .strip_suffix(b"\n")
        .and_then(|line| std::str::from_utf8(line).ok())?;
    let cells: Vec<&str> = text.split(',').collect();
    let leading = header.leading();
    if cells.len() != leading + header.sensors.len() {
        return None;
    }
    let number = |index: usize| optional::<u64>(cells[index]).ok();
    let mut sample = SampleRow {
        seconds: cells[0].parse().ok()?,
        ms: None,
        seq: None,
        row: Row {
            own: own.unique.iter().map(|id| (id.clone(), None)).collect(),
            clock: Clock {
                mean: number(1)?,
                ..Clock::default()
            },
            ..Row::default()
        },
    };
    if header.numbered {
        sample.ms = Some(number(2)??);
        sample.seq = Some(number(3)??);
        sample.row.clock.highest = number(4)?;
        sample.row.clock.performance = number(5)?;
        sample.row.clock.efficiency = number(6)?;
        sample.row.throttled = match (number(7)?, number(8)?) {
            (Some(events), Some(ms)) => Some(Throttled {
                events,
                time: Duration::from_millis(ms),
            }),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => return None,
        };
    }
    for (field, cell) in header.sensors.iter().zip(&cells[leading..]) {
        let value = optional::<i64>(cell).ok()?;
        match field {
            Field::Channel(kind, id) => {
                if let Some(value) = value {
                    sample.row.channels.push((*kind, id.clone(), value));
                }
            }
            Field::Own(place, kind) => {
                if let Some(slot) = sample.row.own.get_mut(*place) {
                    slot.1 = value.map(|value| (*kind, value));
                }
            }
            Field::Derived => sample.row.derived = value,
            Field::Other => {}
        }
    }
    Some(sample)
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

    fn own() -> OwnSensors {
        OwnSensors::default()
    }

    #[test]
    fn a_header_names_its_columns_by_identity() {
        let header = parse_header("seconds,clock_mean_khz,k10temp/pci0000:00/0000:00:18.3/temp1,nct/platform/nct6775.656/temp2#2,nct/platform/nct6775.656/fan1", &own())
            .expect("a header");
        assert!(!header.numbered);
        assert_eq!(header.sensors.len(), 3);
        let Field::Channel(kind, id) = &header.sensors[0] else {
            panic!("a channel: {header:?}");
        };
        assert_eq!(*kind, ChannelKind::Temperature);
        assert_eq!(id.device, "pci0000:00/0000:00:18.3");
        assert_eq!(id.channel, "temp1");
        assert!(matches!(
            &header.sensors[2],
            Field::Channel(ChannelKind::Fan, _)
        ));
        assert!(parse_header("seconds,clock_mean_khz,a/b/c#1", &own()).is_none());
        assert!(parse_header("time,clock_mean_khz", &own()).is_none());
        assert!(parse_header("seconds,clock_mean_khz,ms", &own()).is_none());
        assert!(parse_header(SAMPLES_HEADER, &own()).is_some_and(|header| header.numbered));
    }

    #[test]
    fn a_samples_file_cut_at_every_byte_keeps_its_whole_lines() {
        let whole =
            b"seconds,clock_mean_khz,k10temp/pci/temp1\n0,4000000,45000\n1,,46000\n2,4100000,\n";
        let full = parse_samples(whole, &own());
        assert!(!full.numbered);
        let seconds: Vec<u64> = full.rows.iter().map(|row| row.seconds).collect();
        assert_eq!(seconds, [0, 1, 2]);
        assert_eq!(full.rows[2].row.clock.mean, Some(4_100_000));
        assert_eq!(full.rows[1].row.channels[0].2, 46_000);
        assert_eq!(
            full.rows[2].row.channels,
            [] as [(
                machine::sensors::ChannelKind,
                machine::sensors::SensorId,
                i64
            ); 0]
        );
        for cut in 0..whole.len() {
            let samples = parse_samples(&whole[..cut], &own());
            let complete = whole[..cut].split(|byte| *byte == b'\n').count() - 1;
            assert_eq!(
                samples.rows.len(),
                complete.saturating_sub(1),
                "cut at {cut}"
            );
            assert!(samples.ignored_lines <= 1, "cut at {cut}");
        }
    }

    #[test]
    fn a_line_that_goes_back_or_holds_text_ends_the_prefix() {
        let samples = parse_samples(
            b"seconds,clock_mean_khz,a/b/temp1\n5,1,1\n4,1,1\n6,1,1\n",
            &own(),
        );
        assert_eq!(samples.rows.len(), 1);
        assert_eq!(samples.ignored_lines, 2);
        let samples = parse_samples(b"seconds,clock_mean_khz,a/b/temp1\n5,1,x\n", &own());
        assert_eq!(samples.rows, [] as [crate::record::read::SampleRow; 0]);
        let numbered = format!("{SAMPLES_HEADER}\n0,,1000,4,,,,,\n1,,2000,4,,,,,\n");
        let samples = parse_samples(numbered.as_bytes(), &own());
        assert_eq!(samples.rows.len(), 1, "a number again ends it");
        let half = format!("{SAMPLES_HEADER}\n0,,1000,4,,,,7,\n");
        assert_eq!(
            parse_samples(half.as_bytes(), &own()).rows,
            [] as [crate::record::read::SampleRow; 0]
        );
    }

    #[test]
    fn the_numbered_columns_read_back() {
        let file = format!("{SAMPLES_HEADER}\n3,4000000,1500,3,4500000,4200000,3800000,7,12\n");
        let samples = parse_samples(file.as_bytes(), &own());
        assert!(samples.numbered);
        let row = &samples.rows[0];
        assert_eq!((row.seconds, row.ms, row.seq), (3, Some(1500), Some(3)));
        assert_eq!(
            row.row.clock,
            Clock {
                mean: Some(4_000_000),
                highest: Some(4_500_000),
                performance: Some(4_200_000),
                efficiency: Some(3_800_000),
            }
        );
        assert_eq!(
            row.row.throttled,
            Some(Throttled {
                events: 7,
                time: Duration::from_millis(12),
            })
        );
    }
}
