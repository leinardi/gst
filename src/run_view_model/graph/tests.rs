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
//! The graph's model: the reduction keeps the extremes, the axis steps, the ranges and their
//! view, the scales and the limit line.

use engine::safety::LimitSource;

use super::*;

const fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A series of `seconds` samples at 50 °C, with one spike of `spike` at `at` and one dip to 10 °C
/// just after it.
fn series(seconds: u64, at: u64, spike: i64) -> Series {
    let mut series = Series::default();
    for second in 0..seconds {
        let value = match second {
            second if second == at => spike,
            second if second == at + 1 => 10_000,
            _ => 50_000,
        };
        series.push(secs(second), value);
    }
    series
}

#[test]
fn the_reduction_keeps_every_extreme() {
    // 8 hours on 800 columns: 36 samples a column, and the one-second spike and dip survive.
    let eight = series(8 * 3600, 12_345, 99_000);
    let reduced = reduce(&eight, Duration::ZERO, secs(8 * 3600), 800);
    assert_eq!(reduced.len(), 800);
    assert!(reduced.iter().all(Option::is_some));
    let highest = reduced.iter().flatten().map(|column| column.1).max();
    let lowest = reduced.iter().flatten().map(|column| column.0).min();
    assert_eq!((lowest, highest), (Some(10_000), Some(99_000)));
    let column = usize::try_from(12_345 * 800 / (8 * 3600)).unwrap();
    assert_eq!(reduced[column], Some((10_000, 99_000)));
    // Only what is shown: a window without the spike has none.
    let window = reduce(&eight, secs(0), secs(3600), 400);
    assert_eq!(
        window.iter().flatten().map(|column| column.1).max(),
        Some(50_000)
    );
    // 5 minutes on 600 columns, long before the recent tier: the whole run's buckets fill every
    // column they overlap.
    let five = reduce(&eight, secs(1000), secs(1300), 600);
    assert_eq!(five.iter().flatten().count(), 600);
    // In the recent tier, a bucket a second over two columns each.
    let mut recent = Series::with_recent();
    for second in 0..600 {
        recent.push(secs(second), 50_000);
    }
    let last = reduce(&recent, secs(300), secs(600), 600);
    assert_eq!(last.iter().flatten().count(), 600);
    assert_eq!(join_within(secs(300), 600), 6);
    assert_eq!(join_within(secs(8 * 3600), 800), 1);
    assert!(
        reduce(&eight, secs(5), secs(5), 10)
            .iter()
            .all(Option::is_none)
    );
    assert_eq!(
        reduce(&Series::default(), secs(0), secs(10), 0),
        [] as [std::option::Option<(i64, i64)>; 0]
    );
}

#[test]
fn the_time_axis_takes_round_steps_from_5_s_to_8_h() {
    assert_eq!(axis_step(secs(20), 6), secs(5));
    assert_eq!(axis_step(secs(300), 6), secs(60));
    assert_eq!(axis_step(secs(28 * 60 + 15), 6), secs(300));
    assert_eq!(axis_step(secs(3600), 6), secs(600));
    assert_eq!(axis_step(secs(8 * 3600), 6), secs(7200));
    assert_eq!(axis_step(secs(48 * 3600), 6), secs(28_800));
    assert_eq!(axis_step(secs(3600), 3), secs(1800));
    assert_eq!(
        ticks(secs(0), secs(28 * 60 + 15), 6),
        (0..=5).map(|step| secs(step * 300)).collect::<Vec<_>>()
    );
    // A window that starts between two steps starts at the next.
    assert_eq!(
        ticks(secs(130), secs(430), 6),
        [180, 240, 300, 360, 420].map(secs)
    );
}

#[test]
fn the_ranges_follow_their_thresholds_and_the_view_its_end() {
    assert_eq!(
        graph_words::ranges(Duration::from_mins(7)),
        [Range::WholeRun]
    );
    assert_eq!(
        graph_words::ranges(Duration::from_mins(65) + secs(1)),
        [Range::WholeRun, Range::LastHour, Range::FiveMinutes]
    );
    let length = Duration::from_mins(28);
    assert_eq!(View::default().window(length), (secs(0), length));
    let five = View::with_range(Range::FiveMinutes);
    assert_eq!(five.window(length), (secs(28 * 60 - 300), length));
    assert!(!five.back_to_now(true, length));
    // A click on the strip centres the view; near the end it follows the run again.
    let moved = five.centred(secs(600), length);
    assert_eq!(moved.window(length), (secs(450), secs(750)));
    assert!(moved.back_to_now(true, length));
    assert!(!moved.back_to_now(false, length), "never on a finished run");
    assert_eq!(five.centred(secs(28 * 60 - 100), length).end, None);
    assert_eq!(
        five.centred(secs(10), length).window(length),
        (secs(0), secs(300))
    );
    // A range longer than the run shows the whole run.
    let hour = View::with_range(Range::LastHour);
    assert_eq!(hour.window(length), (secs(0), length));
    // The range is kept, not its place: a choice of the view survives a new range offered.
    assert_eq!(moved.range, Range::FiveMinutes);
}

#[test]
fn the_limit_line_comes_within_16_degrees() {
    let unit = TemperatureUnit::Celsius;
    assert!(limit_drawn(100_000, 84_000));
    assert!(!limit_drawn(100_000, 83_999));
    // Within 16°: the scale takes the line in.
    let near = scale(Quantity::Temperature, 60_000, 88_000, Some(95_000), unit);
    assert_eq!((near.low, near.high), (50_000, 100_000));
    assert_eq!(
        (near.low_label.as_str(), near.high_label.as_str()),
        ("50°", "100°")
    );
    // Further: the scale keeps to the values, and the line is outside it.
    let far = scale(Quantity::Temperature, 60_000, 70_000, Some(95_000), unit);
    assert_eq!((far.low, far.high), (50_000, 80_000));
    assert!(!limit_drawn(95_000, 70_000));
    // Clocks and power start at zero (rule 6).
    let clock = scale(Quantity::Clock, 3_400_000, 4_710_000, None, unit);
    assert_eq!((clock.low, clock.high), (0, 5_000_000));
    assert_eq!(
        (clock.low_label.as_str(), clock.high_label.as_str()),
        ("0 GHz", "5 GHz")
    );
    let power = scale(Quantity::Power, 100_000_000, 413_000_000, None, unit);
    assert_eq!((power.low, power.high), (0, 500_000_000));
    assert_eq!(power.high_label, "500 W");
    let small = scale(Quantity::Power, 1_000_000, 12_000_000, None, unit);
    assert_eq!(small.high_label, "20 W");
    let limit = Limit {
        millidegrees: 95_000,
        source: LimitSource::User,
    };
    assert_eq!(graph_words::limit_line(limit, unit), "Stop at 95.0 °C");
}

#[test]
fn the_readout_and_the_caption() {
    let frame = GraphFrame {
        panels: vec![Panel {
            title: "Temperature · Tctl".to_owned(),
            quantity: Quantity::Temperature,
            lines: vec![PanelLine {
                line: Line::MeanClock,
                name: "Tctl".to_owned(),
                stroke: Stroke::First,
            }],
            note: None,
            limited: true,
            pinned: false,
        }],
        package: None,
        limit: None,
        derived: None,
    };
    let mut lines = BTreeMap::new();
    lines.insert(Line::MeanClock, series(100, 50, 90_300));
    let (title, rows) = readout(&frame, &lines, secs(50), TemperatureUnit::Celsius);
    assert_eq!(title, "At 0:00:50");
    assert_eq!(rows[0].value.as_deref(), Some("90.3 °C"));
    // Past the last sample: no value.
    let (_, rows) = readout(&frame, &lines, secs(200), TemperatureUnit::Celsius);
    assert_eq!(rows[0].value, None);
    let throttle = Mark {
        at: secs(5),
        kind: MarkKind::Throttling,
        tooltip: String::new(),
    };
    assert_eq!(
        caption(&frame, true, std::slice::from_ref(&throttle)),
        concat!(
            "The strip above shows the whole run: click it to move the view. ",
            "Marks at the top: throttling. Point at the graph for the values at a moment."
        )
    );
    assert_eq!(
        caption(&frame, false, &[]),
        "Point at the graph for the values at a moment."
    );
    assert!(!strip(&frame, View::with_range(Range::FiveMinutes)));
}
