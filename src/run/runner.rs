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

//! What runs a run, behind the same messages: the engine's session on a thread "cautes-run", a script
//! of events (the tests), or a player of its own (the demo's scripted runs, `crate::demo::player`),
//! so the window cannot tell one from the other.

use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool, mpsc},
    thread,
    time::Duration,
};

use engine::{
    record::{RunSensors, WriterDone},
    session::{self, Ended, Environment, LastStepCooling, Planned, StartError, Stop, StopRequest},
    state::Setup,
    supervisor::{EventKind, RunEvent},
};
use machine::time::{Clock, SystemClock};

use super::reduce::{self, Input, Message, Reducer};

/// How a script ends: what the session would have returned, given the stop asked for, if any.
pub(crate) type ScriptEnd =
    Box<dyn FnOnce(Option<StopRequest>) -> Result<Ended, StartError> + Send>;

/// A scripted run: its events on its own clock, played `speed` times faster than real time.
pub(crate) struct Script {
    /// The setup the events belong to.
    pub(crate) setup: Setup,
    /// The events, in order of their time.
    pub(crate) events: Vec<RunEvent>,
    /// How many times faster than real time.
    pub(crate) speed: u32,
    /// The cooling analysis of its last step, a Cooling test, as a session would make it.
    pub(crate) cooling: Option<LastStepCooling>,
    /// What it returns.
    pub(crate) end: ScriptEnd,
}

impl std::fmt::Debug for Script {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Script")
            .field("events", &self.events.len())
            .field("speed", &self.speed)
            .finish_non_exhaustive()
    }
}

/// What a run's thread returned.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one value a run, moved once from its thread to the main loop: boxing saves nothing"
)]
pub(crate) enum Returned {
    /// What the session returned, or a script in its stead.
    Session(Result<Ended, StartError>),
    /// The demo froze the machine: the run is gone, and its record was left as a machine that
    /// froze leaves it, without a result (`Recorder::abandon`).
    Frozen {
        /// The record's directory.
        directory: PathBuf,
        /// Resolves once the record's writer has written its last lines.
        writer: WriterDone,
    },
}

/// A run that plays itself on its own clock: the demo's scripted runs.
pub(crate) trait Play: Send {
    /// The setup its events belong to.
    fn setup(&self) -> Setup;

    /// Its clock: every event's time, and the elapsed time the reducer reads.
    fn clock(&self) -> Arc<dyn Clock>;

    /// The cooling analysis of its last step, a Cooling test, as a session would make it; taken
    /// once, before it plays.
    fn take_cooling(&mut self) -> Option<LastStepCooling>;

    /// What the window tells about the run beyond its setup.
    fn outline(&self) -> super::Outline;

    /// Plays the run until its end, a stop of `stop`, or a freeze, handing every event to
    /// `on_event` in order.
    fn play(self: Box<Self>, stop: &Stop, on_event: &mut dyn FnMut(&RunEvent)) -> Returned;
}

/// What runs a run.
pub(crate) enum Runner {
    /// The engine's session.
    Session {
        /// What runs.
        planned: Box<Planned>,
        /// Where and with what.
        environment: Environment,
        /// The processor's reported temperature limit, for the cooling analysis.
        temperature_limit: Option<i64>,
        /// What the window tells about it.
        outline: Box<super::Outline>,
    },
    /// A script.
    Script(Script),
    /// A player of its own.
    Player(Box<dyn Play>),
}

impl std::fmt::Debug for Runner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Session { planned, .. } => formatter
                .debug_struct("Session")
                .field("title", &planned.info.title)
                .finish_non_exhaustive(),
            Self::Script(script) => script.fmt(formatter),
            Self::Player(_) => formatter.write_str("Player"),
        }
    }
}

/// A clock that runs `speed` times faster than real time from its creation.
#[derive(Debug)]
pub(crate) struct ScaledClock {
    real: SystemClock,
    start: Duration,
    speed: u32,
}

impl ScaledClock {
    /// A clock at 0 now.
    pub(crate) fn new(speed: u32) -> Self {
        let real = SystemClock::new();
        Self {
            start: real.now(),
            real,
            speed: speed.max(1),
        }
    }
}

/// How often a waiting script looks at its stop.
const STOP_POLL: Duration = Duration::from_millis(20);

impl Clock for ScaledClock {
    fn now(&self) -> Duration {
        self.real
            .now()
            .saturating_sub(self.start)
            .checked_mul(self.speed)
            .unwrap_or(Duration::MAX)
    }

    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) -> bool {
        loop {
            if stop.load(std::sync::atomic::Ordering::Acquire) {
                return false;
            }
            let now = self.now();
            if now >= deadline {
                return true;
            }
            thread::sleep((deadline.saturating_sub(now) / self.speed).min(STOP_POLL));
        }
    }
}

/// Starts `runner` as the application's run `run`: the run's thread and the reducer's, which
/// hands every message to `send` until it says the main loop no longer listens. `efficiency` are
/// the logical CPUs of the efficiency cores, on a processor with two kinds; `sensors` are the
/// run's own sensors, decided at its start; `stop` is the run's stop.
///
/// # Errors
///
/// When a thread cannot be started.
pub(crate) fn start(
    run: u64,
    runner: Runner,
    efficiency: BTreeSet<u32>,
    sensors: Option<&RunSensors>,
    stop: Arc<Stop>,
    send: impl Fn(Message) -> bool + Send + 'static,
) -> io::Result<()> {
    let (inputs, received) = mpsc::channel::<Input>();
    let mut runner = runner;
    let (reducer, clock): (Reducer, Arc<dyn Clock>) = match &mut runner {
        Runner::Session {
            planned,
            environment,
            temperature_limit,
            ..
        } => (
            Reducer::new(
                planned.info.setup.clone(),
                LastStepCooling::of(planned, *temperature_limit),
            ),
            Arc::clone(&environment.clock),
        ),
        Runner::Script(script) => (
            Reducer::new(script.setup.clone(), script.cooling.take()),
            Arc::new(ScaledClock::new(script.speed)),
        ),
        Runner::Player(player) => (
            Reducer::new(player.setup(), player.take_cooling()),
            player.clock(),
        ),
    };
    let mut reducer = reducer.with_efficiency(efficiency);
    if let Some(sensors) = sensors {
        reducer = reducer.with_sensors(sensors);
    }
    let reducer_clock = Arc::clone(&clock);
    let reducing = thread::Builder::new()
        .name("cautes-run-reduce".to_owned())
        .spawn(move || reduce::reduce(run, reducer, &received, &reducer_clock, &send))?;
    let running = thread::Builder::new()
        .name("cautes-run".to_owned())
        .spawn(move || {
            let mut on_event = |event: &RunEvent| {
                crate::log::run_event(event);
                // The reducer outlives the run's thread; a send fails only once it has panicked.
                drop(inputs.send(Input::Event(Box::new(event.clone()))));
            };
            let returned = match runner {
                Runner::Session {
                    planned,
                    environment,
                    ..
                } => Returned::Session(session::run(&planned, &environment, &stop, on_event)),
                Runner::Script(script) => {
                    let speed = script.speed.max(1);
                    Returned::Session(play(script, clock.as_ref(), speed, &stop, on_event))
                }
                Runner::Player(player) => player.play(&stop, &mut on_event),
            };
            drop(inputs.send(Input::Returned(Box::new(returned))));
        });
    match running {
        Ok(_) => Ok(()),
        Err(error) => {
            // The reducer sees its input closed and sends an end without a return.
            drop(reducing);
            Err(error)
        }
    }
}

/// Plays `script` on `clock`, which runs `speed` times faster than real time, until its last event
/// or a stop: a stop adds "Stopping" and "Finished" at the time it was seen.
fn play(
    script: Script,
    clock: &dyn Clock,
    speed: u32,
    stop: &Stop,
    mut on_event: impl FnMut(&RunEvent),
) -> Result<Ended, StartError> {
    let never = AtomicBool::new(false);
    let mut generation = 0;
    for event in script.events {
        while clock.now() < event.at {
            if let Some(request) = stop.requested() {
                let at = clock.now();
                for kind in [EventKind::Stopping(request.into()), EventKind::Finished] {
                    on_event(&RunEvent {
                        generation,
                        at,
                        kind,
                    });
                }
                return (script.end)(Some(request));
            }
            clock.wait_until(event.at.min(clock.now() + STOP_POLL * speed), &never);
        }
        generation = event.generation;
        on_event(&event);
    }
    (script.end)(stop.requested())
}
