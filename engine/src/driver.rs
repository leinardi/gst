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

//! The engine drivers: how to read what each engine reports. This module holds the parsers; the
//! supervisor (M3, task 5) starts the processes and applies the verdict rules to their events.
//!
//! What an engine prints is untrusted input (architecture.md, "Untrusted input"): every parser caps
//! the length of a line and what it keeps, never caps how much it reads, counts what it does not
//! understand, and turns only the documented signals into events.

pub mod mlucas;
pub mod opendcdiag;
pub mod ramtest;
pub mod stream;
