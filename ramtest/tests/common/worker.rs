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

//! A worker process for the integration tests, with its standard input held open and its lines
//! read by a thread.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use ramtest::clock::{Clock, SystemClock};
use serde_json::Value;

/// The `event` of a line.
pub fn kind(event: &Value) -> &str {
    event["event"].as_str().unwrap_or_default()
}

/// A `gst-ramtest` process with its standard input held open and its lines read by a thread.
pub struct Worker {
    pub child: Child,
    pub stdin: Option<ChildStdin>,
    lines: Receiver<(Duration, String)>,
    pub clock: SystemClock,
    /// Every line received so far.
    pub seen: Vec<Value>,
}

impl Worker {
    /// Starts the worker with `args`.
    pub fn start(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_gst-ramtest"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("gst-ramtest starts");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stdin = child.stdin.take();
        let clock = SystemClock::new();
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send((clock.now(), line)).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            clock,
            seen: Vec::new(),
        }
    }

    /// Waits up to `timeout` for a line of `event`, collecting every line before it.
    pub fn wait_for(&mut self, event: &str, timeout: Duration) -> Option<Value> {
        let deadline = self.clock.now() + timeout;
        loop {
            let left = deadline.saturating_sub(self.clock.now());
            match self.lines.recv_timeout(left) {
                Ok((_, line)) => {
                    let value: Value = serde_json::from_str(&line)
                        .unwrap_or_else(|error| panic!("not JSON ({error}): {line}"));
                    self.seen.push(value.clone());
                    if kind(&value) == event {
                        return Some(value);
                    }
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Sends one command line.
    pub fn send(&mut self, command: &str) {
        let stdin = self.stdin.as_mut().expect("standard input is still open");
        writeln!(stdin, "{command}").expect("the command is written");
        stdin.flush().expect("the command is flushed");
    }

    /// Closes standard input: the end of input is a stop.
    pub fn close_input(&mut self) {
        self.stdin = None;
    }

    /// Waits up to `timeout` for the process to exit; its status and how long it took.
    pub fn wait_exit(&mut self, timeout: Duration) -> Option<(ExitStatus, Duration)> {
        let from = self.clock.now();
        loop {
            if let Some(status) = self.child.try_wait().expect("the child can be waited for") {
                return Some((status, self.clock.now().saturating_sub(from)));
            }
            if self.clock.now().saturating_sub(from) > timeout {
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Reads the remaining lines, up to the end of the output.
    pub fn drain(&mut self) {
        while let Ok((_, line)) = self.lines.recv_timeout(Duration::from_secs(5)) {
            let value: Value = serde_json::from_str(&line)
                .unwrap_or_else(|error| panic!("not JSON ({error}): {line}"));
            self.seen.push(value);
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _killed = self.child.kill();
        let _reaped = self.child.wait();
    }
}
