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

//! `cautes-ramtest`, the memory test worker. Its library, `ramtest`, does the work; this reads the
//! command line and turns the outcome into the exit status.

use std::io::{self, Write};
use std::process::ExitCode;

use ramtest::cli;
use ramtest::clock::SystemClock;
use ramtest::output::Output;
use ramtest::run::{self, Environment, Status};
use ramtest::system::LiveSystem;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        let _written = writeln!(io::stdout(), "{}", cli::USAGE);
        return ExitCode::SUCCESS;
    }
    let outcome = cli::parse(args.into_iter())
        .map_err(|error| error.to_string())
        .and_then(|options| {
            let environment = Environment::new(
                Box::new(LiveSystem),
                Box::new(SystemClock::new()),
                Output::new(Box::new(io::stdout())),
                Box::new(io::stdin()),
            );
            run::run(&options, environment).map_err(|error| error.to_string())
        });
    match outcome {
        Ok(status) => ExitCode::from(u8::from(status)),
        Err(message) => {
            let _written = writeln!(io::stderr(), "cautes-ramtest: {message}");
            ExitCode::from(u8::from(Status::CouldNotStart))
        }
    }
}
