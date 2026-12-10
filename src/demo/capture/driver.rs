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
//
// Taken over from GX52's src/screenshots/capture/driver.rs (same author and licence) at 3ff21b7;
// the shots are named at run time here, so their names are owned.

//! The order of the capture, without GTK: set a shot up, poll until it is ready, wait for
//! frames, poll it once more and capture it if it is still ready (else poll until it is, and wait
//! again), and go on; a capture that drew nothing is polled again too. Or fail, naming the shot
//! and the condition.

use std::time::Duration;

/// How many frame-clock ticks pass between a ready shot and its capture, so the last layout is
/// painted.
pub(crate) const FRAMES_BEFORE_CAPTURE: u32 = 2;

/// What the driver knows of a shot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShotPlan {
    /// The shot's name: its PNG file name without the extension.
    pub(crate) name: String,
    /// How long the shot may take to become ready after its set-up.
    pub(crate) timeout: Duration,
}

/// What happened since the driver's last action. Every input carries the time elapsed since the
/// run started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    /// The run starts.
    Start,
    /// The shot was polled: ready, or the first condition that does not hold yet.
    Polled(Result<(), &'static str>),
    /// The frame clock ticked.
    Frame,
    /// Time passed while waiting for a frame.
    Idle,
    /// The shot was saved.
    Captured,
}

/// What the GTK side does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// Sets shot `index` up, then polls it.
    SetUp(usize),
    /// Polls shot `index` again later.
    Poll(usize),
    /// Waits for the next frame-clock tick, or reports [`Input::Idle`].
    WaitFrame,
    /// Captures shot `index`.
    Capture(usize),
    /// Every shot is saved.
    Done,
    /// The run failed.
    Fail {
        /// The shot that failed.
        shot: String,
        /// The condition that never held.
        condition: &'static str,
    },
}

/// Where the run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    NotStarted,
    /// Polling shot `index`, set up at `since`.
    Polling {
        index: usize,
        since: Duration,
    },
    /// Shot `index`, set up at `since`, is ready; `left` frames still to come; `confirmed`
    /// once it was found still ready after them.
    Frames {
        index: usize,
        since: Duration,
        left: u32,
        confirmed: bool,
    },
    /// The frames of shot `index` have passed: it is polled once more, since something may have
    /// changed it meanwhile (a layout that moved a scrolled view, say). Still ready, it is
    /// captured after as many frames again, once what the poll itself changed is laid out: a
    /// tick comes before its frame's layout, so a capture at the first tick would find the
    /// widgets the poll changed waiting for theirs, and drawing nothing.
    Confirming {
        index: usize,
        since: Duration,
    },
    /// Shot `index`, set up at `since`, is being captured.
    Capturing {
        index: usize,
        since: Duration,
    },
    Finished,
}

/// The run's state machine: see the module documentation.
#[derive(Debug)]
pub(crate) struct Driver {
    shots: Vec<ShotPlan>,
    /// The longest the whole run may take, frame waits included.
    deadline: Duration,
    state: State,
}

impl Driver {
    /// A run of `shots`, in order, that fails once `deadline` has passed.
    pub(crate) fn new(shots: Vec<ShotPlan>, deadline: Duration) -> Self {
        Self {
            shots,
            deadline,
            state: State::NotStarted,
        }
    }

    /// The next action, after `input` at `elapsed` since the run started.
    ///
    /// # Panics
    ///
    /// When `input` cannot come in the current state: the GTK side broke the protocol.
    pub(crate) fn step(&mut self, input: Input, elapsed: Duration) -> Action {
        let action = self.next(input, elapsed);
        if let Action::Fail { .. } | Action::Done = action {
            self.state = State::Finished;
        }
        action
    }

    fn next(&mut self, input: Input, elapsed: Duration) -> Action {
        if let Some(index) = self.current()
            && elapsed > self.deadline
        {
            return Action::Fail {
                shot: self.shots[index].name.clone(),
                condition: "the run finished within its overall deadline",
            };
        }
        match (self.state, input) {
            (State::NotStarted, Input::Start) => self.set_up(0, elapsed),
            (State::Polling { index, since }, Input::Polled(result)) => match result {
                Ok(()) => {
                    self.state = State::Frames {
                        index,
                        since,
                        left: FRAMES_BEFORE_CAPTURE,
                        confirmed: false,
                    };
                    Action::WaitFrame
                }
                Err(condition) if elapsed.saturating_sub(since) > self.shots[index].timeout => {
                    Action::Fail {
                        shot: self.shots[index].name.clone(),
                        condition,
                    }
                }
                Err(_) => Action::Poll(index),
            },
            (
                State::Frames {
                    index,
                    since,
                    left,
                    confirmed,
                },
                Input::Frame,
            ) => {
                if left > 1 {
                    self.state = State::Frames {
                        index,
                        since,
                        left: left - 1,
                        confirmed,
                    };
                    Action::WaitFrame
                } else if confirmed {
                    self.state = State::Capturing { index, since };
                    Action::Capture(index)
                } else {
                    self.state = State::Confirming { index, since };
                    Action::Poll(index)
                }
            }
            (State::Confirming { index, since }, Input::Polled(Ok(()))) => {
                self.state = State::Frames {
                    index,
                    since,
                    left: FRAMES_BEFORE_CAPTURE,
                    confirmed: true,
                };
                Action::WaitFrame
            }
            // No longer ready, or captured blank: polled again from where it was set up, so its
            // timeout still holds.
            (
                State::Confirming { index, since } | State::Capturing { index, since },
                Input::Polled(Err(condition)),
            ) => {
                self.state = State::Polling { index, since };
                self.next(Input::Polled(Err(condition)), elapsed)
            }
            (State::Frames { .. }, Input::Idle) => Action::WaitFrame,
            (State::Capturing { index, .. }, Input::Captured) => self.set_up(index + 1, elapsed),
            (state, input) => panic!("capture driver: {input:?} cannot come in {state:?}"),
        }
    }

    /// Sets shot `index` up, or ends the run when there is none.
    fn set_up(&mut self, index: usize, elapsed: Duration) -> Action {
        if index < self.shots.len() {
            self.state = State::Polling {
                index,
                since: elapsed,
            };
            Action::SetUp(index)
        } else {
            Action::Done
        }
    }

    /// The shot the run is at, if it is running.
    fn current(&self) -> Option<usize> {
        match self.state {
            State::Polling { index, .. }
            | State::Frames { index, .. }
            | State::Confirming { index, .. }
            | State::Capturing { index, .. } => Some(index),
            State::NotStarted | State::Finished => None,
        }
    }
}

#[cfg(test)]
mod tests;
