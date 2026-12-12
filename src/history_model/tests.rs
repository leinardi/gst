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

use engine::state::{AbortReason, Interruption};

use super::*;

/// A row of the history at `position`, newest first.
fn row(
    position: usize,
    title: &str,
    started: u64,
    minutes: u64,
    verdict: Verdict,
    errors: u64,
) -> Row {
    Row {
        directory: PathBuf::from(format!("/runs/{started}")),
        position,
        started_unix_ms: started,
        date: String::new(),
        title: title.to_owned(),
        caption: String::new(),
        duration: Duration::from_secs(minutes * 60),
        duration_text: String::new(),
        look: verdict::look(&verdict),
        verdict_word: words::verdict(&verdict),
        verdict,
        errors,
        errors_text: words::errors(errors),
        narrow: String::new(),
        label: String::new(),
    }
}

/// A history, newest first, with equal keys in every column.
fn history() -> Vec<Row> {
    vec![
        row(0, "Memory", 5_000, 8, Verdict::Passed, 0),
        row(1, "Core by Core", 4_000, 96, Verdict::Failed, 1),
        row(
            2,
            "Memory",
            3_000,
            8,
            Verdict::Interrupted(Interruption {
                after: Duration::from_secs(60),
                place: engine::state::Place {
                    step: None,
                    turn: None,
                },
            }),
            0,
        ),
        row(
            3,
            "All Cores",
            3_000,
            60,
            Verdict::Aborted(AbortReason::NothingVerified),
            2,
        ),
        row(4, "Cooling", 1_000, 26, Verdict::Stopped, 1),
        row(5, "All Cores", 500, 60, Verdict::Passed, 0),
    ]
}

/// The positions of the rows in `sort`'s order.
fn order(sort: Sort) -> Vec<usize> {
    sorted(&history(), sort)
        .iter()
        .map(|row| row.position)
        .collect()
}

fn sort(column: Column, direction: Direction) -> Sort {
    Sort { column, direction }
}

#[test]
fn every_key_sorts_both_ways_and_equal_keys_stay_newest_first() {
    use Column::{Date, Duration as Length, Errors, Title, Verdict as Word};
    use Direction::{Ascending as Up, Descending as Down};
    let cases: [(Sort, [usize; 6]); 10] = [
        // Two runs started at 3_000: newest first both ways.
        (sort(Date, Down), [0, 1, 2, 3, 4, 5]),
        (sort(Date, Up), [5, 4, 2, 3, 1, 0]),
        (sort(Title, Up), [3, 5, 4, 1, 0, 2]),
        (sort(Title, Down), [0, 2, 1, 4, 3, 5]),
        (sort(Length, Up), [0, 2, 4, 3, 5, 1]),
        (sort(Length, Down), [1, 3, 5, 4, 0, 2]),
        // Passed, Stopped, Aborted, Interrupted, Failed.
        (sort(Word, Up), [0, 5, 4, 3, 2, 1]),
        (sort(Word, Down), [1, 2, 3, 4, 0, 5]),
        (sort(Errors, Up), [0, 2, 5, 1, 4, 3]),
        (sort(Errors, Down), [3, 1, 4, 0, 2, 5]),
    ];
    for (sort, expected) in cases {
        assert_eq!(order(sort), expected, "{sort:?}");
    }
}

#[test]
fn the_default_is_date_newest_first() {
    assert_eq!(Sort::default(), sort(Column::Date, Direction::Descending));
}

#[test]
fn a_header_reverses_its_column_and_starts_another() {
    let date = Sort::default();
    assert_eq!(
        date.header(Column::Date),
        sort(Column::Date, Direction::Ascending)
    );
    let errors = date.header(Column::Errors);
    assert_eq!(errors, sort(Column::Errors, Direction::Ascending));
    assert_eq!(
        errors.header(Column::Errors),
        sort(Column::Errors, Direction::Descending)
    );
    // Date starts newest first.
    assert_eq!(errors.header(Column::Date), Sort::default());
}

#[test]
fn the_menu_keeps_the_direction_of_the_sorted_column() {
    let title = Sort::default().menu_column(Column::Title);
    assert_eq!(title, sort(Column::Title, Direction::Ascending));
    let down = title.menu_direction(Direction::Descending);
    assert_eq!(down.menu_column(Column::Title), down);
    assert_eq!(down.menu_column(Column::Date), Sort::default());
    assert_eq!(
        Sort::default().menu_direction(Direction::Ascending),
        sort(Column::Date, Direction::Ascending)
    );
}

#[test]
fn the_names_of_the_actions_round_trip() {
    for column in Column::ALL {
        assert_eq!(Column::of_name(column.name()), Some(column));
    }
    for direction in [Direction::Ascending, Direction::Descending] {
        assert_eq!(Direction::of_name(direction.name()), Some(direction));
    }
    assert_eq!(Column::of_name("size"), None);
}
