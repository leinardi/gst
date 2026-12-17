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

//! The sampler: one [`Sample`] a second of what moves (clocks, load, sensors, counters, memory
//! pressure, power source), sent on a channel.
//!
//! Each source has one worker thread, created once and never replaced, and at most one read in
//! flight: it is sent a read, tagged with its tick, only when its previous read has returned. A
//! source whose read is still in flight at a tick's deadline gives [`Reason::StillReading`] in that
//! sample. A result that comes back after its tick is used for no sample, since it would carry the
//! wrong time; the source is then read every other second, then every fourth, up to every
//! [`MAX_INTERVAL`]th, and every second again once a read meets its deadline. Between its reads a
//! slowed source gives [`Reason::ReadLessOften`], and a field no source fills [`Reason::NotSampled`].
//! A read that never returns costs that source's one thread, never more. When the sampler's own
//! thread stalls past a deadline, the seconds it missed get no sample, and the reads it had sent
//! slow no source. A source behind a [`Gate`] is sent no read while the gate is closed, and its
//! field gives [`Reason::NotSampled`] then.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    clock::Clocks,
    counters::Counters,
    load::Load,
    memory::{Pressure, read_pressure},
    power::Power,
    reading::{Reading, Reason},
    root::Root,
    sensors::Sensors,
    time::Clock,
    topology::read_online,
};

/// The time between two samples.
pub const TICK: Duration = Duration::from_secs(1);

/// The longest interval of a slowed source, in ticks.
pub const MAX_INTERVAL: u64 = 16;

/// What the sampler read in one second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Its number, from 0.
    pub tick: u64,
    /// Its time on the sampler's clock: the deadline of its tick.
    pub at: Duration,
    /// The clock of each online CPU.
    pub clocks: Reading<Clocks>,
    /// The time counters of each online CPU.
    pub load: Reading<Load>,
    /// The hwmon sensors.
    pub sensors: Reading<Sensors>,
    /// What the kernel counted.
    pub counters: Reading<Counters>,
    /// The memory pressure.
    pub pressure: Reading<Pressure>,
    /// The power source and the power limits.
    pub power: Reading<Power>,
}

/// What one read of a source gives.
#[derive(Debug)]
enum Part {
    Clocks(Clocks),
    Load(Load),
    Sensors(Sensors),
    Counters(Counters),
    Pressure(Reading<Pressure>),
    Power(Power),
}

/// The field of the sample a source fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// [`Sample::clocks`].
    Clocks,
    /// [`Sample::load`].
    Load,
    /// [`Sample::sensors`].
    Sensors,
    /// [`Sample::counters`].
    Counters,
    /// [`Sample::pressure`].
    Pressure,
    /// [`Sample::power`].
    Power,
}

impl SourceKind {
    const fn name(self) -> &'static str {
        match self {
            Self::Clocks => "clocks",
            Self::Load => "load",
            Self::Sensors => "sensors",
            Self::Counters => "counters",
            Self::Pressure => "pressure",
            Self::Power => "power",
        }
    }
}

/// A source of one field of the sample: a read the sampler runs on the source's own thread.
pub struct Source {
    kind: SourceKind,
    read: Box<dyn FnMut() -> Part + Send>,
    gate: Option<Gate>,
}

/// Whether the sources behind it are read: a switch shared between the sampler and whoever
/// decides, such as a view that is shown. A new gate is closed.
#[derive(Clone, Debug, Default)]
pub struct Gate(Arc<AtomicBool>);

impl Gate {
    /// A closed gate.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the gate when `open`, closes it otherwise. The sampler sees it at its next tick.
    pub fn set(&self, open: bool) {
        self.0.store(open, Ordering::Release);
    }

    /// Whether the gate is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

impl std::fmt::Debug for Source {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Source")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Source {
    /// A source of [`Sample::clocks`].
    pub fn clocks(mut read: impl FnMut() -> Clocks + Send + 'static) -> Self {
        Self::new(SourceKind::Clocks, move || Part::Clocks(read()))
    }

    /// A source of [`Sample::load`].
    pub fn load(mut read: impl FnMut() -> Load + Send + 'static) -> Self {
        Self::new(SourceKind::Load, move || Part::Load(read()))
    }

    /// A source of [`Sample::sensors`].
    pub fn sensors(mut read: impl FnMut() -> Sensors + Send + 'static) -> Self {
        Self::new(SourceKind::Sensors, move || Part::Sensors(read()))
    }

    /// A source of [`Sample::counters`].
    pub fn counters(mut read: impl FnMut() -> Counters + Send + 'static) -> Self {
        Self::new(SourceKind::Counters, move || Part::Counters(read()))
    }

    /// A source of [`Sample::pressure`].
    pub fn pressure(mut read: impl FnMut() -> Reading<Pressure> + Send + 'static) -> Self {
        Self::new(SourceKind::Pressure, move || Part::Pressure(read()))
    }

    /// A source of [`Sample::power`].
    pub fn power(mut read: impl FnMut() -> Power + Send + 'static) -> Self {
        Self::new(SourceKind::Power, move || Part::Power(read()))
    }

    fn new(kind: SourceKind, read: impl FnMut() -> Part + Send + 'static) -> Self {
        Self {
            kind,
            read: Box::new(read),
            gate: None,
        }
    }

    /// The source, read only while `gate` is open.
    #[must_use]
    pub fn gated(mut self, gate: Gate) -> Self {
        self.gate = Some(gate);
        self
    }

    /// The kind of the source.
    #[must_use]
    pub const fn kind(&self) -> SourceKind {
        self.kind
    }

    /// The six sources of the machine below `root`. The clocks, load and counters read the online
    /// CPUs anew on every read.
    #[must_use]
    pub fn of(root: &Root) -> Vec<Self> {
        let clocks = root.clone();
        let load = root.clone();
        let sensors = root.clone();
        let counters = root.clone();
        let pressure = root.clone();
        let power = root.clone();
        vec![
            Self::clocks(move || Clocks::read(&clocks, &read_online(&clocks))),
            Self::load(move || Load::read(&load, &read_online(&load))),
            Self::sensors(move || Sensors::read(&sensors)),
            Self::counters(move || Counters::read(&counters, &read_online(&counters))),
            Self::pressure(move || read_pressure(&pressure)),
            Self::power(move || Power::read(&power)),
        ]
    }
}

/// A read's result, tagged with the tick it was sent for.
struct Done {
    source: usize,
    tick: u64,
    part: Part,
}

/// The sampler's state of one source.
struct State {
    kind: SourceKind,
    requests: Sender<u64>,
    /// The tick of the read in flight.
    in_flight: Option<u64>,
    /// Ticks between two reads: 1, doubled after a late read up to [`MAX_INTERVAL`].
    interval: u64,
    /// The first tick it may be read again.
    next: u64,
    /// The gate it is read behind, if any.
    gate: Option<Gate>,
}

impl State {
    /// Whether a read may be sent at `tick`: none in flight, not slowed past it, and its gate open.
    fn due(&self, tick: u64) -> bool {
        self.in_flight.is_none()
            && tick >= self.next
            && self.gate.as_ref().is_none_or(Gate::is_open)
    }
}

/// The running sampler. Dropping it stops it without waiting for its threads.
#[derive(Debug)]
pub struct Sampler {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    workers: Vec<JoinHandle<()>>,
    live: Arc<AtomicUsize>,
    pending: Arc<AtomicUsize>,
}

/// What [`Sampler::stop`] did with the workers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// Workers that ended and were joined.
    pub joined: usize,
    /// Workers still in a read (or not ended within the bound), left to end by themselves.
    pub detached: usize,
}

impl Sampler {
    /// Starts sampling `sources` on `clock`: the first sample comes at its first deadline, one
    /// tick after the start.
    ///
    /// # Errors
    ///
    /// The error of a thread that could not be started; the threads already started end.
    pub fn start(
        sources: Vec<Source>,
        clock: Arc<dyn Clock>,
    ) -> io::Result<(Self, Receiver<Sample>)> {
        let stop = Arc::new(AtomicBool::new(false));
        let live = Arc::new(AtomicUsize::new(0));
        let pending = Arc::new(AtomicUsize::new(0));
        let (done_sender, done) = mpsc::channel();
        let mut workers = Vec::with_capacity(sources.len());
        let mut states = Vec::with_capacity(sources.len());
        for (index, source) in sources.into_iter().enumerate() {
            let (requests, requested) = mpsc::channel();
            states.push(State {
                kind: source.kind,
                requests,
                in_flight: None,
                interval: 1,
                next: 0,
                gate: source.gate.clone(),
            });
            let worker = Worker {
                index,
                source,
                requested,
                done: done_sender.clone(),
                stop: Arc::clone(&stop),
                live: Arc::clone(&live),
                pending: Arc::clone(&pending),
            };
            live.fetch_add(1, Ordering::AcqRel);
            match thread::Builder::new()
                .name(format!("cautes-source-{}", worker.source.kind.name()))
                .spawn(move || worker.run())
            {
                Ok(handle) => workers.push(handle),
                Err(error) => {
                    live.fetch_sub(1, Ordering::AcqRel);
                    stop.store(true, Ordering::Release);
                    return Err(error);
                }
            }
        }
        drop(done_sender);
        let (samples, received) = mpsc::channel();
        let ticker = Ticker {
            clock,
            stop: Arc::clone(&stop),
            states,
            done,
            samples,
            pending: Arc::clone(&pending),
        };
        let thread = thread::Builder::new()
            .name("cautes-sampler".to_owned())
            .spawn(move || ticker.run());
        let thread = match thread {
            Ok(thread) => thread,
            Err(error) => {
                stop.store(true, Ordering::Release);
                return Err(error);
            }
        };
        Ok((
            Self {
                stop,
                thread: Some(thread),
                workers,
                live,
                pending,
            },
            received,
        ))
    }

    /// How many source threads are running: one per source, unless one has ended.
    #[must_use]
    pub fn worker_threads(&self) -> usize {
        self.live.load(Ordering::Acquire)
    }

    /// How many reads are sent and not yet returned.
    #[must_use]
    pub fn pending_reads(&self) -> usize {
        self.pending.load(Ordering::Acquire)
    }

    /// Stops the sampler: no sample after this. Waits up to `bound` for the workers to end, which
    /// an idle worker does at once and a worker in a read when the read returns, and joins those
    /// that did; a worker still in a read then is left to end by itself. So it returns within
    /// about `bound` whatever a source does.
    #[must_use = "it tells which workers were left running"]
    pub fn stop(mut self, bound: Duration) -> Stopped {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            // The ticker waits only on its clock, which the flag and the unpark end; a ticker that
            // panicked has ended all the same.
            let _ = thread.join();
        }
        // The ticker held the request channels: they are closed now.
        let workers = std::mem::take(&mut self.workers);
        let polls = bound.as_millis().max(1);
        let mut polled = 0;
        while workers.iter().any(|worker| !worker.is_finished()) && polled < polls {
            thread::sleep(Duration::from_millis(1));
            polled += 1;
        }
        let mut stopped = Stopped {
            joined: 0,
            detached: 0,
        };
        for worker in workers {
            if worker.is_finished() {
                // A worker that panicked has ended all the same.
                let _ = worker.join();
                stopped.joined += 1;
            } else {
                stopped.detached += 1;
            }
        }
        stopped
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

/// A source's thread: it reads when it is asked to and sends the result back.
struct Worker {
    index: usize,
    source: Source,
    requested: Receiver<u64>,
    done: Sender<Done>,
    stop: Arc<AtomicBool>,
    live: Arc<AtomicUsize>,
    pending: Arc<AtomicUsize>,
}

impl Worker {
    fn run(mut self) {
        // Both counters stay honest even when a read panics and ends the thread.
        let _live = Decrement(&self.live);
        while let Ok(tick) = self.requested.recv() {
            let _pending = Decrement(&self.pending);
            if self.stop.load(Ordering::Acquire) {
                break;
            }
            let part = (self.source.read)();
            let done = Done {
                source: self.index,
                tick,
                part,
            };
            if self.done.send(done).is_err() {
                break;
            }
        }
    }
}

/// Takes one off its counter when dropped, on unwind too.
struct Decrement<'counter>(&'counter AtomicUsize);

impl Drop for Decrement<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The sampler's own thread: it sends the reads, waits for each deadline and assembles the sample.
struct Ticker {
    clock: Arc<dyn Clock>,
    stop: Arc<AtomicBool>,
    states: Vec<State>,
    done: Receiver<Done>,
    samples: Sender<Sample>,
    pending: Arc<AtomicUsize>,
}

impl Ticker {
    /// Runs until stopped or until nobody receives the samples.
    fn run(mut self) {
        let start = self.clock.now();
        let mut tick: u64 = 0;
        // Results of reads sent before this tick were overtaken by a stall of this thread: they are
        // used for no sample, and do not slow their source.
        let mut forgiven_before: u64 = 0;
        loop {
            for state in &mut self.states {
                if state.due(tick) {
                    self.pending.fetch_add(1, Ordering::AcqRel);
                    if state.requests.send(tick).is_ok() {
                        state.in_flight = Some(tick);
                    } else {
                        self.pending.fetch_sub(1, Ordering::AcqRel);
                    }
                }
            }
            let Some(deadline) = deadline(start, tick) else {
                break;
            };
            if !self.clock.wait_until(deadline, &self.stop) {
                break;
            }
            // The last deadline that has passed: past this tick's, the thread stalled.
            let passed = ticks_since(start, self.clock.now()).saturating_sub(1);
            if passed > tick {
                tick = passed + 1;
                forgiven_before = tick;
                self.forgive(tick);
                continue;
            }
            let sample = self.assemble(tick, deadline, forgiven_before);
            if self.samples.send(sample).is_err() {
                break;
            }
            tick += 1;
        }
    }

    /// After a stall, drops the results in and lets every source be read at `tick` as if
    /// nothing had happened.
    fn forgive(&mut self, tick: u64) {
        while let Ok(done) = self.done.try_recv() {
            if let Some(state) = self.states.get_mut(done.source) {
                state.in_flight = None;
            }
        }
        for state in &mut self.states {
            state.next = state.next.min(tick);
        }
    }

    /// The sample of `tick`: the results in by its deadline; a late one is used for none.
    fn assemble(&mut self, tick: u64, at: Duration, forgiven_before: u64) -> Sample {
        let mut sample = Sample {
            tick,
            at,
            clocks: Reading::NoValue(Reason::NotSampled),
            load: Reading::NoValue(Reason::NotSampled),
            sensors: Reading::NoValue(Reason::NotSampled),
            counters: Reading::NoValue(Reason::NotSampled),
            pressure: Reading::NoValue(Reason::NotSampled),
            power: Reading::NoValue(Reason::NotSampled),
        };
        let mut filled = vec![false; self.states.len()];
        let mut overtaken = vec![false; self.states.len()];
        while let Ok(done) = self.done.try_recv() {
            let Some(state) = self.states.get_mut(done.source) else {
                continue;
            };
            state.in_flight = None;
            if done.tick == tick {
                state.interval = 1;
                state.next = tick + 1;
                fill(&mut sample, done.part);
                if let Some(filled) = filled.get_mut(done.source) {
                    *filled = true;
                }
            } else if done.tick >= forgiven_before {
                state.interval = (state.interval * 2).min(MAX_INTERVAL);
                state.next = tick + state.interval;
            } else if let Some(overtaken) = overtaken.get_mut(done.source) {
                // Sent before a stall of this thread: in flight for this tick, and no fault of the
                // source.
                *overtaken = true;
            }
        }
        for ((state, filled), overtaken) in self.states.iter().zip(filled).zip(overtaken) {
            if state.in_flight.is_some() || overtaken {
                set_reason(&mut sample, state.kind, Reason::StillReading);
            } else if !filled && state.next > tick {
                set_reason(&mut sample, state.kind, Reason::ReadLessOften);
            }
        }
        sample
    }
}

/// The deadline of `tick`: one [`TICK`] after its start.
fn deadline(start: Duration, tick: u64) -> Option<Duration> {
    let ticks = u32::try_from(tick.checked_add(1)?).ok()?;
    start.checked_add(TICK.checked_mul(ticks)?)
}

/// How many whole ticks lie between `start` and `now`.
fn ticks_since(start: Duration, now: Duration) -> u64 {
    u64::try_from(now.saturating_sub(start).as_nanos() / TICK.as_nanos()).unwrap_or(u64::MAX)
}

fn fill(sample: &mut Sample, part: Part) {
    match part {
        Part::Clocks(clocks) => sample.clocks = Reading::Value(clocks),
        Part::Load(load) => sample.load = Reading::Value(load),
        Part::Sensors(sensors) => sample.sensors = Reading::Value(sensors),
        Part::Counters(counters) => sample.counters = Reading::Value(counters),
        Part::Pressure(pressure) => sample.pressure = pressure,
        Part::Power(power) => sample.power = Reading::Value(power),
    }
}

fn set_reason(sample: &mut Sample, kind: SourceKind, reason: Reason) {
    match kind {
        SourceKind::Clocks => sample.clocks = Reading::NoValue(reason),
        SourceKind::Load => sample.load = Reading::NoValue(reason),
        SourceKind::Sensors => sample.sensors = Reading::NoValue(reason),
        SourceKind::Counters => sample.counters = Reading::NoValue(reason),
        SourceKind::Pressure => sample.pressure = Reading::NoValue(reason),
        SourceKind::Power => sample.power = Reading::NoValue(reason),
    }
}
