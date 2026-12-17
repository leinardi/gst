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

//! The lines of `cautes-ramtest`, version 1 of the worker's protocol (architecture.md, "The worker's
//! protocol"). The golden file `ramtest/tests/golden/session.jsonl` is the fixture.
//!
//! `done.reason` is decoded as the worker wrote it, apart from the exit status: a worker that found
//! an error and then backed off ends `done` with `swap` and exits 1, and both facts are kept.

use super::stream::{Line, ParseLine, bounded};
use crate::test::Pattern;

/// The version of the protocol this parser reads.
pub const VERSION: u32 = 1;

/// The longest line: `started` and `progress` carry an entry per thread, about 60 bytes each, and a
/// machine has at most 8192 logical CPUs.
pub const MAX_LINE: usize = 1 << 20;

/// The longest notice detail kept, in bytes: the worker writes at most 80 characters.
const MAX_DETAIL: usize = 320;

/// What the worker is doing before the tests begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// Reading the system before the mapping is touched.
    Baseline,
    /// Taking the memory.
    Fill,
}

/// Why the fill waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pause {
    /// The stall rate is too high.
    Pressure,
    /// The next step would eat into the headroom.
    Available,
    /// `MemAvailable` cannot be read.
    Telemetry,
}

/// How a run ended, independent of its errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// The rounds or the time asked for.
    Complete,
    /// By command or the end of input.
    Stopped,
    /// The limit of errors.
    ErrorsLimit,
    /// The tested memory went to swap: a back-off.
    Swap,
    /// Memory pressure: a back-off.
    Pressure,
    /// The fill could not take the memory in time: a back-off.
    FillTimeout,
    /// A safety reading was lost: a back-off.
    TelemetryLost,
}

impl Reason {
    /// Whether the worker backed off to protect the system: "Short of Memory".
    #[must_use]
    pub const fn is_back_off(self) -> bool {
        match self {
            Self::Swap | Self::Pressure | Self::FillTimeout | Self::TelemetryLost => true,
            Self::Complete | Self::Stopped | Self::ErrorsLimit => false,
        }
    }
}

/// What a second read of a wrong word gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reread {
    /// The same wrong value.
    Same,
    /// The expected value.
    Correct,
    /// Neither.
    Other,
}

/// A warning of the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoticeKind {
    /// A line on its standard input that is no command.
    UnknownCommand,
    /// Memory pressure cannot be read.
    PressureUnavailable,
}

/// Where one thread is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct ThreadProgress {
    /// The running test, `None` before the first.
    pub test: Option<Pattern>,
    /// Its round, from 0.
    pub round: u64,
    /// Verification sweeps completed.
    pub sweeps: u64,
    /// Rounds completed: an optional field of version 1, none from a worker that does not write
    /// it.
    #[serde(default)]
    pub rounds: Option<u64>,
}

/// A wrong word. It is written back (in the run record) as the worker writes it, words in
/// hexadecimal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct MemoryError {
    /// The test that found it.
    pub test: Pattern,
    /// The thread.
    pub thread: u32,
    /// Its round.
    pub round: u64,
    /// The virtual address of the word.
    #[serde(deserialize_with = "hex", serialize_with = "to_hex")]
    pub address: u64,
    /// For the copy test, the address it was copied from.
    #[serde(deserialize_with = "optional_hex", serialize_with = "optional_to_hex")]
    pub source: Option<u64>,
    /// The value due.
    #[serde(deserialize_with = "hex", serialize_with = "to_hex")]
    pub expected: u64,
    /// The value read.
    #[serde(deserialize_with = "hex", serialize_with = "to_hex")]
    pub actual: u64,
    /// The bits that differ.
    #[serde(deserialize_with = "hex", serialize_with = "to_hex")]
    pub difference: u64,
    /// What a second read gave.
    #[serde(deserialize_with = "hex", serialize_with = "to_hex")]
    pub reread: u64,
    /// The second read compared with the first.
    pub reread_kind: Reread,
}

/// The worker's last line.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Done {
    /// How the run ended.
    pub reason: Reason,
    /// Wrong words, all of them.
    pub errors: u64,
    /// How many of them had an `error` line.
    pub detailed_errors: u64,
    /// `(bit, count)` for every bit ever wrong.
    #[serde(deserialize_with = "histogram")]
    pub bit_histogram: Vec<(u8, u64)>,
    /// Rounds completed by every thread.
    pub rounds: u64,
    /// Bytes written and read.
    pub bytes: u64,
    /// Notices written.
    pub notices: u64,
    /// Memory in huge pages before the mapping was dropped, in KiB.
    pub huge_pages_kib: Option<u64>,
}

/// What a line of the worker says. Fields the parser does not use (the times, the mapping, the
/// baseline) are not read.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum Event {
    /// The baseline or the fill, once a second.
    Preparing {
        /// The phase.
        phase: Phase,
        /// Bytes made resident.
        bytes: u64,
        /// Bytes to take.
        target_bytes: u64,
        /// Bytes locked.
        locked_bytes: u64,
        /// Why the fill waits.
        paused: Option<Pause>,
    },
    /// The tests begin.
    Started {
        /// Bytes under test.
        bytes: u64,
        /// Threads.
        threads: u32,
        /// The tests of a round.
        tests: Vec<Pattern>,
        /// Bytes locked.
        locked_bytes: u64,
        /// The lock limit, `None` when unlimited.
        lock_limit_bytes: Option<u64>,
        /// Whether huge pages were advised.
        huge_pages_advised: bool,
    },
    /// Once a second while the tests run.
    Progress {
        /// Bytes moved.
        bytes: u64,
        /// Bytes per second.
        rate: u64,
        /// Wrong words so far.
        errors: u64,
        /// The worker's own swap, in KiB.
        swap_kib: Option<u64>,
        /// System swap in use, in KiB.
        #[serde(default)]
        system_swap_kib: Option<u64>,
        /// System swap, in KiB: an optional field of version 1.
        #[serde(default)]
        system_swap_total_kib: Option<u64>,
        /// The stall rate, in percent.
        #[serde(deserialize_with = "percent")]
        pressure: Option<f64>,
        /// `MemAvailable`, in KiB.
        available_kib: Option<u64>,
        /// Each thread.
        threads: Vec<ThreadProgress>,
    },
    /// A wrong word.
    Error(MemoryError),
    /// A warning.
    Notice {
        /// What about.
        kind: NoticeKind,
        /// The detail, at most 320 bytes.
        #[serde(deserialize_with = "detail")]
        detail: String,
    },
    /// The last line.
    Done(Done),
}

#[derive(serde::Deserialize)]
struct Envelope {
    version: u32,
    #[serde(flatten)]
    event: Event,
}

/// The event of one line of the worker; `None` for a line of another version, an unknown event, a
/// missing or mistyped field, or a value the protocol does not have.
#[must_use]
pub fn parse_line(line: &str) -> Option<Event> {
    let envelope: Envelope = serde_json::from_str(line).ok()?;
    (envelope.version == VERSION).then_some(envelope.event)
}

/// A hexadecimal string of the protocol: `0x` and digits.
fn hex<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    let text: String = serde::Deserialize::deserialize(deserializer)?;
    text.strip_prefix("0x")
        .and_then(|digits| u64::from_str_radix(digits, 16).ok())
        .ok_or_else(|| serde::de::Error::custom("not a hexadecimal word"))
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's serialize_with passes the field by reference"
)]
fn to_hex<S: serde::Serializer>(word: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&format!("{word:#018x}"))
}

#[expect(
    clippy::ref_option,
    reason = "serde's serialize_with passes the field by reference"
)]
fn optional_to_hex<S: serde::Serializer>(
    word: &Option<u64>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match word {
        Some(word) => to_hex(word, serializer),
        None => serializer.serialize_none(),
    }
}

fn optional_hex<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<u64>, D::Error> {
    #[derive(serde::Deserialize)]
    struct Word(#[serde(deserialize_with = "hex", serialize_with = "to_hex")] u64);
    let word: Option<Word> = serde::Deserialize::deserialize(deserializer)?;
    Ok(word.map(|word| word.0))
}

/// A stall rate: a finite number, or `None`.
fn percent<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<f64>, D::Error> {
    let value: Option<f64> = serde::Deserialize::deserialize(deserializer)?;
    Ok(value.filter(|percent| percent.is_finite()))
}

/// A notice's detail, cut to 320 bytes.
fn detail<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text: String = serde::Deserialize::deserialize(deserializer)?;
    Ok(bounded(&text, MAX_DETAIL))
}

/// The bit histogram: at most 64 pairs of a bit below 64 and its count.
fn histogram<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(u8, u64)>, D::Error> {
    let pairs: Vec<[u64; 2]> = serde::Deserialize::deserialize(deserializer)?;
    if pairs.len() > 64 {
        return Err(serde::de::Error::custom("more than 64 bits"));
    }
    pairs
        .into_iter()
        .map(|[bit, count]| {
            u8::try_from(bit)
                .ok()
                .filter(|bit| *bit < 64)
                .map(|bit| (bit, count))
                .ok_or_else(|| serde::de::Error::custom("a bit beyond 63"))
        })
        .collect()
}

/// The parser of the worker's standard output.
#[derive(Clone, Copy, Debug, Default)]
pub struct Parser;

impl ParseLine for Parser {
    type Event = Event;
    const ENGINE: &'static str = "cautes-ramtest";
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
