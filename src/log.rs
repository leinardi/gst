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

//! The in-memory log (docs/architecture.md, "Errors and logging"): a `tracing` layer beside the
//! one that writes standard error, which keeps the last [`CAPACITY`] diagnostic events and nothing
//! else. A log message carries free text (a sequence's file name, a parser's error), so none is
//! kept: only the events of the target [`TARGET`], which the [`diagnostic!`] macro emits with a
//! fixed name and fields of the types that implement [`Safe`]: counts, durations, versions, sensor
//! identities and enums. A path, a title or a message has no such impl, so a field of one does not
//! compile. Nothing else writes the target (the `diagnostics` meta-test), and an event of it that
//! does not have the macro's shape is dropped whole. The support report's `log.txt` reads only
//! this ring, formatted when read ([`Ring::text_with`]), with its sensor identities replaced
//! ([`sensor_of`]).

use std::{
    collections::{BTreeMap, VecDeque},
    fmt::{self, Write as _},
    io,
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::Duration,
};

use engine::{
    lock::{AcquireError, Refused},
    record::SaveError,
    session::{Ended, StartError},
    supervisor::{Abort, EventKind, RunEvent, SafetyStop, StopReason},
    test::Kind,
};
use machine::{
    sensors::SensorId,
    time::{Clock as _, SystemClock},
};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context};

/// The target of the diagnostic events, the only ones the ring keeps. Only [`diagnostic!`] writes
/// it: the `diagnostics` meta-test refuses the literal anywhere else, and a module whose path
/// would be it, and the ring keeps only the fields the macro writes ([`Fields`]).
const TARGET: &str = "cautes::diagnostic";

/// How many diagnostic events the ring keeps: the last ones.
pub(crate) const CAPACITY: usize = 2_000;

/// The field that carries a diagnostic's name.
const NAME: &str = "diagnostic";

/// Emits the diagnostic event `$name`, a string literal, with fields whose values implement
/// [`Safe`]: `diagnostic!("record_not_saved", reason = SaveFailure::NotWithin)`. A value of
/// another type, a `&str` or a `String` among them, does not compile. It logs at the debug level,
/// so standard error shows it only with `RUST_LOG=cautes=debug`; the ring keeps it whatever the
/// filter.
macro_rules! diagnostic {
    ($name:literal $(, $field:ident = $value:expr)* $(,)?) => {
        ::tracing::debug!(
            target: "cautes::diagnostic",
            diagnostic = $name,
            $($field = ::tracing::field::display($crate::log::Safe::shown(&$value)),)*
        )
    };
}
pub(crate) use diagnostic;

/// A value a diagnostic may carry: one that cannot hold free text. Sealed: only this module
/// implements it, for the types it lists.
pub(crate) trait Safe: sealed::Sealed {
    /// The value as the ring shows it.
    fn shown(&self) -> Shown;
}

mod sealed {
    /// Implemented only in this module.
    pub(crate) trait Sealed {}
}

/// A value of a diagnostic, written: what [`Safe::shown`] gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown(String);

impl fmt::Display for Shown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

macro_rules! counts {
    ($($type:ty),*) => {$(
        impl sealed::Sealed for $type {}
        impl Safe for $type {
            fn shown(&self) -> Shown {
                Shown(self.to_string())
            }
        }
    )*};
}
counts!(u8, u16, u32, u64, usize, i32, i64, bool);

impl sealed::Sealed for Duration {}
impl Safe for Duration {
    fn shown(&self) -> Shown {
        Shown(format!("{} ms", self.as_millis()))
    }
}

/// A sensor's identity: its driver, its device and its channel, read from sysfs. The text it is
/// shown as is kept with it ([`sensor_of`]), so that the report can replace it.
impl sealed::Sealed for SensorId {}
impl Safe for SensorId {
    fn shown(&self) -> Shown {
        let text = format!("{}/{}/{}", self.driver, self.device, self.channel);
        let mut shown = SENSORS.lock().unwrap_or_else(PoisonError::into_inner);
        if shown.len() < CAPACITY || shown.contains_key(&text) {
            shown.insert(text.clone(), self.clone());
        }
        Shown(text)
    }
}

/// The sensor identities diagnostics named, by the text they were shown as: at most [`CAPACITY`].
static SENSORS: LazyLock<Mutex<BTreeMap<String, SensorId>>> = LazyLock::new(Mutex::default);

/// The sensor identity a diagnostic's field `value` shows, if it shows one.
pub(crate) fn sensor_of(value: &str) -> Option<SensorId> {
    SENSORS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(value)
        .cloned()
}

/// Cautes's own version, the only one a diagnostic names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Version(&'static str);

impl Version {
    /// This build's version.
    pub(crate) const APP: Self = Self(crate::config::VERSION);
}

impl sealed::Sealed for Version {}
impl Safe for Version {
    fn shown(&self) -> Shown {
        Shown(self.0.to_owned())
    }
}

/// An enum, by its variant's name: its `Debug` holds no text but numbers and other enums.
macro_rules! enums {
    ($($type:ty),*) => {$(
        impl sealed::Sealed for $type {}
        impl Safe for $type {
            fn shown(&self) -> Shown {
                Shown(format!("{self:?}"))
            }
        }
    )*};
}
enums!(
    Kind,
    Refused,
    Abort,
    SafetyStop,
    io::ErrorKind,
    StartFailure,
    SaveFailure,
    SensorFileProblem
);

/// Why a run could not start, by kind: [`StartError`] without its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartFailure {
    /// No step can run here.
    Unavailable,
    /// The lock was refused.
    Refused(Refused),
    /// The lock could not be taken.
    Lock(io::ErrorKind),
    /// The record could not be started.
    Record(io::ErrorKind),
    /// A step could not be started.
    Start(io::ErrorKind),
}

impl From<&StartError> for StartFailure {
    fn from(error: &StartError) -> Self {
        match error {
            StartError::Refused(_) => Self::Unavailable,
            StartError::Lock(AcquireError::Refused(refused)) => Self::Refused(*refused),
            StartError::Lock(AcquireError::Io { source, .. }) => Self::Lock(source.kind()),
            StartError::Record(error) => Self::Record(error.kind()),
            StartError::Start(error) => Self::Start(error.kind()),
        }
    }
}

/// Why a record was not saved, by kind: [`SaveError`] without its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SaveFailure {
    /// The save bound passed.
    NotWithin,
    /// A write failed.
    Failed,
}

/// Why `sensors.toml` was not read, by kind: `sensor_settings::LoadError` without its parser's
/// message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SensorFileProblem {
    /// It could not be read.
    Io(io::ErrorKind),
    /// It is too large.
    TooLarge,
    /// It is not text.
    NotText,
    /// It does not parse.
    Syntax,
    /// It has no format number.
    NoFormat,
    /// A newer Cautes wrote it.
    Future,
    /// Its format is not one Cautes writes.
    UnknownFormat,
}

/// Reports how a session returned: a start that failed, a record that was not saved. The window
/// and `cautes run` call it with what the session gave them.
pub(crate) fn session_returned(returned: Result<&Ended, &StartError>) {
    match returned {
        Ok(ended) => match &ended.saved {
            Err(SaveError::NotWithin(bound)) => {
                diagnostic!(
                    "record_not_saved",
                    reason = SaveFailure::NotWithin,
                    bound = *bound
                );
            }
            Err(SaveError::Failed(_)) => {
                diagnostic!("record_not_saved", reason = SaveFailure::Failed);
            }
            Ok(_) | Err(SaveError::NotOver) => {}
        },
        Err(error) => diagnostic!("run_not_started", reason = StartFailure::from(error)),
    }
}

/// Reports what an event of a run tells the log: a safety stop, an engine that could not start
/// or a run that could not go on. Called from the event callbacks of the window and `cautes run`.
pub(crate) fn run_event(event: &RunEvent) {
    if let EventKind::Stopping(StopReason::Safety(stop)) = &event.kind {
        diagnostic!("safety_stop", stop = *stop, at = event.at);
    } else if let EventKind::Aborted(abort) = &event.kind {
        diagnostic!("run_aborted", reason = *abort, at = event.at);
    }
}

/// One diagnostic as it was emitted: its name and its fields, each written by [`Safe::shown`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    /// Since the process started.
    at: Duration,
    name: String,
    fields: Vec<(&'static str, String)>,
}

/// The last [`CAPACITY`] diagnostics.
#[derive(Debug)]
pub(crate) struct Ring {
    /// Its clock: the time since the ring was made, which is at the start of the process.
    clock: SystemClock,
    entries: Mutex<VecDeque<Entry>>,
}

impl Ring {
    /// An empty ring, whose clock starts now.
    pub(crate) fn new() -> Self {
        Self {
            clock: SystemClock::new(),
            entries: Mutex::new(VecDeque::with_capacity(CAPACITY)),
        }
    }

    fn push(&self, entry: Entry) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if entries.len() == CAPACITY {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    /// Adds a diagnostic of `name` with `fields` as they are written, for the tests of what
    /// reads the ring.
    #[cfg(test)]
    pub(crate) fn push_line(&self, name: &str, fields: &[(&'static str, &str)]) {
        self.push(Entry {
            at: Duration::ZERO,
            name: name.to_owned(),
            fields: fields
                .iter()
                .map(|(field, value)| (*field, (*value).to_owned()))
                .collect(),
        });
    }

    /// The diagnostics, oldest first, a line each: the seconds since the start, the name and the
    /// fields.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        self.text_with(|_| None)
    }

    /// The diagnostics as `Ring::text` gives them, each field's value replaced by what
    /// `replace` gives for it, if anything.
    pub(crate) fn text_with(&self, mut replace: impl FnMut(&str) -> Option<String>) -> String {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let mut text = String::new();
        for entry in entries.iter() {
            let _infallible = write!(
                text,
                "{:>10}.{:03} {}",
                entry.at.as_secs(),
                entry.at.subsec_millis(),
                entry.name
            );
            for (field, value) in &entry.fields {
                let value = replace(value).unwrap_or_else(|| value.clone());
                let _infallible = write!(text, " {field}={value}");
            }
            text.push('\n');
        }
        text
    }
}

/// The ring of this process.
static RING: LazyLock<Arc<Ring>> = LazyLock::new(|| Arc::new(Ring::new()));

/// The ring of this process, which the support report reads.
pub(crate) fn ring() -> Arc<Ring> {
    Arc::clone(&RING)
}

/// Whether `metadata` is of a diagnostic event: the filter of the [`DiagnosticLayer`].
pub(crate) fn is_diagnostic(metadata: &tracing::Metadata<'_>) -> bool {
    metadata.target() == TARGET
}

/// The layer that fills a ring with the diagnostic events, and only with them.
#[derive(Debug)]
pub(crate) struct DiagnosticLayer {
    ring: Arc<Ring>,
}

impl DiagnosticLayer {
    /// The layer of this process's ring, which [`ring`] gives.
    pub(crate) fn new() -> Self {
        Self::with_ring(Arc::clone(&RING))
    }

    /// A layer that fills `ring`.
    pub(crate) const fn with_ring(ring: Arc<Ring>) -> Self {
        Self { ring }
    }
}

/// The fields of one event, as written. Strict: [`diagnostic!`] writes its name as a `&str`
/// (`record_str`) and every other field as a `Display` of a [`Shown`] (`record_debug`), never a
/// message, a number, a boolean or an error. A field of any other shape, or a second name, marks
/// the event as not the macro's, and the ring keeps none of it.
#[derive(Default)]
struct Fields {
    name: Option<String>,
    values: Vec<(&'static str, String)>,
    foreign: bool,
}

impl Fields {
    /// What the ring keeps of the event: its name and fields, when the macro wrote it.
    fn kept(self) -> Option<(String, Vec<(&'static str, String)>)> {
        match self.name {
            Some(name) if !self.foreign => Some((name, self.values)),
            _ => None,
        }
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        match field.name() {
            NAME | "message" => self.foreign = true,
            name => self.values.push((name, format!("{value:?}"))),
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == NAME && self.name.is_none() {
            self.name = Some(value.to_owned());
        } else {
            self.foreign = true;
        }
    }

    fn record_f64(&mut self, _field: &Field, _value: f64) {
        self.foreign = true;
    }

    fn record_i64(&mut self, _field: &Field, _value: i64) {
        self.foreign = true;
    }

    fn record_u64(&mut self, _field: &Field, _value: u64) {
        self.foreign = true;
    }

    fn record_i128(&mut self, _field: &Field, _value: i128) {
        self.foreign = true;
    }

    fn record_u128(&mut self, _field: &Field, _value: u128) {
        self.foreign = true;
    }

    fn record_bool(&mut self, _field: &Field, _value: bool) {
        self.foreign = true;
    }

    fn record_bytes(&mut self, _field: &Field, _value: &[u8]) {
        self.foreign = true;
    }

    fn record_error(&mut self, _field: &Field, _value: &(dyn std::error::Error + 'static)) {
        self.foreign = true;
    }
}

impl<S: Subscriber> Layer<S> for DiagnosticLayer {
    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        if !is_diagnostic(event.metadata()) {
            return;
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        let Some((name, fields)) = fields.kept() else {
            return;
        };
        self.ring.push(Entry {
            at: self.ring.clock.now(),
            name,
            fields,
        });
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    /// Runs `emit` with a subscriber of its own, and gives its ring's text without the times.
    fn kept(emit: impl FnOnce()) -> Vec<String> {
        let ring = Arc::new(Ring::new());
        let layer = DiagnosticLayer {
            ring: Arc::clone(&ring),
        };
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), emit);
        ring.text()
            .lines()
            .map(|line| {
                line.trim_start()
                    .split_once(' ')
                    .map_or(line, |(_, rest)| rest)
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn only_the_diagnostics_are_kept_with_their_safe_fields() {
        let lines = kept(|| {
            tracing::warn!("The sequence /home/u/secret.toml is left out: a parser message");
            tracing::info!(target: "cautes::other", "free text");
            diagnostic!("printer_dropped_lines", count = 3_u64);
            diagnostic!(
                "run_not_started",
                reason = StartFailure::Refused(Refused::AlreadyRunning),
                kind = Kind::AllCores
            );
            diagnostic!(
                "sensor",
                id = SensorId {
                    driver: "k10temp".to_owned(),
                    device: "pci-00c3".to_owned(),
                    channel: "temp1".to_owned(),
                },
                after = Duration::from_millis(1500),
                version = Version::APP,
            );
        });
        assert_eq!(
            lines,
            [
                "printer_dropped_lines count=3".to_owned(),
                "run_not_started reason=Refused(AlreadyRunning) kind=AllCores".to_owned(),
                format!(
                    "sensor id=k10temp/pci-00c3/temp1 after=1500 ms version={}",
                    crate::config::VERSION
                ),
            ]
        );
    }

    #[test]
    fn an_event_the_macro_did_not_write_is_not_kept() {
        let path = "/home/u/secret.toml";
        let lines = kept(|| {
            tracing::debug!(target: TARGET, diagnostic = "a", "{path}");
            tracing::debug!(target: TARGET, diagnostic = "b", path);
            tracing::debug!(target: TARGET, diagnostic = "c", diagnostic = "d");
            tracing::debug!(target: TARGET, diagnostic = "e", count = 3_u64);
            tracing::debug!(target: TARGET, diagnostic = "f", flag = true);
            tracing::debug!(target: TARGET, path);
            let error = io::Error::other(path);
            let error: &(dyn std::error::Error + 'static) = &error;
            tracing::debug!(target: TARGET, diagnostic = "g", error);
            diagnostic!("kept", count = 3_u64);
        });
        assert_eq!(lines, ["kept count=3"]);
    }

    #[test]
    fn the_ring_keeps_the_last_ones() {
        let lines = kept(|| {
            for count in 0..CAPACITY + 5 {
                diagnostic!("count", count = count);
            }
        });
        assert_eq!(lines.len(), CAPACITY);
        assert_eq!(lines[0], "count count=5");
        assert_eq!(lines[CAPACITY - 1], format!("count count={}", CAPACITY + 4));
    }

    #[test]
    fn a_session_s_end_and_its_events_are_reported_by_kind() {
        let lines = kept(|| {
            session_returned(Err(&StartError::Record(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "/home/u/.local/share/cautes/runs: denied",
            ))));
            run_event(&RunEvent {
                generation: 1,
                at: Duration::from_secs(2),
                kind: EventKind::Stopping(StopReason::Safety(SafetyStop::Battery)),
            });
            run_event(&RunEvent {
                generation: 1,
                at: Duration::from_secs(3),
                kind: EventKind::Aborted(Abort::NotStarted),
            });
            run_event(&RunEvent {
                generation: 1,
                at: Duration::from_secs(3),
                kind: EventKind::Stopping(StopReason::User),
            });
        });
        assert_eq!(
            lines,
            [
                "run_not_started reason=Record(PermissionDenied)",
                "safety_stop stop=Battery at=2000 ms",
                "run_aborted reason=NotStarted at=3000 ms",
            ]
        );
    }
}
