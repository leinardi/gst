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

//! The conditions behind the warnings before a start (ui.md, "Warnings before a start"): power saver
//! from `GPowerProfileMonitor`, battery and load from a sampler started with the application, and
//! the free memory and another run read again every second while a start is reachable, so that a
//! run started elsewhere after Cautes opened is seen.

use std::{
    cell::Cell,
    collections::VecDeque,
    io,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

use engine::safety;
use gtk::{
    gio,
    glib::{self, clone},
    prelude::*,
    subclass::prelude::*,
};
use machine::{
    derived::Pair,
    load::CpuTimes,
    power::Power,
    sampler::{Sample, Sampler, SourceKind},
    time::{Clock, SystemClock},
};

use crate::{
    demo::{
        Machine,
        feed::{self as demo_feed, IdleSamples},
    },
    machine_source::{MachineSource, Polled, Sampled},
    sensor_feed::SensorFeed,
};

/// The samples the load warning looks back on (ui.md 1161).
pub(crate) const LOAD_WINDOW: Duration = Duration::from_secs(10);
/// How often the free memory and the lock are read again while a start is reachable.
pub(crate) const REFRESH: Duration = Duration::from_secs(1);

/// The load at both ends of the last [`LOAD_WINDOW`] of samples, and the latest power reading.
#[derive(Debug, Default)]
pub(crate) struct LoadWindow {
    totals: VecDeque<(Duration, CpuTimes)>,
    power: Option<Power>,
}

impl LoadWindow {
    /// Takes in a sample, dropping the loads older than the window.
    pub(crate) fn push(&mut self, sample: &Sample) {
        if let Some(total) = sample.load.value().and_then(|load| load.total.value()) {
            self.totals.push_back((sample.at, *total));
        }
        while let Some(&(first, _)) = self.totals.front() {
            if sample.at.saturating_sub(first) > LOAD_WINDOW {
                self.totals.pop_front();
            } else {
                break;
            }
        }
        if let Some(power) = sample.power.value() {
            self.power = Some(power.clone());
        }
    }

    /// The load at the start and at the end of the window, once it holds two samples.
    pub(crate) fn load(&self) -> Option<(CpuTimes, CpuTimes)> {
        match (self.totals.front(), self.totals.back()) {
            (Some(&(first_at, first)), Some(&(last_at, last))) if last_at > first_at => {
                Some((first, last))
            }
            _ => None,
        }
    }

    /// Forgets the loads taken in: a run that has just ended loaded the processor itself, and its
    /// last seconds are no other program's load.
    pub(crate) fn forget_load(&mut self) {
        self.totals.clear();
    }

    /// The latest power reading.
    pub(crate) const fn power(&self) -> Option<&Power> {
        self.power.as_ref()
    }
}

/// How often the dry run's sampling lets the main context run.
const PROFILE_POLL: Duration = Duration::from_millis(100);

/// Samples the load and the power supplies of `source` for [`LOAD_WINDOW`] and reads the power
/// profile, as the window has them by the time a start is reachable: the harness's dry run. It
/// blocks for the whole window, iterating the default main context meanwhile so that the power
/// profile monitor, which may learn the profile asynchronously, has it by the end.
pub(crate) fn sample_for_a_window(source: &MachineSource) -> Sampled {
    let monitor = gio::PowerProfileMonitor::get_default();
    let context = glib::MainContext::default();
    let mut window = LoadWindow::default();
    let clock = Arc::new(SystemClock::new());
    match Sampler::start(
        source.sampler_sources(),
        Arc::clone(&clock) as Arc<dyn Clock>,
    ) {
        Ok((running, received)) => {
            let deadline = clock.now() + LOAD_WINDOW + Duration::from_secs(1);
            while let Some(left) = deadline.checked_sub(clock.now()) {
                while context.iteration(false) {}
                match received.recv_timeout(left.min(PROFILE_POLL)) {
                    Ok(sample) => window.push(&sample),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            drop(running);
        }
        Err(error) => tracing::warn!("The sampler of the warnings could not start: {error}"),
    }
    while context.iteration(false) {}
    Sampled {
        power_saver: monitor.is_power_saver_enabled(),
        power: window.power().cloned(),
        load: window.load(),
    }
}

/// The tickets of asynchronous reads: a result is applied only when it is newer than the last one
/// applied and was asked for after the last invalidation, so a late answer never overwrites a newer
/// one or a change of machine.
#[derive(Debug, Default)]
pub(crate) struct Tickets {
    issued: Cell<u64>,
    applied: Cell<u64>,
    floor: Cell<u64>,
}

impl Tickets {
    /// A ticket for a read about to be asked for.
    pub(crate) fn issue(&self) -> u64 {
        let ticket = self.issued.get() + 1;
        self.issued.set(ticket);
        ticket
    }

    /// Whether the result of `ticket` is still wanted; if so, it becomes the last applied.
    pub(crate) fn accept(&self, ticket: u64) -> bool {
        let wanted = ticket > self.applied.get() && ticket > self.floor.get();
        if wanted {
            self.applied.set(ticket);
        }
        wanted
    }

    /// Drops every result asked for so far.
    pub(crate) fn invalidate(&self) {
        self.floor.set(self.issued.get());
    }
}

/// [`forward_observed`] without an observer.
///
/// # Errors
///
/// When the thread cannot be started.
#[cfg(test)]
pub(crate) fn forward<T: Send + 'static>(
    from: mpsc::Receiver<T>,
    to: async_channel::Sender<T>,
) -> io::Result<JoinHandle<()>> {
    forward_observed(from, to, |_| {})
}

/// Forwards what `from` receives to `to` on a thread of its own, until either end closes: the
/// sampler's channel is a `std` one, and the main loop reads an `async-channel`. `observe` is
/// called on each item on that thread before it is sent on: the application's samples feed the
/// sensors' statistics there, off the main thread.
///
/// # Errors
///
/// When the thread cannot be started.
pub(crate) fn forward_observed<T: Send + 'static>(
    from: mpsc::Receiver<T>,
    to: async_channel::Sender<T>,
    mut observe: impl FnMut(&T) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("cautes-conditions".to_owned())
        .spawn(move || {
            for item in from {
                observe(&item);
                if to.send_blocking(item).is_err() {
                    break;
                }
            }
        })
}

mod imp {
    use std::{
        cell::{Cell, RefCell},
        sync::{Arc, LazyLock, Mutex},
        thread::JoinHandle,
    };

    use gtk::{gio, glib, glib::subclass::Signal, prelude::*, subclass::prelude::*};
    use machine::sampler::{Gate, Sampler};

    use super::{LoadWindow, Tickets};
    use crate::machine_source::{MachineSource, Polled};
    use crate::sensor_feed::SensorFeed;

    #[derive(Debug, Default)]
    pub struct Conditions {
        pub(super) source: RefCell<Option<Arc<MachineSource>>>,
        pub(super) window: RefCell<LoadWindow>,
        pub(super) polled: Cell<Option<Polled>>,
        pub(super) power_saver: Cell<bool>,
        /// The application's own run is busy: the lock counts as held whatever the last poll read.
        pub(super) own_run: Cell<bool>,
        pub(super) tickets: Tickets,
        pub(super) refresh: RefCell<Option<glib::JoinHandle<()>>>,
        pub(super) sampler: RefCell<Option<(Sampler, JoinHandle<()>)>>,
        pub(super) power_monitor:
            RefCell<Option<(gio::PowerProfileMonitor, glib::SignalHandlerId)>>,
        /// The sensors' statistics and recent values, fed by the forwarding thread (or by the
        /// demo's samples) and read by the views.
        pub(super) feed: Arc<Mutex<SensorFeed>>,
        /// The demo machine's samples, one a second, while a demo machine is read.
        pub(super) demo_feed: RefCell<Option<glib::JoinHandle<()>>>,
        /// The demo's samples stop after the history: a capture is the same every time.
        pub(super) demo_frozen: Cell<bool>,
        /// The derived power's pair, kept across a change of machine and applied to each new feed.
        pub(super) pair: RefCell<Option<machine::derived::Pair>>,
        /// Open while the Sensors view is shown: the clocks and the counters, which only its
        /// Processor card shows, are read behind it.
        pub(super) detail: Gate,
        /// The machine's facts, read once a machine and shared by the views.
        pub(super) reads: Arc<crate::machine_reads::MachineReads>,
        /// "derived-power-pending": the Derived Power dialog waits for the machine to be read.
        pub(super) derived_pending: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Conditions {
        const NAME: &'static str = "StressConditions";
        type Type = super::Conditions;
    }

    impl ObjectImpl for Conditions {
        fn signals() -> &'static [Signal] {
            static SIGNALS: LazyLock<Vec<Signal>> = LazyLock::new(|| {
                vec![
                    Signal::builder("changed").build(),
                    Signal::builder("source-changed").build(),
                ]
            });
            SIGNALS.as_ref()
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: LazyLock<Vec<glib::ParamSpec>> = LazyLock::new(|| {
                vec![
                    glib::ParamSpecBoolean::builder("derived-power-pending")
                        .read_only()
                        .build(),
                ]
            });
            PROPERTIES.as_ref()
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "derived-power-pending" => self.derived_pending.get().to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }

        fn dispose(&self) {
            drop(self.obj().stop());
        }
    }
}

glib::wrapper! {
    /// The conditions of the warnings, kept up to date on the main loop.
    pub struct Conditions(ObjectSubclass<imp::Conditions>);
}

impl Conditions {
    /// The conditions of `source`; nothing is read until [`Self::start`] and
    /// [`Self::set_active`].
    pub(crate) fn new(source: Arc<MachineSource>) -> Self {
        let conditions: Self = glib::Object::new();
        conditions.imp().source.replace(Some(source));
        conditions
    }

    /// The machine's facts, read once a machine and shared by the views.
    pub(crate) fn reads(&self) -> Arc<crate::machine_reads::MachineReads> {
        Arc::clone(&self.imp().reads)
    }

    /// Whether the Derived Power dialog waits for the machine to be read: its buttons show a
    /// spinner meanwhile (ui.md, "Loading").
    pub(crate) fn derived_power_pending(&self) -> bool {
        self.imp().derived_pending.get()
    }

    /// Tells that the Derived Power dialog waits for the machine, or no longer does.
    pub(crate) fn set_derived_power_pending(&self, pending: bool) {
        if self.imp().derived_pending.replace(pending) != pending {
            self.notify("derived-power-pending");
        }
    }

    /// Whether sensor samples are coming: the sampler runs, or a demo machine's samples are fed.
    /// The Sensors view waits for the first one only then.
    pub(crate) fn samples_expected(&self) -> bool {
        let imp = self.imp();
        imp.sampler.borrow().is_some() || imp.demo_feed.borrow().is_some()
    }

    /// The machine read now.
    pub(crate) fn source(&self) -> Option<Arc<MachineSource>> {
        self.imp().source.borrow().clone()
    }

    /// Reads `source` from now on, as the demo does when its machine changes: a read of the
    /// machine before is dropped, and the next refresh reads the new one.
    pub(crate) fn set_source(&self, source: Arc<MachineSource>) {
        let imp = self.imp();
        // Another machine: its sensors start afresh, the derived power with the same pair.
        {
            let mut feed = self.lock_feed();
            *feed = SensorFeed::new();
            feed.set_pair(imp.pair.borrow().as_ref());
        }
        self.start_demo_feed(&source);
        imp.source.replace(Some(source));
        imp.tickets.invalidate();
        imp.polled.set(None);
        if imp.refresh.borrow().is_some() {
            self.refresh();
        }
        self.emit_by_name::<()>("source-changed", &[]);
        self.emit_by_name::<()>("changed", &[]);
    }

    /// The demo machine read now; `None` for this machine.
    pub(crate) fn demo_machine(&self) -> Option<Machine> {
        self.source()
            .and_then(|source| source.demo_switches().map(|(machine, _)| machine))
    }

    /// Announces a change of the review controls' switches, which [`Self::gathered`] reads.
    pub(crate) fn switches_changed(&self) {
        if self.imp().refresh.borrow().is_some() {
            self.refresh();
        }
        self.emit_by_name::<()>("changed", &[]);
    }

    /// Starts the sampler and follows the power profile, for as long as the application runs.
    pub(crate) fn start(&self) {
        let Some(source) = self.source() else {
            return;
        };
        // A demo machine's power profile, battery and load are the review controls', and its
        // sensors the demo's samples.
        if source.demo_switches().is_some() {
            self.start_demo_feed(&source);
            return;
        }
        self.follow_power_saver();
        let feed = Arc::clone(&self.imp().feed);
        let detail = &self.imp().detail;
        let sources = source
            .sampler_sources()
            .into_iter()
            .map(|source| match source.kind() {
                SourceKind::Clocks | SourceKind::Counters => source.gated(detail.clone()),
                SourceKind::Load
                | SourceKind::Sensors
                | SourceKind::Pressure
                | SourceKind::Power => source,
            })
            .collect();
        let started =
            Sampler::start(sources, Arc::new(SystemClock::new())).and_then(|(sampler, samples)| {
                let (sender, receiver) = async_channel::bounded(4);
                forward_observed(samples, sender, move |sample| {
                    feed.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(sample);
                })
                .map(|thread| (sampler, thread, receiver))
            });
        let (sampler, thread, receiver) = match started {
            Ok(started) => started,
            Err(error) => {
                tracing::warn!("The sampler of the warnings could not start: {error}");
                return;
            }
        };
        self.imp().sampler.replace(Some((sampler, thread)));
        glib::spawn_future_local(clone!(
            #[weak(rename_to = conditions)]
            self,
            async move {
                while let Ok(sample) = receiver.recv().await {
                    conditions.imp().window.borrow_mut().push(&sample);
                    conditions.emit_by_name::<()>("changed", &[]);
                }
            }
        ));
    }

    /// Reads the clocks and the counters while `shown`: the Sensors view is on screen.
    pub(crate) fn set_sensors_shown(&self, shown: bool) {
        self.imp().detail.set(shown);
    }

    /// The sensors' statistics and recent values, for the views.
    pub(crate) fn sensor_feed(&self) -> Arc<Mutex<SensorFeed>> {
        Arc::clone(&self.imp().feed)
    }

    fn lock_feed(&self) -> std::sync::MutexGuard<'_, SensorFeed> {
        self.imp()
            .feed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Follows the derived power's pair: a new pair starts its statistics afresh; the same pair
    /// changes nothing.
    pub(crate) fn set_derived_pair(&self, pair: Option<&Pair>) {
        self.imp().pair.replace(pair.cloned());
        let changed = self.lock_feed().set_pair(pair);
        if changed {
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    /// "Reset Minimum, Average and Maximum".
    pub(crate) fn reset_statistics(&self) {
        self.lock_feed().reset();
        self.emit_by_name::<()>("changed", &[]);
    }

    /// Stops a demo machine's samples after its history, for the captures.
    pub(crate) fn freeze_demo_feed(&self) {
        self.imp().demo_frozen.set(true);
    }

    /// Feeds the sensors of a demo machine: its history at once, read off the main thread, then a
    /// sample a second unless frozen. Nothing for this machine.
    fn start_demo_feed(&self, source: &Arc<MachineSource>) {
        if let Some(previous) = self.imp().demo_feed.take() {
            previous.abort();
        }
        if source.demo_switches().is_none() {
            return;
        }
        let source = Arc::clone(source);
        let reads = self.reads();
        let pair = self.imp().pair.borrow().clone();
        let feeding = glib::spawn_future_local(clone!(
            #[weak(rename_to = conditions)]
            self,
            async move {
                // The pair comes first, so that the derived power has its history too.
                let Ok((samples, filled)) = gio::spawn_blocking(move || {
                    let samples = IdleSamples::new(&reads.snapshot(&source));
                    let mut feed = SensorFeed::new();
                    feed.set_pair(pair.as_ref());
                    demo_feed::fill(&mut feed, &samples);
                    (samples, feed)
                })
                .await
                else {
                    tracing::error!("Demo: reading the machine's sensors panicked");
                    return;
                };
                {
                    let mut feed = conditions.lock_feed();
                    *feed = filled;
                    // The pair may have changed meanwhile.
                    feed.set_pair(conditions.imp().pair.borrow().as_ref());
                }
                conditions.emit_by_name::<()>("changed", &[]);
                let mut second = demo_feed::HISTORY.as_secs();
                while !conditions.imp().demo_frozen.get() {
                    glib::timeout_future(REFRESH).await;
                    second += 1;
                    conditions.lock_feed().push(&samples.sample(second));
                    conditions.emit_by_name::<()>("changed", &[]);
                }
            }
        ));
        self.imp().demo_feed.replace(Some(feeding));
    }

    fn follow_power_saver(&self) {
        let monitor = gio::PowerProfileMonitor::get_default();
        self.imp().power_saver.set(monitor.is_power_saver_enabled());
        let handler = monitor.connect_power_saver_enabled_notify(clone!(
            #[weak(rename_to = conditions)]
            self,
            move |monitor| {
                conditions
                    .imp()
                    .power_saver
                    .set(monitor.is_power_saver_enabled());
                conditions.emit_by_name::<()>("changed", &[]);
            }
        ));
        if let Some((old, handler)) = self.imp().power_monitor.replace(Some((monitor, handler))) {
            old.disconnect(handler);
        }
    }

    /// Stops the refreshes and the sampler, without waiting for its threads: the forwarding thread
    /// ends by itself once the sampler's channel closes. Its handle is returned for a caller that
    /// wants to see it end.
    pub(crate) fn stop(&self) -> Option<JoinHandle<()>> {
        self.set_active(false);
        if let Some((monitor, handler)) = self.imp().power_monitor.take() {
            monitor.disconnect(handler);
        }
        if let Some(feeding) = self.imp().demo_feed.take() {
            feeding.abort();
        }
        // Dropping the sampler stops it without blocking the main loop.
        self.imp().sampler.take().map(|(_sampler, thread)| thread)
    }

    /// Reads the free memory and the lock every second while `active` (a start is reachable),
    /// and stops reading, dropping any read in flight, while not.
    pub(crate) fn set_active(&self, active: bool) {
        let imp = self.imp();
        if active {
            if imp.refresh.borrow().is_some() {
                return;
            }
            // A future on the thread's main context rather than a timeout source, so that it runs
            // wherever the conditions live; it holds them weakly.
            let weak = self.downgrade();
            let refreshing = glib::spawn_future_local(async move {
                while let Some(conditions) = weak.upgrade() {
                    conditions.refresh();
                    drop(conditions);
                    glib::timeout_future(REFRESH).await;
                }
            });
            imp.refresh.replace(Some(refreshing));
        } else if let Some(refreshing) = imp.refresh.take() {
            refreshing.abort();
            imp.tickets.invalidate();
        }
    }

    /// Reads the free memory and the lock once, off the main thread.
    fn refresh(&self) {
        let Some(source) = self.source() else {
            return;
        };
        let ticket = self.imp().tickets.issue();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = conditions)]
            self,
            async move {
                let Ok(polled) = gio::spawn_blocking(move || source.poll()).await else {
                    tracing::warn!("Reading the free memory and the lock panicked");
                    return;
                };
                if conditions.imp().tickets.accept(ticket) {
                    conditions.imp().polled.set(Some(polled));
                    conditions.emit_by_name::<()>("changed", &[]);
                }
            }
        ));
    }

    /// The conditions of the warnings now, as the last refresh read them; `tests_memory` is left
    /// to the start (`start::warnings`).
    pub(crate) fn gathered(&self) -> safety::Conditions {
        self.gathered_with(self.imp().polled.get().unwrap_or_default())
    }

    /// Tells whether the application's own run is busy: a start is refused at once, not from the
    /// next lock poll (rule 20).
    pub(crate) fn set_own_run(&self, busy: bool) {
        if self.imp().own_run.replace(busy) != busy {
            if !busy {
                self.imp().window.borrow_mut().forget_load();
            }
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    /// Whether the application's own run is busy.
    pub(crate) fn own_run(&self) -> bool {
        self.imp().own_run.get()
    }

    /// The conditions of the warnings with `polled` read just now.
    fn gathered_with(&self, polled: Polled) -> safety::Conditions {
        let polled = Polled {
            running: polled.running || self.own_run(),
            ..polled
        };
        let sampled = self.sampled();
        self.source()
            .map(|source| source.gather(polled, &sampled))
            .unwrap_or_default()
    }

    /// The power profile, and the load and power of the last 10 s of samples: what a start reads
    /// on the main thread before it reads the rest again off it.
    pub(crate) fn sampled(&self) -> Sampled {
        let imp = self.imp();
        let window = imp.window.borrow();
        Sampled {
            power_saver: imp.power_saver.get(),
            power: window.power().cloned(),
            load: window.load(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
        rc::Rc,
        time::Instant,
    };

    use engine::{lock::ActiveRun, safety::Warning};
    use machine::{Root, test_util::Tree};
    use tempfile::TempDir;

    use super::*;

    const GIB_IN_KB: u64 = 1024 * 1024;

    fn meminfo(tree: &Tree, available_gib: u64) {
        tree.file(
            "proc/meminfo",
            format!(
                "MemTotal:       {} kB\nMemAvailable:   {} kB\nSwapTotal:      0 kB\nSwapFree:       0 kB\n",
                64 * GIB_IN_KB,
                available_gib * GIB_IN_KB
            ),
        );
    }

    fn source(tree: &Tree, runtime: &Path) -> Arc<MachineSource> {
        Arc::new(MachineSource::Live {
            root: Root::live(tree.path()),
            libexec: PathBuf::from("/nonexistent"),
            runtime: Some(runtime.to_path_buf()),
        })
    }

    /// Iterates `context` until `done` holds, failing after `within`.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test's own deadline, not the code's time"
    )]
    fn until(context: &glib::MainContext, within: Duration, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + within;
        while !done() {
            assert!(Instant::now() < deadline, "{what} not within {within:?}");
            if !context.iteration(false) {
                thread::sleep(Duration::from_millis(10));
            }
        }
    }

    fn with_context(test: impl FnOnce(&glib::MainContext)) {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| test(&context))
            .expect("the context is free");
    }

    fn little_memory(conditions: &Conditions) -> bool {
        safety::warnings(&safety::Conditions {
            tests_memory: true,
            ..conditions.gathered()
        })
        .iter()
        .any(|warning| matches!(warning, Warning::LittleMemory { .. }))
    }

    #[test]
    fn a_late_result_is_dropped() {
        let tickets = Tickets::default();
        let first = tickets.issue();
        let second = tickets.issue();
        assert!(tickets.accept(second));
        assert!(!tickets.accept(first), "the older answer arrived late");
        let third = tickets.issue();
        tickets.invalidate();
        assert!(!tickets.accept(third), "asked for before the invalidation");
        let fourth = tickets.issue();
        assert!(tickets.accept(fourth));
    }

    #[test]
    fn the_forwarding_stops_when_either_end_closes() {
        let (sender, receiver) = mpsc::channel::<u32>();
        let (to, from) = async_channel::unbounded();
        let thread = forward(receiver, to).expect("started");
        sender.send(1).expect("sent");
        assert_eq!(from.recv_blocking(), Ok(1));
        // The application ends: its end of the channel goes.
        drop(from);
        sender.send(2).expect("sent");
        thread.join().expect("the thread ends");

        let (sender, receiver) = mpsc::channel::<u32>();
        let (to, _from) = async_channel::unbounded();
        let thread = forward(receiver, to).expect("started");
        // The sampler stops: its channel closes.
        drop(sender);
        thread.join().expect("the thread ends");
    }

    #[test]
    fn the_load_window_keeps_ten_seconds() {
        let mut window = LoadWindow::default();
        assert!(window.load().is_none());
        let sample = |second: u64, busy: u64| {
            let mut sample = sample_at(second);
            sample.load = machine::Reading::Value(machine::load::Load {
                total: machine::Reading::Value(CpuTimes {
                    user: busy,
                    idle: second * 100,
                    ..CpuTimes::default()
                }),
                cpus: machine::Reading::NoValue(machine::Reason::NotSampled),
            });
            sample
        };
        for second in 1..=15 {
            window.push(&sample(second, second * 10));
        }
        let (first, last) = window.load().expect("two samples");
        assert_eq!(
            (first.user, last.user),
            (50, 150),
            "the samples from 5 s to 15 s"
        );
    }

    fn none<T>() -> machine::Reading<T> {
        machine::Reading::NoValue(machine::Reason::NotSampled)
    }

    fn sample_at(second: u64) -> Sample {
        Sample {
            tick: second,
            at: Duration::from_secs(second),
            clocks: none(),
            load: none(),
            sensors: none(),
            counters: none(),
            pressure: none(),
            power: none(),
        }
    }

    #[test]
    fn another_run_is_seen_within_the_refresh_period() {
        with_context(|context| {
            let tree = Tree::new();
            meminfo(&tree, 60);
            let runtime = TempDir::new().expect("a temporary directory");
            let conditions = Conditions::new(source(&tree, runtime.path()));
            conditions.set_active(true);
            until(context, REFRESH * 3, "the first read", || {
                conditions.imp().polled.get().is_some()
            });
            assert!(!conditions.gathered().running);
            let _run = ActiveRun::acquire(runtime.path()).expect("the lock is taken");
            until(context, REFRESH * 3, "the run", || {
                conditions.gathered().running
            });
            conditions.set_active(false);
        });
    }

    #[test]
    fn little_free_memory_comes_and_goes_with_the_refreshes() {
        with_context(|context| {
            let tree = Tree::new();
            meminfo(&tree, 60);
            let runtime = TempDir::new().expect("a temporary directory");
            let conditions = Conditions::new(source(&tree, runtime.path()));
            conditions.set_active(true);
            until(context, REFRESH * 3, "the first read", || {
                conditions.imp().polled.get().is_some()
            });
            assert!(!little_memory(&conditions));
            meminfo(&tree, 3);
            until(context, REFRESH * 3, "the warning", || {
                little_memory(&conditions)
            });
            meminfo(&tree, 60);
            until(context, REFRESH * 3, "the warning to go", || {
                !little_memory(&conditions)
            });
            conditions.set_active(false);
        });
    }

    #[test]
    fn a_read_in_flight_when_going_inactive_is_dropped() {
        with_context(|context| {
            let tree = Tree::new();
            // A pipe where `/proc/meminfo` should be holds the read until the test writes to it.
            let fifo = tree.path().join("proc/meminfo");
            fs::create_dir_all(tree.path().join("proc")).expect("a directory");
            let made = Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .expect("mkfifo runs");
            assert!(made.success(), "mkfifo failed: {made}");
            let runtime = TempDir::new().expect("a temporary directory");
            let conditions = Conditions::new(source(&tree, runtime.path()));
            let changes = Rc::new(Cell::new(0_u32));
            conditions.connect_local("changed", false, {
                let changes = Rc::clone(&changes);
                move |_| {
                    changes.set(changes.get() + 1);
                    None
                }
            });
            conditions.set_active(true);
            until(context, REFRESH, "the first read to start", || {
                conditions.imp().tickets.issued.get() > 0
            });
            conditions.set_active(false);
            // Opening the pipe for writing waits for the read to open it: the read is in flight
            // once the writer is done, and the context runs meanwhile so that it can start.
            let writer = thread::spawn(move || {
                fs::write(
                    &fifo,
                    "MemTotal:       8388608 kB\nMemAvailable:   4194304 kB\n",
                )
                .expect("the pipe is written");
            });
            until(context, REFRESH * 3, "the read to take the pipe", || {
                writer.is_finished()
            });
            writer.join().expect("the writer ends");
            thread::sleep(Duration::from_millis(200));
            while context.iteration(false) {}
            assert!(
                conditions.imp().polled.get().is_none(),
                "the late read was applied"
            );
            assert_eq!(changes.get(), 0, "the late read was announced");
        });
    }

    #[test]
    fn inactive_conditions_read_nothing() {
        with_context(|context| {
            let tree = Tree::new();
            meminfo(&tree, 60);
            let runtime = TempDir::new().expect("a temporary directory");
            let conditions = Conditions::new(source(&tree, runtime.path()));
            conditions.set_active(true);
            conditions.set_active(false);
            // The read asked for before going inactive is dropped when it arrives.
            thread::sleep(Duration::from_millis(200));
            while context.iteration(false) {}
            assert!(conditions.imp().polled.get().is_none());
        });
    }

    #[test]
    fn the_derived_pair_survives_a_change_of_machine() {
        with_context(|_| {
            let tree = Tree::new();
            meminfo(&tree, 60);
            let runtime = TempDir::new().expect("a temporary directory");
            let conditions = Conditions::new(source(&tree, runtime.path()));
            let pair = Pair {
                current: machine::sensors::SensorId {
                    driver: "nct6798".to_owned(),
                    device: "/sys/devices/platform/nct6775.656".to_owned(),
                    channel: "curr1".to_owned(),
                },
                voltage: machine::sensors::SensorId {
                    driver: "nct6798".to_owned(),
                    device: "/sys/devices/platform/nct6775.656".to_owned(),
                    channel: "in0".to_owned(),
                },
            };
            conditions.set_derived_pair(Some(&pair));
            let other = Tree::new();
            meminfo(&other, 60);
            conditions.set_source(source(&other, runtime.path()));
            let feed = conditions.sensor_feed();
            let feed = feed.lock().unwrap_or_else(PoisonError::into_inner);
            assert_eq!(feed.derived_pair(), Some(&pair));
        });
    }
}
