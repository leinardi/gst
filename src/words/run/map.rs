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

//! The CPU map card of a run (ui.md 1767 to 1876): its heading and caption, the value switch,
//! the tooltips of a core and a cell, the cells' values, the states' words, the legend and the
//! note of the memory test. The structure's titles are those of the chooser
//! ([`crate::words::cpu_map`]).

use std::time::Duration;

use engine::{state::CpuState, test::LoadPattern};

use super::ghz;
use crate::{
    cpu_map::{CoreKind, RankMark, Thread},
    i18n::{gettext_f, ngettext_f},
    words::format,
};

/// The card's heading: "Logical CPUs", or "Processor" in the Memory test.
pub(crate) fn heading(memory: bool) -> String {
    if memory {
        gettextrs::gettext("Processor")
    } else {
        gettextrs::gettext("Logical CPUs")
    }
}

/// What each cell shows (ui.md 1777 to 1797).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Value {
    /// The CPU's clock.
    #[default]
    Clock,
    /// The core's temperature, in its box's header.
    Temperature,
    /// The self-tests the CPU completed in this step.
    SelfTests,
    /// The CPU's utilisation.
    Load,
}

/// A choice of the value switch.
pub(crate) fn value(value: Value) -> String {
    match value {
        Value::Clock => gettextrs::gettext("Clock"),
        Value::Temperature => gettextrs::gettext("Temperature"),
        Value::SelfTests => gettextrs::gettext("Self-Tests"),
        Value::Load => gettextrs::gettext("Load"),
    }
}

/// The toast when "Temperature" is chosen on a processor without a temperature per core.
pub(crate) fn no_temperature_per_core() -> String {
    gettextrs::gettext("No temperature per core on this processor")
}

/// The caption (ui.md 1769 to 1774): "32 logical CPUs on 16 cores · clock in GHz", "128 logical
/// CPUs on 64 cores in 2 packages · clock in GHz, at the end". `value` is none in the Memory test.
pub(crate) fn caption(
    cpus: u64,
    cores: u64,
    packages: u64,
    value: Option<Value>,
    done: bool,
) -> String {
    let on_cores = ngettext_f("{c} core", "{c} cores", cores, &[("c", &cores.to_string())]);
    let on = ngettext_f(
        // Translators: {cores} is "16 cores", as in "32 logical CPUs on 16 cores".
        "{t} logical CPU on {cores}",
        "{t} logical CPUs on {cores}",
        cpus,
        &[("t", &cpus.to_string()), ("cores", &on_cores)],
    );
    let on = if packages > 1 {
        gettext_f(
            // Translators: as in "128 logical CPUs on 64 cores in 2 packages".
            "{cpus} in {p} packages",
            &[("cpus", &on), ("p", &packages.to_string())],
        )
    } else {
        on
    };
    let Some(value) = value else {
        return on;
    };
    let suffix = match value {
        Value::Clock => gettextrs::gettext("clock in GHz"),
        Value::Temperature => gettextrs::gettext("temperature per core"),
        Value::SelfTests => gettextrs::gettext("self-tests completed"),
        Value::Load => gettextrs::gettext("utilisation"),
    };
    let suffix = if done {
        gettext_f("{value}, at the end", &[("value", &suffix)])
    } else {
        suffix
    };
    gettext_f(
        // Translators: the CPUs and the value each cell shows, as in "32 logical CPUs on 16 cores
        // · clock in GHz".
        "{cpus} · {value}",
        &[("cpus", &on), ("value", &suffix)],
    )
}

/// A state's word; the idle state has none (ui.md 1838 to 1849).
pub(crate) fn state(state: CpuState) -> Option<String> {
    Some(match state {
        CpuState::NotYetTested => gettextrs::gettext("Not yet tested"),
        CpuState::Waiting => gettextrs::gettext("Waiting"),
        CpuState::Running => gettextrs::gettext("Running"),
        CpuState::Passed => gettextrs::gettext("Passed"),
        CpuState::Failed => gettextrs::gettext("Failed"),
        CpuState::Skipped => gettextrs::gettext("Skipped"),
        CpuState::NotPartOfTest => gettextrs::gettext("Not part of this test"),
        CpuState::NotSelected => gettextrs::gettext("Not selected"),
        CpuState::NoErrorsBeforeStop => gettextrs::gettext("No errors before the stop"),
        CpuState::Idle => return None,
    })
}

/// The legend's order (ui.md 1869 to 1871); the idle state has no entry.
pub(crate) const LEGEND: [CpuState; 9] = [
    CpuState::Waiting,
    CpuState::Running,
    CpuState::Passed,
    CpuState::NoErrorsBeforeStop,
    CpuState::Failed,
    CpuState::Skipped,
    CpuState::NotYetTested,
    CpuState::NotPartOfTest,
    CpuState::NotSelected,
];

/// The note of the Memory test under the map: "The memory test uses 16 threads; its result is not
/// per CPU."
pub(crate) fn memory_note(threads: u32) -> String {
    ngettext_f(
        "The memory test uses {n} thread; its result is not per CPU.",
        "The memory test uses {n} threads; its result is not per CPU.",
        u64::from(threads),
        &[("n", &threads.to_string())],
    )
}

/// The glyph of a core's mark before its rank: "★" for the best core of its cache group, "●" for
/// the second best. A shape, not a word: the tooltip and the note under the map say what it means.
pub(crate) const fn rank_glyph(mark: RankMark) -> &'static str {
    match mark {
        RankMark::Best => "★",
        RankMark::Second => "●",
    }
}

/// The note under a map that shows the ranks.
pub(crate) fn rank_note() -> String {
    // Translators: ★ and ● are the marks drawn before a core's rank on the map; keep them.
    gettextrs::gettext(
        "★ the best core of its cache group, ● the second best. The numbers are the preference rank, as the system reports it: higher is preferred.",
    )
}

/// A core box's tooltip (ui.md 1822 to 1824): "Core 0, performance core, 45.2 °C, preference
/// 70, the best of its cache group". The temperature and the rank only when the header shows them,
/// the rank with its mark if it has one.
pub(crate) fn core_tooltip(
    core: u32,
    kind: Option<CoreKind>,
    temperature: Option<&str>,
    rank: Option<(u32, Option<RankMark>)>,
) -> String {
    let mut tooltip = format::cores(&[core]);
    match kind {
        None => {}
        Some(CoreKind::Performance) => {
            tooltip = gettext_f("{core}, performance core", &[("core", &tooltip)]);
        }
        Some(CoreKind::Efficiency) => {
            tooltip = gettext_f("{core}, efficiency core", &[("core", &tooltip)]);
        }
    }
    if let Some(temperature) = temperature {
        tooltip = gettext_f(
            "{core}, {temperature}",
            &[("core", &tooltip), ("temperature", temperature)],
        );
    }
    if let Some((rank, mark)) = rank {
        let arguments = [("core", tooltip.as_str()), ("rank", &rank.to_string())];
        tooltip = match mark {
            None => gettext_f("{core}, preference {rank}", &arguments),
            Some(RankMark::Best) => gettext_f(
                "{core}, preference {rank}, the best of its cache group",
                &arguments,
            ),
            Some(RankMark::Second) => gettext_f(
                "{core}, preference {rank}, the second best of its cache group",
                &arguments,
            ),
        };
    }
    tooltip
}

/// A core box's tooltip with the core's pauses under a load pattern: "Core 3, 45.2 °C, Load and
/// Idle · 9 pauses".
pub(crate) fn with_pauses(tooltip: &str, pattern: LoadPattern, pauses: u64) -> String {
    ngettext_f(
        // Translators: {core} is a core box's tooltip, {pattern} a load pattern, as in "Core 3, Load
        // and Idle · 9 pauses".
        "{core}, {pattern} · {n} pause",
        "{core}, {pattern} · {n} pauses",
        pauses,
        &[
            ("core", tooltip),
            ("pattern", &crate::words::setup::load_pattern(pattern)),
            ("n", &pauses.to_string()),
        ],
    )
}

/// The note under the map of a run under a load pattern: what its pauses are.
pub(crate) fn pauses_note() -> String {
    gettextrs::gettext(
        "A pause is an idle window in which every thread of the core was confirmed paused; each core’s tooltip counts its pauses.",
    )
}

/// What a cell's tooltip tells (ui.md 1827 to 1834).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellTip {
    /// The logical CPU.
    pub(crate) cpu: u32,
    /// Its core's number.
    pub(crate) core: u32,
    /// Which thread, on a core with two.
    pub(crate) thread: Option<Thread>,
    /// Its state.
    pub(crate) state: CpuState,
    /// Its clock in kHz, whenever the machine has clock information (live, or at the end).
    pub(crate) clock_khz: Option<u64>,
    /// Its core's temperature in millidegrees, and the unit, in the small form with
    /// "Temperature" shown: the form has no core headers.
    pub(crate) temperature: Option<(i64, format::TemperatureUnit)>,
    /// Its load in percent, when "Load" is chosen.
    pub(crate) load: Option<u32>,
    /// Its self-tests in this step, for a CPU that ran them (never in the Memory test).
    pub(crate) self_tests: Option<u64>,
    /// How long ago its last self-test was, while live for a running CPU.
    pub(crate) last: Option<Duration>,
}

/// A cell's tooltip and accessible label: "CPU 0 · Core 0, first thread · Running · 2.81 GHz · 56
/// self-tests · last 1 s ago".
pub(crate) fn cell_tooltip(tip: &CellTip) -> String {
    let cpu = tip.cpu.to_string();
    let core = format::cores(&[tip.core]);
    let mut parts = vec![match tip.thread {
        None => gettext_f("CPU {cpu} · {core}", &[("cpu", &cpu), ("core", &core)]),
        Some(Thread::First) => gettext_f(
            "CPU {cpu} · {core}, first thread",
            &[("cpu", &cpu), ("core", &core)],
        ),
        Some(Thread::Second) => gettext_f(
            "CPU {cpu} · {core}, second thread",
            &[("cpu", &cpu), ("core", &core)],
        ),
    }];
    parts.extend(state(tip.state));
    if let Some(khz) = tip.clock_khz {
        parts.push(gettext_f("{value} GHz", &[("value", &ghz(khz))]));
    }
    if let Some((millidegrees, unit)) = tip.temperature {
        parts.push(super::temperature(millidegrees, unit));
    }
    if let Some(load) = tip.load {
        parts.push(gettext_f("load {load}", &[("load", &self::load(load))]));
    }
    if let Some(count) = tip.self_tests {
        parts.push(self_tests(count));
    }
    if let Some(last) = tip.last {
        parts.push(gettext_f(
            "last {s} s ago",
            &[("s", &last.as_secs().to_string())],
        ));
    }
    parts.join(&gettextrs::pgettext("joins the parts of a tooltip", " · "))
}

/// "56 self-tests", "1 self-test".
pub(crate) fn self_tests(count: u64) -> String {
    ngettext_f(
        "{n} self-test",
        "{n} self-tests",
        count,
        &[("n", &format::integer(count))],
    )
}

/// A load: "100 %", with a space (ui.md 1604).
pub(crate) fn load(percent: u32) -> String {
    gettext_f(
        // Translators: a load in percent, as in "100 %".
        "{value} %",
        &[("value", &percent.to_string())],
    )
}

/// The value a cell shows for the clock: "4.31".
pub(crate) fn clock_value(khz: u64) -> String {
    ghz(khz)
}

/// The value a cell shows for the self-tests: the count alone.
pub(crate) fn self_tests_value(count: u64) -> String {
    format::integer(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_caption_and_switch() {
        // ui.md 1769 to 1786.
        assert_eq!(heading(false), "Logical CPUs");
        assert_eq!(heading(true), "Processor");
        assert_eq!(
            caption(32, 16, 1, Some(Value::Clock), false),
            "32 logical CPUs on 16 cores · clock in GHz"
        );
        assert_eq!(
            caption(128, 64, 2, Some(Value::Clock), false),
            "128 logical CPUs on 64 cores in 2 packages · clock in GHz"
        );
        assert_eq!(
            caption(20, 14, 1, Some(Value::Temperature), false),
            "20 logical CPUs on 14 cores · temperature per core"
        );
        assert_eq!(
            caption(32, 16, 1, Some(Value::Clock), true),
            "32 logical CPUs on 16 cores · clock in GHz, at the end"
        );
        assert_eq!(
            caption(2, 2, 1, Some(Value::SelfTests), false),
            "2 logical CPUs on 2 cores · self-tests completed"
        );
        assert_eq!(
            caption(2, 2, 1, Some(Value::Load), false),
            "2 logical CPUs on 2 cores · utilisation"
        );
        assert_eq!(caption(1, 1, 1, None, false), "1 logical CPU on 1 core");
        let words: Vec<String> = [
            Value::Clock,
            Value::Temperature,
            Value::SelfTests,
            Value::Load,
        ]
        .into_iter()
        .map(value)
        .collect();
        assert_eq!(words, ["Clock", "Temperature", "Self-Tests", "Load"]);
        assert_eq!(
            no_temperature_per_core(),
            "No temperature per core on this processor"
        );
    }

    #[test]
    fn states_legend_and_note() {
        // ui.md 1838 to 1875.
        let words: Vec<Option<String>> = LEGEND.into_iter().map(state).collect();
        assert_eq!(
            words.into_iter().flatten().collect::<Vec<_>>(),
            [
                "Waiting",
                "Running",
                "Passed",
                "No errors before the stop",
                "Failed",
                "Skipped",
                "Not yet tested",
                "Not part of this test",
                "Not selected",
            ]
        );
        assert_eq!(state(CpuState::Idle), None);
        assert_eq!(
            memory_note(16),
            "The memory test uses 16 threads; its result is not per CPU."
        );
        assert_eq!(
            memory_note(1),
            "The memory test uses 1 thread; its result is not per CPU."
        );
    }

    #[test]
    fn tooltips_and_values() {
        // ui.md 1788 to 1834.
        assert_eq!(rank_glyph(RankMark::Best), "★");
        assert_eq!(rank_glyph(RankMark::Second), "●");
        assert_eq!(
            core_tooltip(
                0,
                Some(CoreKind::Performance),
                Some("45.2 °C"),
                Some((70, None))
            ),
            "Core 0, performance core, 45.2 °C, preference 70"
        );
        assert_eq!(
            core_tooltip(0, None, None, Some((236, Some(RankMark::Best)))),
            "Core 0, preference 236, the best of its cache group"
        );
        assert_eq!(
            core_tooltip(1, None, None, Some((231, Some(RankMark::Second)))),
            "Core 1, preference 231, the second best of its cache group"
        );
        assert_eq!(core_tooltip(3, None, None, None), "Core 3");
        let tip = CellTip {
            cpu: 0,
            core: 0,
            thread: Some(Thread::First),
            state: CpuState::Running,
            clock_khz: Some(2_810_000),
            temperature: None,
            load: None,
            self_tests: Some(56),
            last: Some(Duration::from_secs(1)),
        };
        assert_eq!(
            cell_tooltip(&tip),
            "CPU 0 · Core 0, first thread · Running · 2.81 GHz · 56 self-tests · last 1 s ago"
        );
        let efficiency = CellTip {
            cpu: 12,
            core: 24,
            thread: None,
            clock_khz: Some(2_010_000),
            self_tests: Some(57),
            ..tip
        };
        assert_eq!(
            cell_tooltip(&efficiency),
            "CPU 12 · Core 24 · Running · 2.01 GHz · 57 self-tests · last 1 s ago"
        );
        let memory = CellTip {
            clock_khz: Some(4_310_000),
            self_tests: None,
            last: None,
            ..tip
        };
        assert_eq!(
            cell_tooltip(&memory),
            "CPU 0 · Core 0, first thread · Running · 4.31 GHz"
        );
        let small = CellTip {
            temperature: Some((45_200, format::TemperatureUnit::Celsius)),
            ..memory
        };
        assert_eq!(
            cell_tooltip(&small),
            "CPU 0 · Core 0, first thread · Running · 4.31 GHz · 45.2 °C"
        );
        let idle = CellTip {
            state: CpuState::Idle,
            clock_khz: None,
            load: Some(5),
            self_tests: Some(1),
            last: None,
            ..tip
        };
        assert_eq!(
            cell_tooltip(&idle),
            "CPU 0 · Core 0, first thread · load 5 % · 1 self-test"
        );
        assert_eq!(clock_value(4_310_000), "4.31");
        assert_eq!(load(100), "100 %");
        assert_eq!(self_tests_value(1247), "1,247");
    }
}
