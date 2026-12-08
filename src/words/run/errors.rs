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

//! The errors section (ui.md 2066 to 2130): the card without errors, the title, subtitle and rows
//! of each kind of error, the short texts of the event log, the graph and the notifications, and
//! the bit histogram.

use std::time::Duration;

use engine::{
    driver::ramtest::Reread,
    supervisor::{ErrorDetail, ErrorKind},
    test::Pattern,
};

use super::{ghz, verdict::error_kind};
use crate::{
    cpu_map::{CoreKind, Thread},
    i18n::{gettext_f, ngettext_f},
    words::{format, setup},
};

/// The section's heading.
pub(crate) fn heading() -> String {
    gettextrs::gettext("Errors")
}

/// When the empty card is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Empty {
    /// A live run.
    Live,
    /// A run that passed.
    Passed,
    /// Any other finished run.
    Ended,
}

/// The card without errors (ui.md 2070 to 2072).
pub(crate) fn none(when: Empty) -> String {
    match when {
        Empty::Live => gettextrs::gettext(
            "None so far. Every worker checks its results against known answers.",
        ),
        Empty::Passed => gettextrs::gettext("None. Every result matched its known answer."),
        Empty::Ended => gettextrs::gettext("None before the run ended."),
    }
}

/// Where a processor error happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CpuPlace {
    /// The logical CPU.
    pub(crate) cpu: u32,
    /// Its core's number.
    pub(crate) core: u32,
    /// Which thread, on a core with two.
    pub(crate) thread: Option<Thread>,
    /// The kind of core, on a processor with two.
    pub(crate) kind: Option<CoreKind>,
}

/// The core part of a title: "core 3, second thread, performance core".
fn core_part(place: &CpuPlace) -> String {
    let mut part = gettext_f("core {n}", &[("n", &place.core.to_string())]);
    match place.thread {
        None => {}
        Some(Thread::First) => part = gettext_f("{core}, first thread", &[("core", &part)]),
        Some(Thread::Second) => part = gettext_f("{core}, second thread", &[("core", &part)]),
    }
    match place.kind {
        None => {}
        Some(CoreKind::Performance) => {
            part = gettext_f("{core}, performance core", &[("core", &part)]);
        }
        Some(CoreKind::Efficiency) => {
            part = gettext_f("{core}, efficiency core", &[("core", &part)]);
        }
    }
    part
}

/// A processor error's title (ui.md 2080 to 2086): "CPU 19 (core 3, second thread): wrong result
/// after 41 min 12 s", "CPU 5 (core 5, first thread): worker crashed after 45 min 06 s
/// (segmentation fault)". `silence` is how long a hung worker made no progress.
pub(crate) fn processor_title(
    place: &CpuPlace,
    kind: ErrorKind,
    after: Duration,
    detail: &ErrorDetail,
    silence: Duration,
) -> String {
    let title = gettext_f(
        // Translators: as in "CPU 19 (core 3, second thread): wrong result after 41 min 12 s".
        "CPU {cpu} ({core}): {kind} after {duration}",
        &[
            ("cpu", &place.cpu.to_string()),
            ("core", &core_part(place)),
            ("kind", &error_kind(kind)),
            ("duration", &format::duration(after)),
        ],
    );
    let extra = match kind {
        ErrorKind::Crash => ended_by(detail),
        ErrorKind::Hang => Some(no_progress(silence)),
        ErrorKind::WrongResult
        | ErrorKind::DiagnosticFailure
        | ErrorKind::Memory
        | ErrorKind::ReportedByKernel => None,
    };
    match extra {
        Some(extra) => gettext_f(
            // Translators: what ended a worker, as in "… after 45 min 06 s (segmentation fault)".
            "{title} ({extra})",
            &[("title", &title), ("extra", &extra)],
        ),
        None => title,
    }
}

/// "no progress for 30 s".
fn no_progress(silence: Duration) -> String {
    gettext_f(
        "no progress for {s} s",
        &[("s", &silence.as_secs().to_string())],
    )
}

/// What ended a crashed worker: its signal, or the status it exited with.
fn ended_by(detail: &ErrorDetail) -> Option<String> {
    match detail {
        ErrorDetail::Signal(signal) => Some(signal_name(*signal)),
        ErrorDetail::Exit(status) => Some(gettext_f(
            // Translators: a worker that exited when it should not have, with this status.
            "exit status {n}",
            &[("n", &status.to_string())],
        )),
        ErrorDetail::None
        | ErrorDetail::Code(_)
        | ErrorDetail::Diagnostic { .. }
        | ErrorDetail::Memory(_)
        | ErrorDetail::Kernel { .. } => None,
    }
}

/// A signal's name in words, by its number on Linux (x86-64 and `AArch64` share them):
/// "segmentation fault"; "signal 31" for one without a name here.
pub(crate) fn signal_name(signal: i32) -> String {
    match signal {
        4 => gettextrs::gettext("illegal instruction"),
        6 => gettextrs::gettext("aborted"),
        7 => gettextrs::gettext("bus error"),
        8 => gettextrs::gettext("arithmetic exception"),
        9 => gettextrs::gettext("killed"),
        11 => gettextrs::gettext("segmentation fault"),
        15 => gettextrs::gettext("terminated"),
        other => gettext_f("signal {n}", &[("n", &other.to_string())]),
    }
}

/// A processor error's subtitle (ui.md 2087 to 2091): "Size 128K, AVX2. 90.3 °C, 3.70 GHz." The
/// size is left out in the Processor Diagnostic test.
pub(crate) fn processor_subtitle(
    size: Option<&str>,
    instruction_set: Option<&str>,
    temperature: Option<&str>,
    clock_khz: Option<u64>,
) -> String {
    let what = match (size, instruction_set) {
        (Some(size), Some(set)) => Some(gettext_f(
            "Size {size}, {set}.",
            &[("size", size), ("set", set)],
        )),
        (None, Some(set)) => Some(gettext_f("{set}.", &[("set", set)])),
        (Some(size), None) => Some(gettext_f("Size {size}.", &[("size", size)])),
        (None, None) => None,
    };
    let clock = clock_khz.map(|khz| gettext_f("{value} GHz", &[("value", &ghz(khz))]));
    let readings = match (temperature, clock) {
        (Some(temperature), Some(clock)) => Some(gettext_f(
            "{temperature}, {clock}.",
            &[("temperature", temperature), ("clock", &clock)],
        )),
        (Some(reading), None) => Some(gettext_f("{reading}.", &[("reading", reading)])),
        (None, Some(reading)) => Some(gettext_f("{reading}.", &[("reading", &reading)])),
        (None, None) => None,
    };
    match (what, readings) {
        (Some(what), Some(readings)) => gettext_f(
            "{what} {readings}",
            &[("what", &what), ("readings", &readings)],
        ),
        (Some(part), None) | (None, Some(part)) => part,
        (None, None) => String::new(),
    }
}

/// A diagnostic failure's subtitle: "FMA3, double precision, 256-bit. Expected 0x3ff3c0ca428c59fb,
/// got 0x3ff3c0ca428c59f9.", or the test alone when the engine gave no values.
pub(crate) fn diagnostic_subtitle(test: &str, values: Option<(&str, &str)>) -> String {
    match values {
        Some((expected, actual)) => gettext_f(
            "{test}. Expected {expected}, got {actual}.",
            &[("test", test), ("expected", expected), ("actual", actual)],
        ),
        None => gettext_f("{test}.", &[("test", test)]),
    }
}

/// The rows of an error's expander.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// "Logical CPU".
    LogicalCpu,
    /// "Physical core".
    PhysicalCore,
    /// "Kind of core".
    KindOfCore,
    /// "Time into the test".
    TimeIntoTest,
    /// "Computation size".
    ComputationSize,
    /// "Instruction set".
    InstructionSet,
    /// "Diagnostic test".
    DiagnosticTest,
    /// "Expected".
    Expected,
    /// "Actual".
    Actual,
    /// "Bits that differ".
    BitsThatDiffer,
    /// "Temperature".
    Temperature,
    /// "Clock".
    Clock,
    /// "Signal".
    Signal,
    /// "No progress for".
    NoProgressFor,
    /// "Address".
    Address,
    /// "Read".
    Read,
    /// "Second read".
    SecondRead,
    /// "Pattern test".
    PatternTest,
    /// "Thread".
    Thread,
    /// "Kind".
    Kind,
    /// "Count".
    Count,
}

/// A row's title.
pub(crate) fn row(row: Row) -> String {
    match row {
        Row::LogicalCpu => gettextrs::gettext("Logical CPU"),
        Row::PhysicalCore => gettextrs::gettext("Physical core"),
        Row::KindOfCore => gettextrs::gettext("Kind of core"),
        Row::TimeIntoTest => gettextrs::gettext("Time into the test"),
        Row::ComputationSize => gettextrs::gettext("Computation size"),
        Row::InstructionSet => gettextrs::gettext("Instruction set"),
        Row::DiagnosticTest => gettextrs::gettext("Diagnostic test"),
        Row::Expected => gettextrs::gettext("Expected"),
        Row::Actual => gettextrs::gettext("Actual"),
        Row::BitsThatDiffer => gettextrs::gettext("Bits that differ"),
        Row::Temperature => gettextrs::gettext("Temperature"),
        Row::Clock => gettextrs::gettext("Clock"),
        Row::Signal => gettextrs::gettext("Signal"),
        Row::NoProgressFor => gettextrs::gettext("No progress for"),
        Row::Address => gettextrs::gettext("Address"),
        Row::Read => gettextrs::gettext("Read"),
        Row::SecondRead => gettextrs::gettext("Second read"),
        Row::PatternTest => gettextrs::gettext("Pattern test"),
        Row::Thread => gettextrs::gettext("Thread"),
        Row::Kind => gettextrs::gettext("Kind"),
        Row::Count => gettextrs::gettext("Count"),
    }
}

/// "Logical CPU": "CPU 19".
pub(crate) fn logical_cpu(cpu: u32) -> String {
    format::cpus(&[cpu])
}

/// "Physical core": "Core 3, second thread", or "Core 25" on a core with one thread.
pub(crate) fn physical_core(core: u32, thread: Option<Thread>) -> String {
    let name = format::cores(&[core]);
    match thread {
        None => name,
        Some(Thread::First) => gettext_f("{core}, first thread", &[("core", &name)]),
        Some(Thread::Second) => gettext_f("{core}, second thread", &[("core", &name)]),
    }
}

/// "Kind of core": "Performance" or "Efficiency".
pub(crate) fn kind_of_core(kind: CoreKind) -> String {
    match kind {
        CoreKind::Performance => gettextrs::gettext("Performance"),
        CoreKind::Efficiency => gettextrs::gettext("Efficiency"),
    }
}

/// "Temperature": "90.3 °C, this core" with a temperature per core, else "…, package".
pub(crate) fn temperature_row(temperature: &str, per_core: bool) -> String {
    if per_core {
        gettext_f("{temperature}, this core", &[("temperature", temperature)])
    } else {
        gettext_f("{temperature}, package", &[("temperature", temperature)])
    }
}

/// The placeholder of "Temperature" without a sensor.
pub(crate) fn no_temperature() -> String {
    gettextrs::gettext("Not measured: no temperature sensor")
}

/// "Clock": "3.70 GHz".
pub(crate) fn clock(khz: u64) -> String {
    gettext_f("{value} GHz", &[("value", &ghz(khz))])
}

/// The placeholder of "Clock" without clock information.
pub(crate) fn no_clock() -> String {
    gettextrs::gettext("Not known: no clock information")
}

/// "No progress for": "30 s".
pub(crate) fn silence(silence: Duration) -> String {
    format::duration(silence)
}

/// "Bits that differ" of a diagnostic failure: "Bit 1", "Bits 1 and 4".
pub(crate) fn diagnostic_bits(bits: &[u32]) -> String {
    if bits.is_empty() {
        return gettextrs::gettext("None");
    }
    ngettext_f(
        "Bit {list}",
        "Bits {list}",
        bits.len() as u64,
        &[("list", &format::numbers(bits))],
    )
}

/// The bits set in `difference`, from the highest.
pub(crate) fn bits(difference: u64) -> Vec<u32> {
    (0..64)
        .rev()
        .filter(|bit| difference >> bit & 1 == 1)
        .collect()
}

/// A memory error's title (ui.md 2104 to 2105): "Memory: 3 errors in “Moving inversions”, round
/// 2"; `round` counts from 1.
pub(crate) fn memory_title(count: u64, pattern: Pattern, round: u64) -> String {
    gettext_f(
        "{errors}, round {r}",
        &[
            ("errors", &memory_short(count, pattern)),
            ("r", &round.to_string()),
        ],
    )
}

/// A memory error's subtitle: "First after 4 min 12 s. Bit 14, bit 3. The test cannot tell which
/// module holds the address."
pub(crate) fn memory_subtitle(after: Duration, bits: &[u32]) -> String {
    let mut named = bits.iter().map(ToString::to_string);
    let first = named
        .next()
        .map_or_else(String::new, |bit| gettext_f("Bit {b}", &[("b", &bit)]));
    let bits = named.fold(first, |all, bit| {
        gettext_f("{bits}, bit {b}", &[("bits", &all), ("b", &bit)])
    });
    let first = gettext_f(
        "First after {duration}.",
        &[("duration", &format::duration(after))],
    );
    let cannot = gettextrs::gettext("The test cannot tell which module holds the address.");
    if bits.is_empty() {
        // A wrong word always has a differing bit; a malformed report shows no empty list.
        return gettext_f(
            "{first} {cannot}",
            &[("first", &first), ("cannot", &cannot)],
        );
    }
    gettext_f(
        "{first} {bits}. {cannot}",
        &[("first", &first), ("bits", &bits), ("cannot", &cannot)],
    )
}

/// An address: "0x7f3a5c2e1040".
pub(crate) fn address(address: u64) -> String {
    format!("{address:#x}")
}

/// A word, all 16 digits: "0xffffffffffffbfff".
pub(crate) fn word(word: u64) -> String {
    format!("{word:#018x}")
}

/// "Bits that differ" of a memory error: "bit 14", "bits 3 and 14".
pub(crate) fn memory_bits(bits: &[u32]) -> String {
    if bits.is_empty() {
        return gettextrs::gettext("none");
    }
    ngettext_f(
        "bit {list}",
        "bits {list}",
        bits.len() as u64,
        &[("list", &format::numbers(bits))],
    )
}

/// "Second read".
pub(crate) fn second_read(reread: Reread) -> String {
    match reread {
        Reread::Correct => gettextrs::gettext("Correct: the error did not repeat"),
        Reread::Same => gettextrs::gettext("Wrong again"),
        Reread::Other => gettextrs::gettext("Wrong again, with another value"),
    }
}

/// "Pattern test": "Moving inversions, round 2".
pub(crate) fn pattern_round(pattern: Pattern, round: u64) -> String {
    gettext_f(
        "{pattern}, round {r}",
        &[
            ("pattern", &setup::pattern(pattern)),
            ("r", &round.to_string()),
        ],
    )
}

/// "Thread": "Memory thread 3".
pub(crate) fn memory_thread(thread: u32) -> String {
    gettext_f("Memory thread {n}", &[("n", &thread.to_string())])
}

/// What the kernel counted, from the supervisor's counter name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    /// `edac … corrected`.
    MemoryCorrected,
    /// `edac … uncorrected`.
    MemoryNotCorrected,
    /// `machine check`.
    MachineCheck,
    /// `deferred error` and any counter this version does not know.
    Deferred,
}

impl KernelKind {
    /// The kind of a counter.
    pub(crate) fn of(counter: &str) -> Self {
        if counter.starts_with("edac ") && counter.ends_with(" uncorrected") {
            Self::MemoryNotCorrected
        } else if counter.starts_with("edac ") {
            Self::MemoryCorrected
        } else if counter == "machine check" {
            Self::MachineCheck
        } else {
            Self::Deferred
        }
    }
}

/// "Kind": "Machine check".
pub(crate) fn kernel_kind(kind: KernelKind) -> String {
    match kind {
        KernelKind::MemoryCorrected => gettextrs::gettext("Memory error, corrected"),
        KernelKind::MemoryNotCorrected => gettextrs::gettext("Memory error, not corrected"),
        KernelKind::MachineCheck => gettextrs::gettext("Machine check"),
        KernelKind::Deferred => gettextrs::gettext("Deferred error"),
    }
}

/// "{n} {kind in lower case}": "1 machine check", "2 memory errors, corrected".
fn kernel_count(count: u64, kind: KernelKind) -> String {
    let n = format::integer(count);
    let args = [("n", n.as_str())];
    match kind {
        KernelKind::MemoryCorrected => ngettext_f(
            "{n} memory error, corrected",
            "{n} memory errors, corrected",
            count,
            &args,
        ),
        KernelKind::MemoryNotCorrected => ngettext_f(
            "{n} memory error, not corrected",
            "{n} memory errors, not corrected",
            count,
            &args,
        ),
        KernelKind::MachineCheck => {
            ngettext_f("{n} machine check", "{n} machine checks", count, &args)
        }
        KernelKind::Deferred => {
            ngettext_f("{n} deferred error", "{n} deferred errors", count, &args)
        }
    }
}

/// An error the kernel counted, its title: "Reported by the kernel: 1 machine check".
pub(crate) fn kernel_title(count: u64, kind: KernelKind) -> String {
    gettext_f(
        "Reported by the kernel: {count}",
        &[("count", &kernel_count(count, kind))],
    )
}

/// Its subtitle: "Counted during the run, 12 min in. The kernel does not say which core."
pub(crate) fn kernel_subtitle(after: Duration) -> String {
    gettext_f(
        "Counted during the run, {duration} in. The kernel does not say which core.",
        &[("duration", &format::duration(after))],
    )
}

/// The short text of a processor error: "CPU 19 (core 3): wrong result".
pub(crate) fn processor_short(cpu: u32, core: u32, kind: ErrorKind) -> String {
    gettext_f(
        "CPU {cpu} (core {core}): {kind}",
        &[
            ("cpu", &cpu.to_string()),
            ("core", &core.to_string()),
            ("kind", &error_kind(kind)),
        ],
    )
}

/// The short text of memory errors: "Memory: 3 errors in “Moving inversions”".
pub(crate) fn memory_short(count: u64, pattern: Pattern) -> String {
    ngettext_f(
        "Memory: {n} error in “{pattern}”",
        "Memory: {n} errors in “{pattern}”",
        count,
        &[
            ("n", &format::integer(count)),
            ("pattern", &setup::pattern(pattern)),
        ],
    )
}

/// The short text of an error the kernel counted: "Kernel: machine check".
pub(crate) fn kernel_short(kind: KernelKind) -> String {
    let kind = match kind {
        KernelKind::MemoryCorrected => gettextrs::gettext("memory error, corrected"),
        KernelKind::MemoryNotCorrected => gettextrs::gettext("memory error, not corrected"),
        KernelKind::MachineCheck => gettextrs::gettext("machine check"),
        KernelKind::Deferred => gettextrs::gettext("deferred error"),
    };
    gettext_f("Kernel: {kind}", &[("kind", &kind)])
}

/// The histogram's heading.
pub(crate) fn histogram_heading() -> String {
    gettextrs::gettext("How often each of the 64 bit positions was wrong")
}

/// The labels under its ends: "Bit 63" and "Bit 0".
pub(crate) fn histogram_ends() -> [String; 2] {
    [
        gettext_f("Bit {b}", &[("b", "63")]),
        gettext_f("Bit {b}", &[("b", "0")]),
    ]
}

/// Over a wrong position's bar: "3×".
pub(crate) fn bar_count(count: u64) -> String {
    gettext_f("{n}×", &[("n", &format::integer(count))])
}

/// Under it: "bit 14".
pub(crate) fn bar_bit(bit: u32) -> String {
    gettext_f("bit {b}", &[("b", &bit.to_string())])
}

/// A bar's tooltip: "Bit 14: 3 times wrong", "Bit 2: never wrong".
pub(crate) fn bar_tooltip(bit: u32, count: u64) -> String {
    if count == 0 {
        return gettext_f("Bit {b}: never wrong", &[("b", &bit.to_string())]);
    }
    ngettext_f(
        "Bit {b}: {n} time wrong",
        "Bit {b}: {n} times wrong",
        count,
        &[("b", &bit.to_string()), ("n", &format::integer(count))],
    )
}

/// The histogram's accessible label: "Wrong bit positions: bit 14 3 times. Bit 63 on the left,
/// bit 0 on the right." `counts` are the wrong positions, highest bit first.
pub(crate) fn histogram_label(counts: &[(u32, u64)]) -> String {
    let positions: Vec<String> = counts
        .iter()
        .map(|(bit, count)| {
            ngettext_f(
                "bit {b} {n} time",
                "bit {b} {n} times",
                *count,
                &[("b", &bit.to_string()), ("n", &format::integer(*count))],
            )
        })
        .collect();
    let positions = if positions.is_empty() {
        gettextrs::gettext("none")
    } else {
        format::list(&positions)
    };
    gettext_f(
        "Wrong bit positions: {positions}. Bit 63 on the left, bit 0 on the right.",
        &[("positions", &positions)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;

    #[test]
    fn without_errors() {
        // ui.md 2068 to 2072.
        assert_eq!(heading(), "Errors");
        assert_eq!(
            none(Empty::Live),
            "None so far. Every worker checks its results against known answers."
        );
        assert_eq!(
            none(Empty::Passed),
            "None. Every result matched its known answer."
        );
        assert_eq!(none(Empty::Ended), "None before the run ended.");
    }

    #[test]
    fn processor_errors() {
        // ui.md 2078 to 2100.
        let second = CpuPlace {
            cpu: 19,
            core: 3,
            thread: Some(Thread::Second),
            kind: None,
        };
        let silence = Duration::from_secs(30);
        assert_eq!(
            processor_title(
                &second,
                ErrorKind::WrongResult,
                Duration::from_secs(41 * MIN + 12),
                &ErrorDetail::Code("ERR_CARRY".to_owned()),
                silence
            ),
            "CPU 19 (core 3, second thread): wrong result after 41 min 12 s"
        );
        let first = CpuPlace {
            cpu: 5,
            core: 5,
            thread: Some(Thread::First),
            kind: None,
        };
        assert_eq!(
            processor_title(
                &first,
                ErrorKind::Crash,
                Duration::from_secs(45 * MIN + 6),
                &ErrorDetail::Signal(11),
                silence
            ),
            "CPU 5 (core 5, first thread): worker crashed after 45 min 06 s (segmentation fault)"
        );
        let performance = CpuPlace {
            cpu: 2,
            core: 4,
            thread: Some(Thread::First),
            kind: Some(CoreKind::Performance),
        };
        assert_eq!(
            processor_title(
                &performance,
                ErrorKind::Hang,
                Duration::from_secs(40 * MIN),
                &ErrorDetail::None,
                silence
            ),
            "CPU 2 (core 4, first thread, performance core): worker hung after 40 min (no progress for 30 s)"
        );
        let efficiency = CpuPlace {
            cpu: 13,
            core: 25,
            thread: None,
            kind: Some(CoreKind::Efficiency),
        };
        assert_eq!(
            processor_title(
                &efficiency,
                ErrorKind::DiagnosticFailure,
                Duration::from_secs(5 * MIN),
                &ErrorDetail::None,
                silence
            ),
            "CPU 13 (core 25, efficiency core): diagnostic test failed after 5 min"
        );
        assert_eq!(
            processor_title(
                &efficiency,
                ErrorKind::Crash,
                Duration::from_secs(5 * MIN),
                &ErrorDetail::Exit(3),
                silence
            ),
            "CPU 13 (core 25, efficiency core): worker crashed after 5 min (exit status 3)"
        );
    }

    #[test]
    fn processor_subtitles_and_rows() {
        // ui.md 2087 to 2100.
        // ui.md 2087 to 2090, the signals settled in M4b, by their numbers on Linux.
        let signals = [
            (4, "illegal instruction"),
            (6, "aborted"),
            (7, "bus error"),
            (8, "arithmetic exception"),
            (9, "killed"),
            (11, "segmentation fault"),
            (15, "terminated"),
            (31, "signal 31"),
        ];
        for (number, name) in signals {
            assert_eq!(signal_name(number), name);
        }
        assert_eq!(
            processor_subtitle(Some("128K"), Some("AVX2"), Some("90.3 °C"), Some(3_700_000)),
            "Size 128K, AVX2. 90.3 °C, 3.70 GHz."
        );
        assert_eq!(
            processor_subtitle(Some("128K"), None, None, None),
            "Size 128K."
        );
        assert_eq!(
            processor_subtitle(None, None, Some("90.3 °C"), None),
            "90.3 °C."
        );
        assert_eq!(
            processor_subtitle(None, Some("AVX2"), Some("90.3 °C"), Some(3_700_000)),
            "AVX2. 90.3 °C, 3.70 GHz."
        );
        assert_eq!(processor_subtitle(None, Some("SSE2"), None, None), "SSE2.");
        assert_eq!(
            diagnostic_subtitle(
                "FMA3, double precision, 256-bit",
                Some(("0x3ff3c0ca428c59fb", "0x3ff3c0ca428c59f9"))
            ),
            "FMA3, double precision, 256-bit. Expected 0x3ff3c0ca428c59fb, got 0x3ff3c0ca428c59f9."
        );
        assert_eq!(logical_cpu(19), "CPU 19");
        assert_eq!(
            physical_core(3, Some(Thread::Second)),
            "Core 3, second thread"
        );
        assert_eq!(physical_core(25, None), "Core 25");
        assert_eq!(kind_of_core(CoreKind::Performance), "Performance");
        assert_eq!(kind_of_core(CoreKind::Efficiency), "Efficiency");
        assert_eq!(temperature_row("90.3 °C", true), "90.3 °C, this core");
        assert_eq!(temperature_row("90.3 °C", false), "90.3 °C, package");
        assert_eq!(no_temperature(), "Not measured: no temperature sensor");
        assert_eq!(clock(3_700_000), "3.70 GHz");
        assert_eq!(no_clock(), "Not known: no clock information");
        assert_eq!(silence_row(), "30 s");
        assert_eq!(diagnostic_bits(&[1]), "Bit 1");
    }

    fn silence_row() -> String {
        silence(Duration::from_secs(30))
    }

    #[test]
    fn every_row_has_its_title() {
        let rows = [
            (Row::LogicalCpu, "Logical CPU"),
            (Row::PhysicalCore, "Physical core"),
            (Row::KindOfCore, "Kind of core"),
            (Row::TimeIntoTest, "Time into the test"),
            (Row::ComputationSize, "Computation size"),
            (Row::InstructionSet, "Instruction set"),
            (Row::DiagnosticTest, "Diagnostic test"),
            (Row::Expected, "Expected"),
            (Row::Actual, "Actual"),
            (Row::BitsThatDiffer, "Bits that differ"),
            (Row::Temperature, "Temperature"),
            (Row::Clock, "Clock"),
            (Row::Signal, "Signal"),
            (Row::NoProgressFor, "No progress for"),
            (Row::Address, "Address"),
            (Row::Read, "Read"),
            (Row::SecondRead, "Second read"),
            (Row::PatternTest, "Pattern test"),
            (Row::Thread, "Thread"),
            (Row::Kind, "Kind"),
            (Row::Count, "Count"),
        ];
        for (each, title) in rows {
            assert_eq!(row(each), title);
        }
    }

    #[test]
    fn memory_and_kernel_errors() {
        // ui.md 2102 to 2120.
        assert_eq!(
            memory_title(3, Pattern::MovingInversions, 2),
            "Memory: 3 errors in “Moving inversions”, round 2"
        );
        assert_eq!(
            memory_subtitle(Duration::from_secs(4 * MIN + 12), &[14]),
            "First after 4 min 12 s. Bit 14. The test cannot tell which module holds the address."
        );
        assert_eq!(
            memory_subtitle(Duration::from_secs(4 * MIN + 12), &[14, 3]),
            "First after 4 min 12 s. Bit 14, bit 3. The test cannot tell which module holds the address."
        );
        assert_eq!(
            memory_subtitle(Duration::from_secs(4 * MIN + 12), &[]),
            "First after 4 min 12 s. The test cannot tell which module holds the address."
        );
        assert_eq!(memory_bits(&[]), "none");
        assert_eq!(diagnostic_bits(&[]), "None");
        assert_eq!(address(0x7f3a_5c2e_1040), "0x7f3a5c2e1040");
        assert_eq!(word(u64::MAX), "0xffffffffffffffff");
        assert_eq!(word(0xffff_ffff_ffff_bfff), "0xffffffffffffbfff");
        assert_eq!(bits(0x4000), [14]);
        assert_eq!(memory_bits(&bits(0x4000)), "bit 14");
        assert_eq!(
            second_read(Reread::Correct),
            "Correct: the error did not repeat"
        );
        assert_eq!(second_read(Reread::Same), "Wrong again");
        assert_eq!(
            second_read(Reread::Other),
            "Wrong again, with another value"
        );
        assert_eq!(
            pattern_round(Pattern::MovingInversions, 2),
            "Moving inversions, round 2"
        );
        assert_eq!(memory_thread(3), "Memory thread 3");
        assert_eq!(KernelKind::of("machine check"), KernelKind::MachineCheck);
        assert_eq!(
            KernelKind::of("edac mc0 corrected"),
            KernelKind::MemoryCorrected
        );
        assert_eq!(
            KernelKind::of("edac mc0 uncorrected"),
            KernelKind::MemoryNotCorrected
        );
        assert_eq!(KernelKind::of("deferred error"), KernelKind::Deferred);
        assert_eq!(
            kernel_title(1, KernelKind::MachineCheck),
            "Reported by the kernel: 1 machine check"
        );
        assert_eq!(
            kernel_title(2, KernelKind::MemoryCorrected),
            "Reported by the kernel: 2 memory errors, corrected"
        );
        assert_eq!(
            kernel_subtitle(Duration::from_secs(12 * MIN)),
            "Counted during the run, 12 min in. The kernel does not say which core."
        );
        assert_eq!(kernel_kind(KernelKind::MachineCheck), "Machine check");
        assert_eq!(kernel_kind(KernelKind::Deferred), "Deferred error");
        assert_eq!(
            processor_short(19, 3, ErrorKind::WrongResult),
            "CPU 19 (core 3): wrong result"
        );
        assert_eq!(
            memory_short(1, Pattern::MovingInversions),
            "Memory: 1 error in “Moving inversions”"
        );
        assert_eq!(
            kernel_short(KernelKind::MachineCheck),
            "Kernel: machine check"
        );
    }

    #[test]
    fn the_bit_histogram() {
        // ui.md 2122 to 2130.
        assert_eq!(
            histogram_heading(),
            "How often each of the 64 bit positions was wrong"
        );
        assert_eq!(histogram_ends(), ["Bit 63", "Bit 0"]);
        assert_eq!(bar_count(3), "3×");
        assert_eq!(bar_bit(14), "bit 14");
        assert_eq!(bar_tooltip(14, 3), "Bit 14: 3 times wrong");
        assert_eq!(bar_tooltip(14, 1), "Bit 14: 1 time wrong");
        assert_eq!(bar_tooltip(2, 0), "Bit 2: never wrong");
        assert_eq!(
            histogram_label(&[(14, 3)]),
            "Wrong bit positions: bit 14 3 times. Bit 63 on the left, bit 0 on the right."
        );
        assert_eq!(
            histogram_label(&[]),
            "Wrong bit positions: none. Bit 63 on the left, bit 0 on the right."
        );
    }
}
