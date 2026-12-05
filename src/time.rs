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

//! The application's wall time and local time zone, read through one place so they can be
//! replaced.
//!
//! Taken over from GX52's `src/time.rs` (same author and licence) at 33a4606.
//!
//! The monotonic clock that measures runs is `machine::time::Clock`; this one only dates things for
//! people. The demo mode sets a fixed time and zone before anything reads them.

use std::sync::OnceLock;

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

/// The sources, fixed by the first read or by [`set`].
static SOURCES: OnceLock<TimeSources> = OnceLock::new();

/// Where the application reads the wall time and the local time zone from.
pub(crate) struct TimeSources {
    /// The current time.
    pub(crate) now: Box<dyn Fn() -> Timestamp + Send + Sync>,
    /// The local time zone. It may read `/etc/localtime`, so it never runs on the main thread.
    pub(crate) local_zone: fn() -> TimeZone,
}

impl std::fmt::Debug for TimeSources {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TimeSources")
            .finish_non_exhaustive()
    }
}

/// The system's wall time: the one read of it in the application.
#[expect(
    clippy::disallowed_methods,
    reason = "this is the seam every other reader of the wall time goes through"
)]
fn system_now() -> Timestamp {
    Timestamp::now()
}

/// The sources in `cell`, fixed to the system's by the first read.
#[expect(
    clippy::disallowed_methods,
    reason = "this is the seam every other reader of the local zone goes through"
)]
fn sources_in(cell: &OnceLock<TimeSources>) -> &TimeSources {
    cell.get_or_init(|| TimeSources {
        now: Box::new(system_now),
        local_zone: TimeZone::system,
    })
}

/// Replaces the wall time and local zone for the whole process, for a mode that shows a fixed
/// time.
///
/// # Errors
///
/// `sources` back, when the sources were already set or read: a reader may already have shown the
/// system's time.
pub(crate) fn set(sources: TimeSources) -> Result<(), TimeSources> {
    SOURCES.set(sources)
}

/// The current time.
pub(crate) fn now() -> Timestamp {
    (sources_in(&SOURCES).now)()
}

/// The local time zone. It may block on file I/O, so it is read off the main thread.
pub(crate) fn local_zone() -> TimeZone {
    (sources_in(&SOURCES).local_zone)()
}

/// The current time in the local zone. It may block on file I/O, as [`local_zone`].
pub(crate) fn now_local() -> ZonedDateTime {
    now().to_zoned_datetime(local_zone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXED: &str = "2026-06-15T10:09:00Z";

    fn fixed() -> TimeSources {
        TimeSources {
            now: Box::new(|| FIXED.parse().expect("a valid instant")),
            local_zone: || TimeZone::UTC,
        }
    }

    #[test]
    fn set_sources_replace_the_system_ones() {
        let cell = OnceLock::new();
        assert!(cell.set(fixed()).is_ok());
        let sources = sources_in(&cell);
        assert_eq!((sources.now)().to_string(), FIXED);
        assert_eq!((sources.local_zone)(), TimeZone::UTC);
    }

    #[test]
    fn the_application_reads_what_was_set() {
        // The only test that touches the process-wide sources.
        assert!(set(fixed()).is_ok());
        assert_eq!(now().to_string(), FIXED);
        assert_eq!(local_zone(), TimeZone::UTC);
        assert_eq!(now_local().timestamp().to_string(), FIXED);
        assert!(set(fixed()).is_err());
    }

    #[test]
    fn the_sources_cannot_be_set_once_read() {
        let cell = OnceLock::new();
        let _ = sources_in(&cell);
        assert!(cell.set(fixed()).is_err());
    }
}
