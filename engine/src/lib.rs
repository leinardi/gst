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

//! Tests, sequences, engine drivers, the supervisor, verdicts, safety stops, the cooling analysis
//! and run records. It depends on no GLib or GTK crate.

pub mod cooling;
pub mod driver;
pub mod estimate;
pub mod files;
pub mod inventory;
pub mod lock;
pub mod plan;
pub mod process;
pub mod record;
pub mod retest;
pub mod safety;
pub mod schedule;
pub mod sequence;
pub mod session;
pub mod state;
pub mod supervisor;
pub mod terminal;
pub mod test;
pub mod trial;
