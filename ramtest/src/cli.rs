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

//! The command line of `cautes-ramtest`.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::num::NonZeroUsize;
use std::thread;
use std::time::Duration;

use crate::patterns::{TESTS, Test};

const MIB: u64 = 1 << 20;

/// The help text.
pub const USAGE: &str = "\
cautes-ramtest [options]
  --size-mib N|auto    memory to test (default: auto, what is available less a reserve of a
                       tenth of the memory, at least min(1 GiB, a quarter of it)); at most what
                       is available less min(1 GiB, a quarter of the memory)
  --threads N          worker threads (default: one per logical CPU)
  --secs N             stop after N seconds
  --rounds N           stop after N rounds of all tests (default: 1 when --secs is not given)
  --tests a,b          tests to run, in this order (default: all)
  --seed N             seed of the random data (default: random)
  --hold-secs N        how long the hold test leaves the memory alone (default: 10)
  --max-swap-mib N     back off when more than this is read back from swap beyond the baseline
                       rate, or the worker's own swap exceeds it (default: 64)
  --max-pressure N     back off when the stall rate over the last second exceeds the baseline by
                       more than N percentage points (default: 10)
  --max-errors N       stop after this many errors (default: 10000)
  --error-details N    write the address and values of the first N errors only (default: 200)
  --no-lock            do not lock the memory
  --no-huge-pages      do not ask for transparent huge pages
Exit status: 0 passed or stopped, 1 errors found, 2 could not start, 3 backed off (swap, pressure,
fill timeout, lost readings).";

/// How much memory to test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// What is available, less a reserve.
    Auto,
    /// This many bytes.
    Bytes(u64),
}

/// Whether to lock the memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locking {
    /// Lock what the limit allows.
    Try,
    /// Do not try.
    Skip,
}

/// Whether to ask for transparent huge pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HugePages {
    /// Ask for them.
    Ask,
    /// Do not ask.
    Skip,
}

/// What the command line asks for.
#[derive(Clone, Debug)]
pub struct Options {
    /// Memory to test.
    pub size: Size,
    /// Worker threads.
    pub threads: NonZeroUsize,
    /// Stop after this long.
    pub time_limit: Option<Duration>,
    /// Stop after this many rounds.
    pub rounds: Option<u64>,
    /// The tests of a round, in order.
    pub tests: Vec<&'static Test>,
    /// The seed of the random data.
    pub seed: u64,
    /// How long the hold test leaves the memory alone.
    pub hold: Duration,
    /// Back off when more than this is read back from swap beyond the baseline rate, or own swap
    /// exceeds it, in KiB.
    pub max_swap_kib: u64,
    /// Back off when the stall rate exceeds the baseline by more than this, in percentage points.
    pub max_pressure: f64,
    /// Stop after this many errors; at least 1.
    pub max_errors: u64,
    /// Write the details of this many errors.
    pub error_details: u64,
    /// Whether to lock the memory.
    pub locking: Locking,
    /// Whether to ask for huge pages.
    pub huge_pages: HugePages,
}

/// What is wrong with a command line.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArgsError {
    /// An option without its value.
    #[error("{0} needs a value")]
    MissingValue(String),
    /// A value that does not parse.
    #[error("{flag}: not a valid value: {value}")]
    BadValue {
        /// The option.
        flag: String,
        /// Its value.
        value: String,
    },
    /// A test name that is not one of the eight.
    #[error("unknown test {0}; the tests are: {known}", known = test_names())]
    UnknownTest(String),
    /// An option that does not exist.
    #[error("unknown option {0}")]
    UnknownOption(String),
}

fn test_names() -> String {
    TESTS
        .iter()
        .map(|test| test.name)
        .collect::<Vec<_>>()
        .join(", ")
}

fn find_test(name: &str) -> Result<&'static Test, ArgsError> {
    TESTS
        .iter()
        .find(|test| test.name == name)
        .ok_or_else(|| ArgsError::UnknownTest(name.to_owned()))
}

/// A random seed, without reading the clock: the hasher keys of the standard library come from
/// the operating system's random source.
fn random_seed() -> u64 {
    RandomState::new().hash_one(0x5eed_u64)
}

/// Reads the options from the arguments after the program name.
///
/// # Errors
///
/// [`ArgsError`] for an unknown option or test, a missing or a malformed value.
pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, ArgsError> {
    let mut options = Options {
        size: Size::Auto,
        threads: thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
        time_limit: None,
        rounds: None,
        tests: TESTS.iter().collect(),
        seed: random_seed(),
        hold: Duration::from_secs(10),
        max_swap_kib: 64 * 1024,
        max_pressure: 10.0,
        max_errors: 10_000,
        error_details: 200,
        locking: Locking::Try,
        huge_pages: HugePages::Ask,
    };
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--no-lock" => {
                options.locking = Locking::Skip;
                continue;
            }
            "--no-huge-pages" => {
                options.huge_pages = HugePages::Skip;
                continue;
            }
            _ => {}
        }
        let value = args
            .next()
            .ok_or_else(|| ArgsError::MissingValue(flag.clone()))?;
        let bad = || ArgsError::BadValue {
            flag: flag.clone(),
            value: value.clone(),
        };
        let number = || value.parse::<u64>().map_err(|_| bad());
        match flag.as_str() {
            "--size-mib" if value == "auto" => options.size = Size::Auto,
            "--size-mib" => {
                options.size = Size::Bytes(number()?.checked_mul(MIB).ok_or_else(bad)?);
            }
            "--threads" => {
                options.threads = value.parse::<NonZeroUsize>().map_err(|_| bad())?;
            }
            "--secs" => options.time_limit = Some(Duration::from_secs(number()?)),
            "--rounds" => options.rounds = Some(number()?),
            "--tests" => {
                options.tests = value.split(',').map(find_test).collect::<Result<_, _>>()?;
            }
            "--seed" => options.seed = number()?,
            "--hold-secs" => options.hold = Duration::from_secs(number()?),
            "--max-swap-mib" => {
                options.max_swap_kib = number()?.checked_mul(1024).ok_or_else(bad)?;
            }
            "--max-pressure" => {
                options.max_pressure = value
                    .parse::<f64>()
                    .ok()
                    .filter(|percent| percent.is_finite() && *percent >= 0.0)
                    .ok_or_else(bad)?;
            }
            "--max-errors" => {
                // At least one: a limit of 0 would end a clean run as if it had reached it.
                options.max_errors = number()?;
                if options.max_errors == 0 {
                    return Err(bad());
                }
            }
            "--error-details" => options.error_details = number()?,
            _ => return Err(ArgsError::UnknownOption(flag)),
        }
    }
    if options.time_limit.is_none() && options.rounds.is_none() {
        options.rounds = Some(1);
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<Options, ArgsError> {
        parse(args.iter().map(|&arg| arg.to_owned()))
    }

    #[test]
    fn one_round_of_every_test_by_default() {
        let options = options(&[]).expect("no arguments are valid");
        assert_eq!(options.rounds, Some(1));
        assert_eq!(options.tests.len(), TESTS.len());
        assert_eq!(options.size, Size::Auto);
    }

    #[test]
    fn a_time_limit_removes_the_default_round_limit() {
        let options = options(&["--secs", "30", "--size-mib", "64"]).expect("valid arguments");
        assert_eq!(options.rounds, None);
        assert_eq!(options.time_limit, Some(Duration::from_secs(30)));
        assert_eq!(options.size, Size::Bytes(64 * MIB));
    }

    #[test]
    fn tests_keep_the_requested_order() {
        let options = options(&["--tests", "hold,random"]).expect("valid arguments");
        let names: Vec<&str> = options.tests.iter().map(|test| test.name).collect();
        assert_eq!(names, ["hold", "random"]);
    }

    #[test]
    fn bad_arguments_are_refused() {
        assert!(matches!(
            options(&["--tests", "nope"]),
            Err(ArgsError::UnknownTest(_))
        ));
        assert!(matches!(
            options(&["--size-mib"]),
            Err(ArgsError::MissingValue(_))
        ));
        assert!(matches!(
            options(&["--size-mib", "lots"]),
            Err(ArgsError::BadValue { .. })
        ));
        assert!(matches!(
            options(&["--size-mib", "18446744073709551615"]),
            Err(ArgsError::BadValue { .. })
        ));
        assert!(matches!(
            options(&["--threads", "0"]),
            Err(ArgsError::BadValue { .. })
        ));
        assert!(matches!(
            options(&["--max-pressure", "NaN"]),
            Err(ArgsError::BadValue { .. })
        ));
        assert!(matches!(
            options(&["--max-errors", "0"]),
            Err(ArgsError::BadValue { .. })
        ));
        assert!(matches!(
            options(&["--frobnicate", "1"]),
            Err(ArgsError::UnknownOption(_))
        ));
    }
}
