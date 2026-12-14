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

//! The identity of a run across processes (architecture.md, "Desktop integration"): a nonce drawn
//! once per process with the run's number, since `StressRun::number` restarts at 1 in each
//! process. A notification's action and a close attempt carry it, so that one of an earlier run, or
//! of another process, is told apart.

use std::{
    fmt,
    hash::{BuildHasher as _, Hasher as _, RandomState},
    str::FromStr,
    sync::OnceLock,
};

/// A run of one process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RunToken {
    nonce: u64,
    number: u64,
}

impl RunToken {
    /// The run `number` of this process.
    pub(crate) fn of(number: u64) -> Self {
        Self {
            nonce: process_nonce(),
            number,
        }
    }

    /// The run `number` of a process whose nonce is 0, for the tests.
    #[cfg(test)]
    pub(crate) const fn for_tests(number: u64) -> Self {
        Self { nonce: 0, number }
    }

    /// The run `number` of the process whose nonce is `nonce`, for the tests.
    #[cfg(test)]
    pub(crate) const fn in_process(nonce: u64, number: u64) -> Self {
        Self { nonce, number }
    }

    /// The nonce of this process.
    pub(crate) fn this_process() -> u64 {
        process_nonce()
    }

    /// The process's nonce.
    pub(crate) const fn nonce(self) -> u64 {
        self.nonce
    }

    /// The run's number in its process.
    pub(crate) const fn number(self) -> u64 {
        self.number
    }
}

impl fmt::Display for RunToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:016x}:{}", self.nonce, self.number)
    }
}

impl FromStr for RunToken {
    type Err = ParseTokenError;

    /// Reads the form [`fmt::Display`] writes: `<nonce in hexadecimal>:<number>`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (nonce, number) = text.split_once(':').ok_or(ParseTokenError)?;
        Ok(Self {
            nonce: u64::from_str_radix(nonce, 16).map_err(|_| ParseTokenError)?,
            number: number.parse().map_err(|_| ParseTokenError)?,
        })
    }
}

/// A text that is not a run's token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ParseTokenError;

impl fmt::Display for ParseTokenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("not a run's token")
    }
}

impl std::error::Error for ParseTokenError {}

/// The nonce of this process: random keys over the time and the process ID, drawn once.
fn process_nonce() -> u64 {
    static NONCE: OnceLock<u64> = OnceLock::new();
    *NONCE.get_or_init(|| {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_i64(gtk::glib::real_time());
        hasher.write_u32(std::process::id());
        hasher.finish()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_reads_back_what_it_writes() {
        let token = RunToken::of(7);
        assert_eq!(token.to_string().parse(), Ok(token));
        assert_eq!(
            "00000000000000ff:3".parse(),
            Ok(RunToken::in_process(255, 3))
        );
        for text in ["", "ff", "ff:", ":3", "zz:3", "ff:-1", "ff:3:4"] {
            assert_eq!(text.parse::<RunToken>(), Err(ParseTokenError), "{text:?}");
        }
    }

    #[test]
    fn a_token_is_its_process_and_its_number() {
        let first = RunToken::of(1);
        assert_eq!(first, RunToken::of(1), "one nonce per process");
        assert_ne!(first, RunToken::of(2));
        assert_ne!(first, RunToken::for_tests(1), "another process");
        assert_eq!(first.number(), 1);
        assert_eq!(
            first.to_string(),
            format!("{:016x}:1", first.nonce()),
            "how an action's target carries it"
        );
    }
}
