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

//! What a reader gives for one item: a value, or no value with its reason.

use std::fmt;

use serde::{Deserialize, Serialize};

use std::str::FromStr;

use crate::root::{Bound, Failure, Root};

/// A value, or no value with the reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading<T> {
    /// The value.
    Value(T),
    /// No value, and why.
    NoValue(Reason),
}

impl<T> Reading<T> {
    /// The value, if there is one.
    #[must_use]
    pub const fn value(&self) -> Option<&T> {
        match self {
            Self::Value(value) => Some(value),
            Self::NoValue(_) => None,
        }
    }

    /// A reading of a reference to the value.
    #[must_use]
    pub const fn as_ref(&self) -> Reading<&T> {
        match self {
            Self::Value(value) => Reading::Value(value),
            Self::NoValue(reason) => Reading::NoValue(*reason),
        }
    }

    /// Applies `function` to the value.
    #[must_use]
    pub fn map<U>(self, function: impl FnOnce(T) -> U) -> Reading<U> {
        match self {
            Self::Value(value) => Reading::Value(function(value)),
            Self::NoValue(reason) => Reading::NoValue(reason),
        }
    }
}

/// The reading of a field a snapshot leaves out of its serialisation, once read back: a replayed
/// record never saw it.
pub(crate) const fn not_recorded<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotRecorded)
}

impl<T> From<Result<T, Failure>> for Reading<T> {
    fn from(outcome: Result<T, Failure>) -> Self {
        match outcome {
            Ok(value) => Self::Value(value),
            Err(failure) => Self::NoValue(Reason::from(failure)),
        }
    }
}

/// Why an item has no value. The interface translates it; `Display` is the English text for logs
/// and the harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Reason {
    /// The file does not exist.
    NoSuchFile,
    /// A replayed recording never saw the file.
    NotRecorded,
    /// The file exists and has no value now.
    NoValueNow,
    /// Reading it needs administrator rights.
    NeedsPrivileges,
    /// The file is larger than expected; it is not parsed.
    InputTooLarge {
        /// The bound it exceeded.
        bound: Bound,
    },
    /// The file is not text.
    NotText,
    /// The file could not be read.
    Unreadable {
        /// The error number, if there is one.
        errno: Option<i32>,
    },
    /// The contents do not have the expected form.
    Malformed,
    /// The value is outside what any machine has.
    Implausible,
    /// The file is there, but has no entry for this item.
    NotListed,
    /// The machine does not expose the SPD of these modules.
    NotExposed,
    /// An SPD image was found, but no slot is identified as its own.
    SlotUnknown,
    /// The source's read is still in flight at the sample's deadline.
    StillReading,
    /// The source was slow, and is read less often until a read meets its deadline.
    ReadLessOften,
    /// No source of the sampler reads it.
    NotSampled,
    /// Several channels share the identity that names it, and none is picked for it.
    Ambiguous,
}

impl From<Failure> for Reason {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Absent => Self::NoSuchFile,
            Failure::NotRecorded => Self::NotRecorded,
            Failure::NoValueNow => Self::NoValueNow,
            Failure::Denied => Self::NeedsPrivileges,
            Failure::TooLarge { bound } => Self::InputTooLarge { bound },
            Failure::NotText => Self::NotText,
            Failure::Unreadable { errno } => Self::Unreadable { errno },
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchFile => formatter.write_str("no such file"),
            Self::NotRecorded => formatter.write_str("not recorded"),
            Self::NoValueNow => formatter.write_str("no value now"),
            Self::NeedsPrivileges => formatter.write_str("needs administrator rights"),
            Self::InputTooLarge { .. } => formatter.write_str("input larger than expected"),
            Self::NotText => formatter.write_str("not text"),
            Self::Unreadable { errno: Some(errno) } => {
                write!(formatter, "unreadable (error {errno})")
            }
            Self::Unreadable { errno: None } => formatter.write_str("unreadable"),
            Self::Malformed => formatter.write_str("malformed"),
            Self::Implausible => formatter.write_str("implausible value"),
            Self::NotListed => formatter.write_str("not listed"),
            Self::NotExposed => formatter.write_str("not exposed for these modules"),
            Self::SlotUnknown => formatter.write_str("SPD found, slot unknown"),
            Self::StillReading => formatter.write_str("no value now (still reading)"),
            Self::ReadLessOften => formatter.write_str("read less often after a slow read"),
            Self::NotSampled => formatter.write_str("not sampled"),
            Self::Ambiguous => formatter.write_str("several channels share its identity"),
        }
    }
}

/// The small attribute at `path` (a sysfs file of one value), trimmed and parsed; a value that
/// does not parse is [`Reason::Malformed`].
pub(crate) fn read_attribute<T: FromStr>(root: &Root, path: &str) -> Reading<T> {
    match root.read_text(path, Bound::ATTRIBUTE) {
        Ok(text) => text
            .trim()
            .parse()
            .map_or(Reading::NoValue(Reason::Malformed), Reading::Value),
        Err(failure) => Reading::NoValue(failure.into()),
    }
}

/// The small text attribute at `path`, trimmed.
pub(crate) fn read_string(root: &Root, path: &str) -> Reading<String> {
    root.read_text(path, Bound::ATTRIBUTE)
        .map(|text| text.trim().to_owned())
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_becomes_its_reason() {
        let reading: Reading<String> = Err(Failure::TooLarge {
            bound: Bound::ATTRIBUTE,
        })
        .into();
        assert_eq!(
            reading,
            Reading::NoValue(Reason::InputTooLarge {
                bound: Bound::ATTRIBUTE
            })
        );
        assert_eq!(
            Reason::InputTooLarge {
                bound: Bound::ATTRIBUTE
            }
            .to_string(),
            "input larger than expected"
        );
        assert_eq!(
            Reason::from(Failure::NotRecorded).to_string(),
            "not recorded"
        );
    }
}
