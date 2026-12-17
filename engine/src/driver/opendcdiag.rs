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

//! OpenDCDiag's YAML log (`-Y -o -`), read from a pipe while it is written.
//!
//! An incremental line parser for the part Cautes uses, not a YAML library: the document is incomplete
//! until its end, and a crash leaves it cut (architecture.md, "Engine drivers"). It reads the
//! `tests:` entries (`test`, `result`, `fail` with `cpu-mask` and `time-to-fail`, the threads that
//! failed and their `data-miscompare`) and the final `exit:`. Everything else of the log is known
//! by its shape and skipped.

use super::stream::{Line, ParseLine, bounded};

/// The longest line: a `data-miscompare` row of hexadecimal data is about 100 bytes, a
/// `skip-reason` a few hundred, and `fail.cpu-mask` has a character per CPU of the run, up to 8192.
pub const MAX_LINE: usize = 16 * 1024;

/// The longest test name, string value or mask kept, in bytes.
const MAX_TEXT: usize = 128;

/// The failing threads kept of one failed test; more are counted.
const MAX_THREADS: usize = 64;

/// The miscompares kept of one failed test; more are counted.
const MAX_MISCOMPARES: usize = 8;

/// The result of one test run.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TestResult {
    /// `pass`.
    Pass,
    /// `fail`.
    Fail,
    /// `skip`: proves nothing.
    Skip,
    /// Any other word, such as `timed out` or `crash`: not a pass.
    Other(String),
}

/// The end of the log.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Exit {
    /// `exit: pass`.
    Pass,
    /// `exit: fail`.
    Fail,
    /// Any other word.
    Other(String),
}

/// A wrong value a test found (`data-miscompare`), each field as OpenDCDiag wrote it, cut to 128
/// bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Miscompare {
    /// The data type: `float`, `uint64_t`.
    pub kind: Option<String>,
    /// The address of the value.
    pub address: Option<String>,
    /// The value found.
    pub actual: Option<String>,
    /// The value due.
    pub expected: Option<String>,
    /// The bits that differ.
    pub mask: Option<String>,
}

/// A failed test, with what the log says about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failure {
    /// The test.
    pub test: String,
    /// `fail.cpu-mask`: a character per CPU of the run, `X` for a failed one; whole, as long as
    /// the line.
    pub cpu_mask: Option<String>,
    /// `fail.time-to-fail`, in seconds.
    pub time_to_fail: Option<f64>,
    /// The logical CPUs of the threads whose `state` is `failed`, at most 64.
    pub cpus: Vec<u32>,
    /// The data miscompares, at most 8.
    pub miscompares: Vec<Miscompare>,
    /// Failing threads and miscompares beyond the bounds.
    pub more: u32,
}

/// What the log says.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A test run begins: progress.
    TestStarted {
        /// The test.
        test: String,
    },
    /// A test run has its result: progress. A failure's details follow in [`Event::Failure`].
    Result {
        /// The test.
        test: String,
        /// The result.
        result: TestResult,
    },
    /// The details of a failed test, when its entry ends (or the log does).
    Failure(Failure),
    /// The final `exit:` line.
    Exit(Exit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    /// Before `tests:`.
    Header,
    /// Inside `tests:`.
    Tests,
    /// After `exit:`.
    End,
}

#[derive(Debug, Default)]
struct Entry {
    test: String,
    failed: bool,
    failure: Failure,
    /// The thread being read: its logical CPU, once known.
    thread_cpu: Option<u32>,
    /// The miscompare being read.
    miscompare: Option<Miscompare>,
}

impl Entry {
    fn close_miscompare(&mut self) {
        if let Some(miscompare) = self.miscompare.take() {
            if self.failure.miscompares.len() < MAX_MISCOMPARES {
                self.failure.miscompares.push(miscompare);
            } else {
                self.failure.more = self.failure.more.saturating_add(1);
            }
        }
    }
}

/// The parser of the log.
#[derive(Debug)]
pub struct Parser {
    section: Section,
    entry: Option<Entry>,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

impl Parser {
    /// A parser at the start of a log.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            section: Section::Header,
            entry: None,
        }
    }

    /// Ends the entry being read, handing out its failure.
    fn close_entry(&mut self, emit: &mut dyn FnMut(Event)) {
        if let Some(mut entry) = self.entry.take() {
            entry.close_miscompare();
            if entry.failed {
                entry.failure.test = entry.test;
                emit(Event::Failure(entry.failure));
            }
        }
    }

    /// A line inside an entry (indented), or `Line::Unknown`.
    fn entry_line(&mut self, line: &str, emit: &mut dyn FnMut(Event)) -> Line {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let text = line.trim();
        let Some(entry) = self.entry.as_mut() else {
            return shape(line);
        };
        if entry.miscompare.is_some() && indent < 7 {
            entry.close_miscompare();
        }
        if let Some(value) = text.strip_prefix("result:").filter(|_| indent == 2) {
            let result = match unquoted(value) {
                "pass" => TestResult::Pass,
                "fail" => TestResult::Fail,
                "skip" => TestResult::Skip,
                other => TestResult::Other(bounded(other, MAX_TEXT)),
            };
            entry.failed |= result == TestResult::Fail;
            emit(Event::Result {
                test: entry.test.clone(),
                result,
            });
            return Line::Known;
        }
        if let Some(flow) = text.strip_prefix("fail:").filter(|_| indent == 2) {
            entry.failure.cpu_mask = flow_value(flow, "cpu-mask").map(str::to_owned);
            entry.failure.time_to_fail = flow_value(flow, "time-to-fail")
                .and_then(|seconds| seconds.parse::<f64>().ok())
                .filter(|seconds| seconds.is_finite());
            return Line::Known;
        }
        if text.starts_with("- thread:") {
            entry.thread_cpu = None;
            return Line::Known;
        }
        if let Some(flow) = text.strip_prefix("id:") {
            entry.thread_cpu = flow_value(flow, "logical").and_then(|cpu| cpu.parse().ok());
            return Line::Known;
        }
        if let Some(state) = text.strip_prefix("state:")
            && unquoted(state) == "failed"
        {
            if let Some(cpu) = entry.thread_cpu {
                if entry.failure.cpus.len() < MAX_THREADS {
                    entry.failure.cpus.push(cpu);
                } else {
                    entry.failure.more = entry.failure.more.saturating_add(1);
                }
            }
            return Line::Known;
        }
        if text == "data-miscompare:" {
            entry.close_miscompare();
            entry.miscompare = Some(Miscompare::default());
            return Line::Known;
        }
        if let Some(miscompare) = entry.miscompare.as_mut()
            && let Some((key, value)) = text.split_once(':')
        {
            let value = Some(bounded(unquoted(value), MAX_TEXT));
            match key {
                "type" => miscompare.kind = value,
                "address" => miscompare.address = value,
                "actual" => miscompare.actual = value,
                "expected" => miscompare.expected = value,
                "mask" => miscompare.mask = value,
                _ => {}
            }
            return Line::Known;
        }
        shape(line)
    }
}

/// A value without its quotes and surrounding blanks.
fn unquoted(value: &str) -> &str {
    let value = value.trim();
    value
        .strip_prefix('\'')
        .and_then(|inner| inner.strip_suffix('\''))
        .or_else(|| {
            value
                .strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
        })
        .unwrap_or(value)
}

/// The value of `key` in a one-line flow mapping, `{ key: value, ... }`.
fn flow_value<'line>(flow: &'line str, key: &str) -> Option<&'line str> {
    let inner = flow.trim().strip_prefix('{')?;
    let inner = inner.strip_suffix('}').unwrap_or(inner);
    inner.split(',').find_map(|pair| {
        let (name, value) = pair.split_once(':')?;
        (name.trim() == key).then(|| unquoted(value))
    })
}

/// Whether a line has the shape of the log's YAML: a key, a list item, a comment, or a row of
/// hexadecimal data. A line of another shape is unknown.
fn shape(line: &str) -> Line {
    let text = line.trim();
    let key = |text: &str| {
        text.split_once(':').is_some_and(|(name, _)| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_- ".contains(&byte))
        })
    };
    let hex_row = !text.is_empty()
        && text
            .split_whitespace()
            .all(|word| word.len() == 2 && word.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let known = text.starts_with('#')
        || key(text)
        || text
            .strip_prefix("- ")
            .is_some_and(|item| key(item) || item.starts_with('{'))
        || hex_row;
    if known { Line::Known } else { Line::Unknown }
}

impl ParseLine for Parser {
    type Event = Event;
    const ENGINE: &'static str = "opendcdiag";
    const MAX_LINE: usize = MAX_LINE;

    fn parse(&mut self, line: &str, emit: &mut dyn FnMut(Event)) -> Line {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            return Line::Known;
        }
        let top_level = !line.starts_with(' ');
        match self.section {
            Section::Header => {
                if line == "tests:" {
                    self.section = Section::Tests;
                    return Line::Known;
                }
                if let Some(exit) = line.strip_prefix("exit:").and_then(exit_of) {
                    self.section = Section::End;
                    emit(Event::Exit(exit));
                    return Line::Known;
                }
                shape(line)
            }
            Section::Tests if top_level => {
                if let Some(test) = line.strip_prefix("- test:") {
                    self.close_entry(emit);
                    let test = bounded(unquoted(test), MAX_TEXT);
                    if test.is_empty() {
                        return Line::Unknown;
                    }
                    emit(Event::TestStarted { test: test.clone() });
                    self.entry = Some(Entry {
                        test,
                        ..Entry::default()
                    });
                    return Line::Known;
                }
                if let Some(exit) = line.strip_prefix("exit:").and_then(exit_of) {
                    self.close_entry(emit);
                    self.section = Section::End;
                    emit(Event::Exit(exit));
                    return Line::Known;
                }
                // Another top-level key ends the list of tests.
                self.close_entry(emit);
                shape(line)
            }
            Section::Tests => self.entry_line(line, emit),
            Section::End => shape(line),
        }
    }

    fn finish(&mut self, emit: &mut dyn FnMut(Event)) {
        self.close_entry(emit);
    }
}

fn exit_of(value: &str) -> Option<Exit> {
    Some(match unquoted(value) {
        "" => return None,
        "pass" => Exit::Pass,
        "fail" => Exit::Fail,
        other => Exit::Other(bounded(other, MAX_TEXT)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(log: &str) -> Vec<Event> {
        let mut parser = Parser::new();
        let mut events = Vec::new();
        for line in log.lines() {
            parser.parse(line, &mut |event| events.push(event));
        }
        parser.finish(&mut |event| events.push(event));
        events
    }

    #[test]
    fn a_failure_with_its_thread_and_miscompare() {
        let log = "tests:\n- test: eigen_gemm\n  result: fail\n  fail: { cpu-mask: 'X', time-to-fail: 6.536, seed: 'LCG:1'}\n  threads:\n  - thread: 0\n    id: { logical: 7, package: 0 }\n    state: failed\n    messages:\n    - level: error\n      data-miscompare:\n       type:        float\n       address:     '0x74d4'\n       actual:      '0xbf5f8db2 (-0x1.bf1b64p-1)'\n       expected:    '0xbf5f8cb2 (-0x1.bf1964p-1)'\n       mask:        '0x00000100'\n       actual data:\n        19 5d 40 54  3d ac\n- test: zlib\n  result: pass\nexit: fail\n";
        let events = events(log);
        assert_eq!(
            events[1],
            Event::Result {
                test: "eigen_gemm".to_owned(),
                result: TestResult::Fail
            }
        );
        let Event::Failure(failure) = &events[2] else {
            panic!("{events:?}");
        };
        assert_eq!(failure.cpus, [7]);
        assert_eq!(failure.cpu_mask.as_deref(), Some("X"));
        assert_eq!(failure.time_to_fail, Some(6.536));
        assert_eq!(failure.miscompares.len(), 1);
        assert_eq!(failure.miscompares[0].mask.as_deref(), Some("0x00000100"));
        assert_eq!(failure.miscompares[0].kind.as_deref(), Some("float"));
        assert_eq!(events.last(), Some(&Event::Exit(Exit::Fail)));
    }

    #[test]
    fn shapes() {
        assert_eq!(shape("  time-at-start: { elapsed: 0.0 }"), Line::Known);
        assert_eq!(shape("- { logical: 1 }"), Line::Known);
        assert_eq!(shape("        8c 5f bf df  e6 65"), Line::Known);
        assert_eq!(shape("}{]["), Line::Unknown);
        assert_eq!(shape("garbage without a colon"), Line::Unknown);
    }
}
