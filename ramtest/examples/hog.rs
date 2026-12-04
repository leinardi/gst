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

//! A memory hog for trying the worker's back-off by hand: it takes memory in steps at a given rate
//! and holds it until its standard input ends, as a background program that allocates beside a
//! running test would.
//!
//! `cargo run --release -p ramtest --example hog -- <MiB> [MiB per second]`

use std::io::{self, Read, Write};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

/// Bytes per page: touching one byte of each makes it resident.
const PAGE: usize = 4096;
/// The memory taken in one step.
const STEP_MIB: usize = 64;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(total_mib) = args.next().and_then(|value| value.parse::<usize>().ok()) else {
        let _written = writeln!(
            io::stderr(),
            "usage: hog <MiB> [MiB per second, default 1024]"
        );
        return ExitCode::from(2);
    };
    let rate = args
        .next()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1024)
        .max(1);
    let pause = Duration::from_millis((STEP_MIB * 1000 / rate) as u64);
    let mut held: Vec<Vec<u8>> = Vec::new();
    let mut taken = 0;
    while taken < total_mib {
        let mut step = vec![0u8; STEP_MIB << 20];
        for byte in step.iter_mut().step_by(PAGE) {
            *byte = 1;
        }
        held.push(step);
        taken += STEP_MIB;
        let _written = writeln!(io::stderr(), "hog: {taken} MiB");
        thread::sleep(pause);
    }
    let _written = writeln!(
        io::stderr(),
        "hog: holding {taken} MiB until standard input ends"
    );
    let _ended = io::stdin().read_to_end(&mut Vec::new());
    drop(held);
    ExitCode::SUCCESS
}
