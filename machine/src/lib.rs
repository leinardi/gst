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

//! Reads the machine: topology, CPU features, sensors, counters, memory modules, SPD and firmware
//! names. It starts no process and writes nothing (but the temporary trees of the `test-util`
//! feature, for tests), and depends on no GLib or GTK crate.
//!
//! Every read goes through a [`Root`], the directory that stands for `/`, so that a recorded tree
//! ([`recording`]) is as good as a live one. Every item is a [`Reading`]: a value, or no value with
//! the [`Reason`]. Serial numbers are [`Private`]. [`compare`] tells what a sandbox reads
//! differently from the host.

pub mod capture;
pub mod clock;
pub mod compare;
pub mod counters;
pub mod cpulist;
pub mod derived;
pub mod features;
pub mod load;
pub mod memory;
pub mod power;
mod private;
mod reading;
pub mod recording;
pub mod redact;
mod root;
pub mod sampler;
pub mod sensors;
mod snapshot;
pub mod spd;
pub mod statistics;
pub mod system;
#[cfg(feature = "test-util")]
pub mod test_util;
pub mod time;
pub mod topology;
pub mod validate;

pub use crate::{
    private::Private,
    reading::{Reading, Reason},
    root::{Bound, Failure, Outcome, Root},
    snapshot::Snapshot,
};
