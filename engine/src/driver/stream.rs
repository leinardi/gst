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

//! Splitting a byte stream into capped lines for a parser, and a ring buffer for text that is kept
//! for diagnosis only.

use std::collections::VecDeque;

/// Whether a parser understood a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// A line of the documented format, with or without an event.
    Known,
    /// A line the parser does not understand: counted, logged once, never an event.
    Unknown,
}

/// A parser of one engine's lines.
pub trait ParseLine {
    /// What the parser reports.
    type Event;
    /// The engine, for the log.
    const ENGINE: &'static str;
    /// The longest line in bytes, its newline not counted; a longer one is discarded.
    const MAX_LINE: usize;

    /// Parses one complete line, without its newline, and hands its events to `emit`.
    fn parse(&mut self, line: &str, emit: &mut dyn FnMut(Self::Event)) -> Line;

    /// The end of the stream: hands out what the parser still holds, such as the details of a
    /// failed test whose entry was cut.
    fn finish(&mut self, _emit: &mut dyn FnMut(Self::Event)) {}
}

/// What a [`Reader`] has seen so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Bytes read.
    pub bytes: u64,
    /// Lines handed to the parser.
    pub lines: u64,
    /// Lines the parser did not understand, or that were not UTF-8.
    pub unknown: u64,
    /// Lines longer than the parser's cap, discarded up to their newline.
    pub overlong: u64,
    /// A last line without its newline, at the end of the stream: 0 or 1.
    pub cut: u64,
}

/// Splits a stream into lines for a parser. It keeps at most one line of
/// [`ParseLine::MAX_LINE`] bytes and reads any amount: a failure after hours of healthy output is
/// still seen.
#[derive(Debug)]
pub struct Reader<P> {
    parser: P,
    line: Vec<u8>,
    discarding: bool,
    counts: Counts,
}

impl<P: ParseLine> Reader<P> {
    /// A reader that hands its lines to `parser`.
    #[must_use]
    pub const fn new(parser: P) -> Self {
        Self {
            parser,
            line: Vec::new(),
            discarding: false,
            counts: Counts {
                bytes: 0,
                lines: 0,
                unknown: 0,
                overlong: 0,
                cut: 0,
            },
        }
    }

    /// Reads `bytes`, the next part of the stream, and hands the events of its complete lines to
    /// `emit`.
    pub fn feed(&mut self, bytes: &[u8], mut emit: impl FnMut(P::Event)) {
        self.counts.bytes = self
            .counts
            .bytes
            .saturating_add(u64::try_from(bytes.len()).unwrap_or(u64::MAX));
        let mut rest = bytes;
        while !rest.is_empty() {
            let (piece, ended) = match rest.iter().position(|byte| *byte == b'\n') {
                Some(end) => (&rest[..end], true),
                None => (rest, false),
            };
            rest = if ended { &rest[piece.len() + 1..] } else { &[] };
            if !self.discarding {
                if self.line.len() + piece.len() > P::MAX_LINE {
                    self.line.clear();
                    self.discarding = true;
                    self.counts.overlong += 1;
                } else {
                    self.line.extend_from_slice(piece);
                }
            }
            if ended {
                if self.discarding {
                    self.discarding = false;
                } else {
                    self.handle(&mut emit);
                }
            }
        }
    }

    /// The end of the stream: a last line without its newline was cut, and is counted, never
    /// parsed (`  result: pa` is not a result); then the parser hands out what it still holds.
    pub fn finish(&mut self, mut emit: impl FnMut(P::Event)) {
        if !self.discarding && !self.line.is_empty() {
            self.counts.cut += 1;
        }
        self.line.clear();
        self.discarding = false;
        self.parser.finish(&mut emit);
    }

    fn handle(&mut self, emit: &mut dyn FnMut(P::Event)) {
        self.counts.lines += 1;
        let line = std::mem::take(&mut self.line);
        let text = std::str::from_utf8(&line).map(|text| text.strip_suffix('\r').unwrap_or(text));
        let known = match text {
            Ok(text) => self.parser.parse(text, emit),
            Err(_) => Line::Unknown,
        };
        if known == Line::Unknown {
            self.counts.unknown += 1;
            if self.counts.unknown == 1 {
                tracing::warn!(
                    engine = P::ENGINE,
                    line = %String::from_utf8_lossy(&line[..line.len().min(120)]),
                    "a line the parser does not understand; further ones are only counted"
                );
            }
        }
        self.line = line;
        self.line.clear();
    }

    /// What the reader has seen.
    #[must_use]
    pub const fn counts(&self) -> Counts {
        self.counts
    }

    /// The bytes held for the line being read: never more than [`ParseLine::MAX_LINE`].
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.line.len()
    }

    /// The parser.
    #[must_use]
    pub const fn parser(&self) -> &P {
        &self.parser
    }
}

/// The last bytes of a stream that is not parsed, such as Mlucas's text output: kept for diagnosis,
/// never for a verdict.
#[derive(Clone, Debug)]
pub struct Tail {
    bytes: VecDeque<u8>,
    capacity: usize,
    dropped: u64,
}

impl Tail {
    /// A buffer of the last `capacity` bytes.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            bytes: VecDeque::with_capacity(capacity),
            capacity,
            dropped: 0,
        }
    }

    /// Appends `bytes`, dropping the oldest beyond the capacity.
    pub fn push(&mut self, bytes: &[u8]) {
        let keep = &bytes[bytes.len().saturating_sub(self.capacity)..];
        let skipped = bytes.len() - keep.len();
        let overflow = (self.bytes.len() + keep.len()).saturating_sub(self.capacity);
        self.bytes.drain(..overflow);
        self.bytes.extend(keep);
        self.dropped = self
            .dropped
            .saturating_add(u64::try_from(skipped + overflow).unwrap_or(u64::MAX));
    }

    /// The bytes kept, oldest first.
    #[must_use]
    pub fn contents(&self) -> Vec<u8> {
        self.bytes.iter().copied().collect()
    }

    /// How many bytes were dropped to keep within the capacity.
    #[must_use]
    pub const fn dropped(&self) -> u64 {
        self.dropped
    }
}

/// `text`, cut to at most `max` bytes at a character boundary.
#[must_use]
pub fn bounded(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    impl ParseLine for Echo {
        type Event = String;
        const ENGINE: &'static str = "echo";
        const MAX_LINE: usize = 8;

        fn parse(&mut self, line: &str, emit: &mut dyn FnMut(String)) -> Line {
            if line.starts_with('?') {
                return Line::Unknown;
            }
            emit(line.to_owned());
            Line::Known
        }
    }

    fn read(chunks: &[&[u8]]) -> (Vec<String>, Counts) {
        let mut reader = Reader::new(Echo);
        let mut lines = Vec::new();
        for chunk in chunks {
            reader.feed(chunk, |line| lines.push(line));
            assert!(reader.buffered() <= Echo::MAX_LINE);
        }
        reader.finish(|line| lines.push(line));
        (lines, reader.counts())
    }

    #[test]
    fn lines_split_across_reads_and_a_cut_last_line() {
        let (lines, counts) = read(&[b"ab", b"c\nde\r\n", b"f"]);
        assert_eq!(lines, ["abc", "de"]);
        assert_eq!(counts.lines, 2);
        assert_eq!(counts.cut, 1);
        assert_eq!(counts.bytes, 9);
    }

    #[test]
    fn an_overlong_line_is_discarded_to_its_newline() {
        let (lines, counts) = read(&[b"0123", b"45678", b"9\nok\n", b"?\n\xff\n"]);
        assert_eq!(lines, ["ok"]);
        assert_eq!(counts.overlong, 1);
        assert_eq!(counts.unknown, 2);
    }

    #[test]
    fn a_tail_keeps_the_last_bytes() {
        let mut tail = Tail::new(4);
        tail.push(b"ab");
        tail.push(b"cdef");
        assert_eq!(tail.contents(), b"cdef");
        tail.push(b"0123456789");
        assert_eq!(tail.contents(), b"6789");
        assert_eq!(tail.dropped(), 12);
    }

    #[test]
    fn bounded_cuts_at_a_character() {
        assert_eq!(bounded("héllo", 2), "h");
        assert_eq!(bounded("abc", 5), "abc");
    }
}
