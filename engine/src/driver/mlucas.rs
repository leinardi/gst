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

//! The report lines of Mlucas, written by patch 0003 (`-report <file>`): one JSON object per line,
//! of type `radix_set`, `fft_length` or `done`.

use std::fmt;

use super::stream::{Line, ParseLine, bounded};

/// The longest report line: a `radix_set` line is about 200 bytes.
pub const MAX_LINE: usize = 1024;

/// The longest error code kept: Mlucas's are `ERR_` and a word.
const MAX_ERROR_CODE: usize = 40;

/// An error code of Mlucas, such as `ERR_ROUNDOFF`: `ERR_` and capitals, digits and underscores,
/// at most 40 bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorCode(String);

impl ErrorCode {
    fn parse(text: &str) -> Option<Self> {
        let valid = text.len() <= MAX_ERROR_CODE
            && text.starts_with("ERR_")
            && text
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
        valid.then(|| Self(bounded(text, MAX_ERROR_CODE)))
    }

    /// The code.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// How one radix set of a self-test ended.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The residue was correct and the round-off error acceptable.
    Passed,
    /// The residue was correct, but the round-off error is above what Mlucas accepts for this
    /// radix set: not an error (spike 5).
    Roundoff,
    /// A radix the build or the CPU does not support.
    Skipped,
    /// A halted run or a wrong residue: a wrong result. The code where Mlucas gave one.
    Failed(Option<ErrorCode>),
}

/// What a report line says.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    /// One radix set of a self-test.
    RadixSet {
        /// The pass of the loop, from 0.
        pass: u32,
        /// The FFT length in K.
        fft_k: u32,
        /// The radix set.
        radix_set: u32,
        /// How it ended.
        outcome: Outcome,
    },
    /// The radix sets of one FFT length are done.
    FftLength {
        /// The pass of the loop.
        pass: u32,
        /// The FFT length in K.
        fft_k: u32,
        /// Radix sets that passed.
        passed: u32,
        /// Radix sets tried.
        tested: u32,
    },
    /// The run is done: `-loop 0` writes it only after a failure.
    Done {
        /// Passes completed.
        passes: u32,
        /// Radix sets that failed.
        failed: u32,
    },
}

impl Event {
    /// Whether the line shows a computation verified: a radix set that passed, or that was
    /// rejected for its round-off with a correct residue.
    #[must_use]
    pub const fn is_verified(&self) -> bool {
        matches!(
            self,
            Self::RadixSet {
                outcome: Outcome::Passed | Outcome::Roundoff,
                ..
            }
        )
    }

    /// Whether the line reports a wrong result.
    #[must_use]
    pub const fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::RadixSet {
                outcome: Outcome::Failed(_),
                ..
            }
        )
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Passed,
    Roundoff,
    Skipped,
    Failed,
}

#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Report {
    RadixSet {
        pass: u32,
        fft_k: u32,
        radix_set: u32,
        status: Status,
        error: Option<String>,
    },
    FftLength {
        pass: u32,
        fft_k: u32,
        passed: u32,
        tested: u32,
    },
    Done {
        passes: u32,
        failed: u32,
    },
}

/// The event of one report line; `None` for a line that is not one of the three types, has a field
/// of the wrong type, or a status or error code Mlucas does not write. Fields the parser does not
/// use (the exponent, the radices, the round-off error, the time) are not checked.
#[must_use]
pub fn parse_line(line: &str) -> Option<Event> {
    let report: Report = serde_json::from_str(line).ok()?;
    Some(match report {
        Report::RadixSet {
            pass,
            fft_k,
            radix_set,
            status,
            error,
        } => {
            let outcome = match status {
                Status::Passed => Outcome::Passed,
                Status::Roundoff => Outcome::Roundoff,
                Status::Skipped => Outcome::Skipped,
                Status::Failed => Outcome::Failed(match error {
                    None => None,
                    Some(code) => Some(ErrorCode::parse(&code)?),
                }),
            };
            Event::RadixSet {
                pass,
                fft_k,
                radix_set,
                outcome,
            }
        }
        Report::FftLength {
            pass,
            fft_k,
            passed,
            tested,
        } => Event::FftLength {
            pass,
            fft_k,
            passed,
            tested,
        },
        Report::Done { passes, failed } => Event::Done { passes, failed },
    })
}

/// The parser of the report stream.
#[derive(Clone, Copy, Debug, Default)]
pub struct Parser;

impl ParseLine for Parser {
    type Event = Event;
    const ENGINE: &'static str = "mlucas";
    const MAX_LINE: usize = MAX_LINE;

    fn parse(&mut self, line: &str, emit: &mut dyn FnMut(Event)) -> Line {
        match parse_line(line) {
            Some(event) => {
                emit(event);
                Line::Known
            }
            None => Line::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_line_types() {
        let passed = parse_line(
            r#"{"type":"radix_set","pass":0,"number":"M1327099","fft_k":64,"radix_set":0,"radices":[64,32,16],"iters":1000,"status":"passed","error":null,"max_err":0.289062500,"seconds":0.277}"#,
        );
        assert_eq!(
            passed,
            Some(Event::RadixSet {
                pass: 0,
                fft_k: 64,
                radix_set: 0,
                outcome: Outcome::Passed
            })
        );
        assert!(passed.is_some_and(|event| event.is_verified()));
        let failed = parse_line(
            r#"{"type":"radix_set","pass":3,"number":"M5152643","fft_k":256,"radix_set":1,"radices":[128,32,32],"iters":1000,"status":"failed","error":"ERR_CARRY","max_err":null,"seconds":null}"#,
        )
        .expect("a failed line");
        assert!(failed.is_failure());
        assert_eq!(
            parse_line(r#"{"type":"fft_length","pass":0,"fft_k":16,"passed":2,"tested":3}"#),
            Some(Event::FftLength {
                pass: 0,
                fft_k: 16,
                passed: 2,
                tested: 3
            })
        );
        assert_eq!(
            parse_line(r#"{"type":"done","passes":1,"failed":0}"#),
            Some(Event::Done {
                passes: 1,
                failed: 0
            })
        );
    }

    #[test]
    fn roundoff_and_skipped_are_never_errors() {
        for status in ["roundoff", "skipped"] {
            let line = format!(
                r#"{{"type":"radix_set","pass":0,"fft_k":16,"radix_set":2,"status":"{status}","error":null}}"#
            );
            let event = parse_line(&line).expect("a valid line");
            assert!(!event.is_failure(), "{status}");
        }
    }

    #[test]
    fn wrong_values_are_unknown() {
        for line in [
            r#"{"type":"radix_set","pass":0,"fft_k":16,"radix_set":-1,"status":"passed","error":null}"#,
            r#"{"type":"radix_set","pass":0,"fft_k":16,"radix_set":0,"status":"great","error":null}"#,
            r#"{"type":"radix_set","pass":0,"fft_k":16,"radix_set":0,"status":"failed","error":"carry"}"#,
            r#"{"type":"radix_set","pass":0,"fft_k":16,"status":"passed","error":null}"#,
            r#"{"type":"teleport"}"#,
            "radix set 0 passed",
        ] {
            assert_eq!(parse_line(line), None, "{line}");
        }
    }
}
