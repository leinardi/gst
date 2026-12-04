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

//! Values that identify a machine or a part of it, such as serial numbers.

use std::fmt;

/// A value that identifies a machine or a part of it. It has no `Display` and no `Serialize`, so it
/// cannot reach a snapshot or a log by accident (a field of this type in a serialised struct needs
/// `#[serde(skip)]`); its `Debug` shows nothing of it. [`Private::expose`] reads it.
#[derive(Clone, PartialEq, Eq, Hash, Default)]
pub struct Private<T>(T);

impl<T> Private<T> {
    /// Marks `value` as private.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self(value)
    }

    /// The value; every use of it is a decision to let it out.
    #[must_use]
    pub const fn expose(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Private<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Private(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_value() {
        let serial = Private::new("1234ABCD".to_owned());
        assert_eq!(format!("{serial:?}"), "Private(..)");
        assert_eq!(serial.expose(), "1234ABCD");
    }
}
