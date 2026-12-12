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
//! The graph card's model (ui.md 1991 to 2064, rules 6 and 30), with no GTK in it: the panels a
//! machine has, the time shown, the reduction of a series to the pixel columns shown (each
//! column's lowest and highest value, so no peak is lost), the scales, the limit line, the time
//! axis, the phases, the marks, the readout and the caption.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use engine::{safety::Limit, state::RunState};
use machine::sensors::ChannelKind;

use super::{
    cards::{CardsFrame, DerivedFrame},
    errors,
    map::MapFrame,
};
pub(crate) use crate::run::Band;
use crate::{
    run::{BandLabel, Line, Series, Snapshot},
    words::{
        self,
        format::TemperatureUnit,
        run::{
            graph::{self as graph_words, ClockLines, Range},
            steps as step_words,
        },
    },
};

#[cfg(test)]
mod tests;

/// How many pinned sensors have a panel of their own.
const PINNED_PANELS: usize = 3;

/// How close to the limit, in millidegrees, the temperature comes before the scale takes the
/// limit line in (ui.md 2040).
pub(crate) const LIMIT_WITHIN: i64 = 16_000;

/// The steps of the time axis: round steps from 5 s to 8 h.
const AXIS_STEPS: [u64; 14] = [
    5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14_400, 28_800,
];

/// About how many labels the time axis has at most.
pub(crate) const AXIS_LABELS: u64 = 6;

/// The longest gap between two samples a line is drawn across.
const JOIN_WITHIN: Duration = Duration::from_secs(3);

/// What a panel's scale measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quantity {
    /// Millidegrees Celsius.
    Temperature,
    /// kHz.
    Clock,
    /// Microwatts.
    Power,
    /// A fan's revolutions per minute.
    Fan,
    /// Millivolts.
    Voltage,
    /// Milliamperes.
    Current,
}

impl Quantity {
    /// The quantity a sensor of `kind` measures; a temperature in millidegrees.
    pub(crate) const fn of(kind: ChannelKind) -> Self {
        match kind {
            ChannelKind::Temperature => Self::Temperature,
            ChannelKind::Fan => Self::Fan,
            ChannelKind::Voltage => Self::Voltage,
            ChannelKind::Current => Self::Current,
            ChannelKind::Power => Self::Power,
        }
    }
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stroke {
    /// The panel's first line, in the accent colour.
    First,
    /// Its second line, in a second colour.
    Second,
    /// Its second line, dashed in the first colour: the highest clock.
    Dashed,
}

/// A line of a panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PanelLine {
    /// The series it draws.
    pub(crate) line: Line,
    /// Its name in the readout.
    pub(crate) name: String,
    /// How it is drawn.
    pub(crate) stroke: Stroke,
}

/// A panel: a bold title, and its lines or a fixed note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Panel {
    /// "Temperature · Tctl".
    pub(crate) title: String,
    /// What its scale measures.
    pub(crate) quantity: Quantity,
    /// Its lines; none with a note.
    pub(crate) lines: Vec<PanelLine>,
    /// The note of a panel without lines.
    pub(crate) note: Option<String>,
    /// Whether the limit line may be drawn in it: the processor's temperature panel only.
    pub(crate) limited: bool,
    /// Whether it is a pinned sensor's panel: without a value it says so.
    pub(crate) pinned: bool,
}

/// What the graph of one run draws, from the machine: built once a run.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GraphFrame {
    /// The panels, top to bottom.
    pub(crate) panels: Vec<Panel>,
    /// The package temperature's series, for the overview strip; none without a sensor.
    pub(crate) package: Option<Line>,
    /// The stop in force: the limit line.
    pub(crate) limit: Option<Limit>,
    /// The derived power's inputs, for the caption, while the run measures it.
    pub(crate) derived: Option<String>,
}

impl GraphFrame {
    /// The frame of a machine whose cards and map are `cards` and `map`.
    pub(crate) fn new(cards: &CardsFrame, map: &MapFrame) -> Self {
        let package = cards
            .package
            .first()
            .map(|(id, name)| (Line::Sensor(ChannelKind::Temperature, id.clone()), name));
        let temperature = match &package {
            Some((line, name)) => Panel {
                title: graph_words::temperature_title(Some(name)),
                quantity: Quantity::Temperature,
                lines: vec![PanelLine {
                    line: line.clone(),
                    name: (*name).clone(),
                    stroke: Stroke::First,
                }],
                note: None,
                limited: true,
                pinned: false,
            },
            None => Panel {
                title: graph_words::temperature_title(None),
                quantity: Quantity::Temperature,
                lines: Vec::new(),
                note: Some(graph_words::no_temperature()),
                limited: true,
                pinned: false,
            },
        };
        let two_kinds = !map.efficiency().is_empty();
        let clock = if map.has_clock {
            let kinds = if two_kinds {
                ClockLines::PerformanceAndEfficiency
            } else {
                ClockLines::MeanAndHighest
            };
            let [first, second] = graph_words::clock_lines(kinds);
            let (lines, stroke) = if two_kinds {
                (
                    (Line::PerformanceClock, Line::EfficiencyClock),
                    Stroke::Second,
                )
            } else {
                ((Line::MeanClock, Line::HighestClock), Stroke::Dashed)
            };
            Panel {
                title: graph_words::clock_title(Some(kinds)),
                quantity: Quantity::Clock,
                lines: vec![
                    PanelLine {
                        line: lines.0,
                        name: first,
                        stroke: Stroke::First,
                    },
                    PanelLine {
                        line: lines.1,
                        name: second,
                        stroke,
                    },
                ],
                note: None,
                limited: false,
                pinned: false,
            }
        } else {
            Panel {
                title: graph_words::clock_title(None),
                quantity: Quantity::Clock,
                lines: Vec::new(),
                note: Some(graph_words::no_clock()),
                limited: false,
                pinned: false,
            }
        };
        let mut panels = vec![temperature, clock, power_panel(cards)];
        // The first three pinned sensors, but power, which has its own panel.
        let power = cards.power.as_ref().map(|(id, _, _)| id);
        panels.extend(
            cards
                .pinned
                .iter()
                .filter(|pinned| pinned.line != Line::Derived && Some(&pinned.id) != power)
                .take(PINNED_PANELS)
                .map(|pinned| Panel {
                    title: graph_words::pinned_title(&pinned.name, &pinned.device),
                    quantity: Quantity::of(pinned.kind),
                    lines: vec![PanelLine {
                        line: pinned.line.clone(),
                        name: pinned.name.clone(),
                        stroke: Stroke::First,
                    }],
                    note: None,
                    limited: false,
                    pinned: true,
                }),
        );
        Self {
            panels,
            package: package.map(|(line, _)| line),
            limit: cards.stop,
            derived: cards.derived.as_ref().map(DerivedFrame::inputs),
        }
    }
}

/// The power panel: a real power sensor's, the derived power's, or a note.
fn power_panel(cards: &CardsFrame) -> Panel {
    if let Some(derived) = &cards.derived {
        return Panel {
            title: graph_words::power_title(graph_words::Power::Derived),
            quantity: Quantity::Power,
            lines: vec![PanelLine {
                line: Line::Derived,
                name: derived.name(),
                stroke: Stroke::First,
            }],
            note: None,
            limited: false,
            pinned: false,
        };
    }
    match &cards.power {
        Some((id, name, _)) => Panel {
            title: graph_words::power_title(graph_words::Power::Sensor(name)),
            quantity: Quantity::Power,
            lines: vec![PanelLine {
                line: Line::Sensor(ChannelKind::Power, id.clone()),
                name: name.clone(),
                stroke: Stroke::First,
            }],
            note: None,
            limited: false,
            pinned: false,
        },
        None => Panel {
            title: graph_words::power_title(graph_words::Power::NotMeasured {
                derivable: cards.derivable,
            }),
            quantity: Quantity::Power,
            lines: Vec::new(),
            note: Some(graph_words::no_power(cards.derivable)),
            limited: false,
            pinned: false,
        },
    }
}

/// The time a graph shows and where: the range, and the end of the view while the user has moved
/// it back (none while it follows the run).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct View {
    /// The range.
    pub(crate) range: Range,
    /// The end of the time shown, while moved back.
    pub(crate) end: Option<Duration>,
}

impl View {
    /// The range chosen: the view returns to the end of the run (ui.md 2003).
    #[must_use]
    pub(crate) const fn with_range(range: Range) -> Self {
        Self { range, end: None }
    }

    /// The time shown in a run of `length`: from, to.
    pub(crate) fn window(self, length: Duration) -> (Duration, Duration) {
        let length = length.max(Duration::from_secs(1));
        let Some(span) = span(self.range) else {
            return (Duration::ZERO, length);
        };
        if span >= length {
            return (Duration::ZERO, length);
        }
        let end = self.end.unwrap_or(length).clamp(span, length);
        (end.saturating_sub(span), end)
    }

    /// The view centred on `at`, in a run of `length`; it follows the run again when the time
    /// shown reaches the end.
    #[must_use]
    pub(crate) fn centred(self, at: Duration, length: Duration) -> Self {
        let Some(span) = span(self.range) else {
            return self;
        };
        let end = (at + span / 2).max(span);
        Self {
            range: self.range,
            end: (end + Duration::from_secs(1) < length).then_some(end),
        }
    }

    /// Whether "Back to Now" is shown: live, a range other than the whole run, moved more than a
    /// second back (ui.md 2005 to 2006).
    pub(crate) fn back_to_now(self, live: bool, length: Duration) -> bool {
        live && self.range != Range::WholeRun
            && self
                .end
                .is_some_and(|end| length.saturating_sub(end) > Duration::from_secs(1))
    }
}

/// The time a range shows; none for the whole run.
const fn span(range: Range) -> Option<Duration> {
    match range {
        Range::WholeRun => None,
        Range::LastHour => Some(Duration::from_hours(1)),
        Range::FiveMinutes => Some(Duration::from_mins(5)),
    }
}

/// A column's lowest and highest value.
pub(crate) type Column = Option<(i64, i64)>;

/// `series` from `from` to `to` reduced to `columns` pixel columns: the lowest and the highest
/// value of the buckets that overlap each, none where there are none. A bucket wider than a column
/// (the whole run's tier of a long run) fills every column it overlaps.
pub(crate) fn reduce(series: &Series, from: Duration, to: Duration, columns: usize) -> Vec<Column> {
    let mut reduced: Vec<Column> = vec![None; columns];
    if columns == 0 || to <= from {
        return reduced;
    }
    let span = to.saturating_sub(from).as_millis();
    let last = columns - 1;
    let column = |at: Duration| {
        let into = at.saturating_sub(from).as_millis();
        usize::try_from(into * columns as u128 / span).map_or(last, |index| index.min(last))
    };
    for (bucket, width) in series.between(from, to) {
        let first = column(bucket.start.max(from));
        let end = (bucket.start + width).min(to);
        let final_column = column(end.saturating_sub(Duration::from_millis(1))).max(first);
        for cell in &mut reduced[first..=final_column] {
            *cell = Some(match *cell {
                Some((min, max)) => (min.min(bucket.min), max.max(bucket.max)),
                None => (bucket.min, bucket.max),
            });
        }
    }
    reduced
}

/// How many columns apart two columns with values may be and still be joined by a line, for a
/// window of `span` over `columns` columns.
pub(crate) fn join_within(span: Duration, columns: usize) -> usize {
    if span.is_zero() {
        return 1;
    }
    let columns_per_gap = JOIN_WITHIN.as_millis() * columns as u128 / span.as_millis();
    usize::try_from(columns_per_gap)
        .unwrap_or(usize::MAX)
        .max(1)
}

/// A panel's scale: its lowest and highest value, and their labels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Scale {
    /// The lowest value.
    pub(crate) low: i64,
    /// The highest value.
    pub(crate) high: i64,
    /// "40°", "0 GHz", "0 W".
    pub(crate) low_label: String,
    /// "100°", "5 GHz", "500 W".
    pub(crate) high_label: String,
}

/// The scale of a panel of `quantity` whose values in the time shown run from `lowest` to
/// `highest`; a temperature takes `limit` in when it comes within [`LIMIT_WITHIN`] of it. Clocks
/// and power start at zero (rule 6).
pub(crate) fn scale(
    quantity: Quantity,
    lowest: i64,
    highest: i64,
    limit: Option<i64>,
    unit: TemperatureUnit,
) -> Scale {
    match quantity {
        Quantity::Temperature => {
            let step = 10_000;
            let mut high = round_up(highest + 2_000, step);
            if let Some(limit) = limit.filter(|limit| limit_drawn(*limit, highest)) {
                high = high.max(round_up(limit + 2_000, step));
            }
            let low = round_down(lowest - 2_000, step).min(high - step);
            Scale {
                low,
                high,
                low_label: words::run::temperature_short(low, unit),
                high_label: words::run::temperature_short(high, unit),
            }
        }
        Quantity::Clock => {
            let high = round_up(highest.max(1), 500_000).max(1_000_000);
            Scale {
                low: 0,
                high,
                low_label: graph_words::ghz_scale(0),
                high_label: graph_words::ghz_scale(u64::try_from(high).unwrap_or(0)),
            }
        }
        Quantity::Power => {
            let watts = round_up(highest.max(1), 1_000_000) / 1_000_000;
            let step = [10, 20, 50, 100, 200, 500, 1000]
                .into_iter()
                .find(|step| watts <= step * 5)
                .unwrap_or(1000);
            let high = round_up(watts, step);
            Scale {
                low: 0,
                high: high * 1_000_000,
                low_label: graph_words::watts_scale(0),
                high_label: graph_words::watts_scale(u64::try_from(high).unwrap_or(0)),
            }
        }
        Quantity::Fan => {
            let high = round_up(highest.max(1), 100);
            Scale {
                low: 0,
                high,
                low_label: graph_words::rpm_scale(0),
                high_label: graph_words::rpm_scale(u64::try_from(high).unwrap_or(0)),
            }
        }
        Quantity::Voltage => {
            let step = 50;
            let high = round_up(highest + 10, step);
            let low = round_down(lowest - 10, step).min(high - step).max(0);
            Scale {
                low,
                high,
                low_label: graph_words::volts_scale(low),
                high_label: graph_words::volts_scale(high),
            }
        }
        Quantity::Current => {
            let amperes = round_up(highest.max(1), 1000) / 1000;
            let step = [1, 2, 5, 10, 20, 50, 100, 200, 500]
                .into_iter()
                .find(|step| amperes <= step * 5)
                .unwrap_or(500);
            let high = round_up(amperes, step);
            Scale {
                low: 0,
                high: high * 1000,
                low_label: graph_words::amperes_scale(0),
                high_label: graph_words::amperes_scale(u64::try_from(high).unwrap_or(0)),
            }
        }
    }
}

/// Whether the limit line is drawn: the temperature came within [`LIMIT_WITHIN`] of it in the
/// time shown (ui.md 2040 to 2042).
pub(crate) const fn limit_drawn(limit: i64, highest: i64) -> bool {
    highest >= limit - LIMIT_WITHIN
}

/// `value` rounded up to a multiple of `step`.
const fn round_up(value: i64, step: i64) -> i64 {
    value.div_euclid(step) * step + if value.rem_euclid(step) == 0 { 0 } else { step }
}

/// `value` rounded down to a multiple of `step`.
const fn round_down(value: i64, step: i64) -> i64 {
    value.div_euclid(step) * step
}

/// The step of the time axis for `span`: the smallest round step that keeps at most `labels`
/// labels.
pub(crate) fn axis_step(span: Duration, labels: u64) -> Duration {
    let labels = labels.max(1);
    let seconds = AXIS_STEPS
        .into_iter()
        .find(|step| span.as_secs() <= step * labels)
        .unwrap_or(AXIS_STEPS[AXIS_STEPS.len() - 1]);
    Duration::from_secs(seconds)
}

/// The ticks of the time axis from `from` to `to`, with at most about `labels` labels.
pub(crate) fn ticks(from: Duration, to: Duration, labels: u64) -> Vec<Duration> {
    let step = axis_step(to.saturating_sub(from), labels);
    let step_secs = step.as_secs();
    let first = from.as_secs().div_ceil(step_secs) * step_secs;
    let Some(count) = to.as_secs().checked_sub(first).map(|span| span / step_secs) else {
        return Vec::new();
    };
    (0..=count)
        .map(|index| Duration::from_secs(first + index * step_secs))
        .collect()
}

/// A phase band's label: "C7", "R2", "2 · Core by Core", with the steps' titles `titles`.
pub(crate) fn band_label(label: BandLabel, titles: &[String]) -> String {
    match label {
        BandLabel::Turn(core) => graph_words::turn_band(core.core),
        BandLabel::Round(round) => graph_words::round_band(round),
        BandLabel::Step(step) => {
            step_words::label(step + 1, titles.get(step).map_or("", String::as_str))
        }
    }
}

/// What a mark is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarkKind {
    /// An error, in the error colour.
    Error,
    /// Throttling, in the warning colour.
    Throttling,
}

/// A mark at the top of the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    /// When.
    pub(crate) at: Duration,
    /// What.
    pub(crate) kind: MarkKind,
    /// Its tooltip.
    pub(crate) tooltip: String,
}

/// The marks of the run: its errors (those kept with their details) and its throttling, oldest
/// first.
pub(crate) fn marks(state: &RunState, snapshot: &Snapshot) -> Vec<Mark> {
    let mut marks: Vec<Mark> = state
        .errors()
        .0
        .iter()
        .map(|entry| Mark {
            at: entry.at,
            kind: MarkKind::Error,
            tooltip: graph_words::error_mark(&errors::short(entry, state), entry.at),
        })
        .collect();
    marks.extend(snapshot.throttles.iter().map(|(at, duration)| Mark {
        at: *at,
        kind: MarkKind::Throttling,
        tooltip: graph_words::throttled(*duration),
    }));
    marks.sort_by_key(|mark| mark.at);
    marks
}

/// A row of the readout: a line's name and its value at the moment pointed at, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReadoutRow {
    /// The line's name.
    pub(crate) name: String,
    /// "90.3 °C", "3.7 GHz", "162 W"; none without a value.
    pub(crate) value: Option<String>,
}

/// The readout at `at`: its title and a row per line (ui.md 2052 to 2058).
pub(crate) fn readout(
    frame: &GraphFrame,
    lines: &BTreeMap<Line, Series>,
    at: Duration,
    unit: TemperatureUnit,
) -> (String, Vec<ReadoutRow>) {
    let rows = frame
        .panels
        .iter()
        .flat_map(|panel| panel.lines.iter().map(move |line| (panel.quantity, line)))
        .map(|(quantity, line)| ReadoutRow {
            name: line.name.clone(),
            value: lines
                .get(&line.line)
                .and_then(|series| series.at(at))
                .filter(|(bucket, width)| at.saturating_sub(bucket.start) < *width + JOIN_WITHIN)
                .map(|(bucket, _)| value(quantity, bucket.max, unit)),
        })
        .collect();
    (graph_words::readout(at), rows)
}

/// A value as the readout writes it.
fn value(quantity: Quantity, value: i64, unit: TemperatureUnit) -> String {
    match quantity {
        Quantity::Temperature => words::run::temperature(value, unit),
        Quantity::Clock => graph_words::ghz_value(u64::try_from(value).unwrap_or(0)),
        Quantity::Power => words::run::cards::watts(value),
        Quantity::Fan => words::run::cards::rpm(u64::try_from(value).unwrap_or(0)),
        Quantity::Voltage => words::run::cards::volts(value),
        Quantity::Current => words::run::cards::amperes(value),
    }
}

/// The caption under the graph (rule 30): the derived power's inputs while the run measures it,
/// the strip only when drawn, the marks' kinds only when there is one.
pub(crate) fn caption(frame: &GraphFrame, strip: bool, marks: &[Mark]) -> String {
    graph_words::caption(
        frame.derived.as_deref(),
        strip,
        graph_words::Marks {
            errors: marks.iter().any(|mark| mark.kind == MarkKind::Error),
            throttling: marks.iter().any(|mark| mark.kind == MarkKind::Throttling),
        },
    )
}

/// Whether the overview strip is drawn: a range other than the whole run, on a machine with a
/// temperature (ui.md 2008 to 2010).
pub(crate) fn strip(frame: &GraphFrame, view: View) -> bool {
    view.range != Range::WholeRun && frame.package.is_some()
}
/// What the graph draws of a run at one moment.
#[derive(Clone, Debug)]
pub(crate) struct GraphInput {
    /// The machine's panels.
    pub(crate) frame: Arc<GraphFrame>,
    /// The series of the panels' lines.
    pub(crate) lines: BTreeMap<Line, Series>,
    /// The length of the run so far.
    pub(crate) length: Duration,
    /// Whether the run goes on.
    pub(crate) live: bool,
    /// The phases, shared with the reducer's snapshot: their labels are made only for the bands
    /// whose label fits.
    pub(crate) bands: Arc<Vec<Band>>,
    /// The title of each step's test, for a sequence's bands.
    pub(crate) titles: Vec<String>,
    /// The marks.
    pub(crate) marks: Vec<Mark>,
    /// The temperature unit.
    pub(crate) unit: TemperatureUnit,
    /// How many samples it has taken: with the length, what tells a new input from the last.
    pub(crate) samples: u64,
    /// The pinned sensors' lines without a value: now while live, in the whole run when done.
    pub(crate) silent: BTreeSet<Line>,
}

impl GraphInput {
    /// What tells this input from another: when it is the same, nothing is drawn again.
    pub(crate) fn key(&self) -> (usize, u64, u64, bool, usize, usize, TemperatureUnit) {
        (
            Arc::as_ptr(&self.frame) as usize,
            self.samples,
            self.length.as_secs(),
            self.live,
            self.bands.len(),
            self.marks.len(),
            self.unit,
        )
    }
}

/// The graph's input for a run whose state and reduced data are `state` and `snapshot`.
pub(crate) fn graph_input(
    frame: &Arc<GraphFrame>,
    state: &RunState,
    snapshot: &Snapshot,
    unit: TemperatureUnit,
) -> GraphInput {
    let length = snapshot.elapsed.max(state.elapsed());
    let lines = frame
        .panels
        .iter()
        .flat_map(|panel| panel.lines.iter().map(|line| &line.line))
        .chain(frame.package.as_ref())
        .filter_map(|line| Some((line.clone(), snapshot.lines.get(line)?.clone())))
        .collect();
    let live = state.phase() != engine::state::Phase::Done;
    let silent = frame
        .panels
        .iter()
        .filter(|panel| panel.pinned)
        .flat_map(|panel| panel.lines.iter().map(|line| &line.line))
        .filter(|line| {
            if live {
                !snapshot.latest.contains_key(*line)
            } else {
                !snapshot.statistics.contains_key(*line)
            }
        })
        .cloned()
        .collect();
    GraphInput {
        frame: Arc::clone(frame),
        lines,
        length,
        live,
        bands: Arc::clone(&snapshot.bands),
        titles: state
            .setup()
            .steps
            .iter()
            .map(|step| words::kinds::title(step.kind))
            .collect(),
        marks: marks(state, snapshot),
        unit,
        samples: snapshot.samples,
        silent,
    }
}
