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

//! The words of the Sensors view (ui.md, "Sensors view").

use std::time::Duration;

use crate::{
    i18n::{gettext_f, ngettext_f},
    words::format,
};

/// The empty state's title.
pub(crate) fn empty_title() -> String {
    gettextrs::gettext("No Sensors on This Machine")
}

/// The empty state's description.
pub(crate) fn empty_description() -> String {
    gettextrs::gettext(
        "The system exposes no temperature, fan, voltage or power sensor here, which is usual in a virtual machine. Tests still run, and still check every result. If this machine should have sensors, a support report helps find out why it shows none.",
    )
}

/// The statistics caption: since the start of Cautes, or since the reset, `ago` ago.
pub(crate) fn statistics(reset: bool, ago: Duration) -> String {
    let ago = format::duration(ago);
    if reset {
        gettext_f(
            "Minimum, average and maximum since you reset them, {duration} ago.",
            &[("duration", &ago)],
        )
    } else {
        gettext_f(
            "Minimum, average and maximum since Cautes started, {duration} ago.",
            &[("duration", &ago)],
        )
    }
}

/// The caption of the hidden sensors, while they are not shown.
pub(crate) fn hidden(count: u64) -> String {
    ngettext_f(
        "{n} sensor is hidden. Show it with the button in the header bar.",
        "{n} sensors are hidden. Show them with the button in the header bar.",
        count,
        &[("n", &count.to_string())],
    )
}

/// A group's caption: "k10temp-pci-00c3 · 3 values".
pub(crate) fn group_caption(chip: &str, values: u64) -> String {
    ngettext_f(
        "{chip} · {n} value",
        "{chip} · {n} values",
        values,
        &[("chip", chip), ("n", &values.to_string())],
    )
}

/// The caption of a group of several devices of one driver: "jc42 · 4 devices · 4 values".
pub(crate) fn devices_caption(driver: &str, devices: u64, values: u64) -> String {
    let devices = ngettext_f(
        "{driver} · {n} device",
        "{driver} · {n} devices",
        devices,
        &[("driver", driver), ("n", &devices.to_string())],
    );
    group_caption(&devices, values)
}

/// A device's title, numbered where several devices share it: "Processor 1".
pub(crate) fn numbered_device(title: &str, number: u32) -> String {
    gettext_f(
        // Translators: a device among several of one title, as in "Processor 1".
        "{device} {n}",
        &[("device", title), ("n", &number.to_string())],
    )
}

/// The group of the derived power.
pub(crate) fn derived_group() -> String {
    gettextrs::gettext("Derived")
}

/// The derived power group's caption.
pub(crate) fn derived_caption() -> String {
    gettextrs::gettext("Set up by you · 1 value")
}

/// The derived power's own name.
pub(crate) fn derived_power() -> String {
    gettextrs::gettext("Derived power")
}

/// The part of a subtitle that names a renamed sensor's original name.
pub(crate) fn renamed_from(original: &str) -> String {
    gettext_f("Renamed from “{name}”", &[("name", original)])
}

/// The part of a subtitle of a sensor the driver gives no label.
pub(crate) fn no_label() -> String {
    gettextrs::gettext("no label from the driver")
}

/// The part of a subtitle of a sensor whose reported limit was discarded.
pub(crate) fn limit_discarded(raw: &str) -> String {
    gettext_f("limit {value} discarded", &[("value", raw)])
}

/// The derived power's inputs: "curr1 × in0".
pub(crate) fn inputs(current: &str, voltage: &str) -> String {
    gettext_f(
        "{current} × {voltage}",
        &[("current", current), ("voltage", voltage)],
    )
}

/// An input of the derived power with a label: "CPU Core Voltage (in0)".
pub(crate) fn labelled_input(name: &str, input: &str) -> String {
    gettext_f("{name} ({input})", &[("name", name), ("input", input)])
}

/// An input of the derived power without a label: "fan1 of graphics card".
pub(crate) fn bare_input(input: &str, device: &str) -> String {
    gettext_f(
        // Translators: a sensor without a label, by its file name and its device's title in lower
        // case, as in "fan1 of graphics card".
        "{input} of {device}",
        &[("input", input), ("device", device)],
    )
}

/// The parts of a subtitle, joined.
pub(crate) fn joined(parts: &[String]) -> String {
    parts.join(" · ")
}

/// A sensor present without a value.
pub(crate) fn no_value_now() -> String {
    gettextrs::gettext("No value right now")
}

/// Its tooltip.
pub(crate) fn no_value_tooltip() -> String {
    gettextrs::gettext("The sensor is present but reports nothing right now")
}

/// A limit's tooltip.
pub(crate) fn limit_tooltip() -> String {
    gettextrs::gettext("Reported by the sensor")
}

/// A sensor without a limit.
pub(crate) fn no_limit() -> String {
    gettextrs::gettext("None")
}

/// Its tooltip.
pub(crate) fn no_limit_tooltip() -> String {
    gettextrs::gettext("The sensor reports no limit")
}

/// A discarded limit.
pub(crate) fn discarded() -> String {
    gettextrs::gettext("Discarded")
}

/// Its tooltip.
pub(crate) fn discarded_tooltip(raw: &str) -> String {
    gettext_f(
        "The sensor reports {value}: discarded as implausible",
        &[("value", raw)],
    )
}

/// The tooltip of a row Cautes cannot tell from another.
pub(crate) fn ambiguous() -> String {
    gettextrs::gettext(
        "Two devices of this driver give this sensor the same name, so Cautes cannot rename, hide or pin it",
    )
}

/// The third line of a row in a narrow window: "Min 43.8 °C · max 44.2 °C · limit 105.0 °C".
pub(crate) fn narrow_line(range: Option<(&str, &str)>, limit: Option<&str>) -> String {
    let range = range.map(|(minimum, maximum)| {
        gettext_f(
            "Min {minimum} · max {maximum}",
            &[("minimum", minimum), ("maximum", maximum)],
        )
    });
    match (range, limit) {
        (Some(range), Some(limit)) => gettext_f(
            "{range} · limit {limit}",
            &[("range", &range), ("limit", limit)],
        ),
        (Some(range), None) => range,
        // The prototype keeps the leading separator.
        (None, Some(limit)) => gettext_f(" · limit {limit}", &[("limit", limit)]),
        (None, None) => String::new(),
    }
}

/// The summary of the fans that read zero.
pub(crate) fn fans_at_zero(count: u64) -> String {
    ngettext_f(
        "{n} fan input reads 0 RPM",
        "{n} fan inputs read 0 RPM",
        count,
        &[("n", &count.to_string())],
    )
}

/// Its caption.
pub(crate) fn fans_at_zero_caption() -> String {
    gettextrs::gettext("Nothing is connected to them, or the fan is stopped.")
}

/// Its button: "Show" while closed, "Hide" while open.
pub(crate) fn fans_button(open: bool) -> String {
    if open {
        gettextrs::gettext("Hide")
    } else {
        gettextrs::gettext("Show")
    }
}

/// The pin's tooltip.
pub(crate) fn pin_tooltip(pinned: bool) -> String {
    if pinned {
        gettextrs::gettext("Unpin")
    } else {
        gettextrs::gettext("Pin: graph it here and in the live view of a test")
    }
}

/// The menu's "Hide" or "Show".
pub(crate) fn hide_item(hidden: bool) -> String {
    if hidden {
        gettextrs::gettext("Show")
    } else {
        gettextrs::gettext("Hide")
    }
}

/// The toast of a hide.
pub(crate) fn hidden_toast(unpinned: bool) -> String {
    if unpinned {
        gettextrs::gettext("Sensor hidden and unpinned")
    } else {
        gettextrs::gettext("Sensor hidden")
    }
}

/// The body of the rename dialog: `original` is the driver's label or the input name.
pub(crate) fn rename_body(original: &str, input: &str, device: &str) -> String {
    gettext_f(
        "The driver calls it “{name}” ({input} of {device}). The new name is used everywhere in Cautes. Leave it empty to restore the driver’s name.",
        &[
            ("name", original),
            ("input", input),
            ("device", &device.to_lowercase()),
        ],
    )
}

/// The body of the rename dialog of the derived power.
pub(crate) fn rename_derived_body(current: &str, voltage: &str) -> String {
    gettext_f(
        "Derived from {current} × {voltage}. The new name is used everywhere in Cautes. Leave it empty to restore “Derived power”.",
        &[("current", current), ("voltage", voltage)],
    )
}

/// The title of a pinned panel: "Water In · Motherboard".
pub(crate) fn panel_title(name: &str, device: &str) -> String {
    gettext_f(
        // Translators: a sensor and its device, as in "Water In · Motherboard".
        "{sensor} · {device}",
        &[("sensor", name), ("device", device)],
    )
}

/// A pinned panel of a sensor without a value now.
pub(crate) fn panel_no_value_now() -> String {
    gettextrs::gettext("This sensor has no value right now")
}

/// A pinned panel without a value in the time shown.
pub(crate) fn panel_no_value() -> String {
    gettextrs::gettext("No value in this time")
}

/// How far back the pinned graph goes (ui.md, "Pinned sensors card"): one setting for every
/// panel, remembered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PinnedRange {
    /// The last five minutes, a point a second.
    #[default]
    FiveMinutes,
    /// The last 30 minutes, a point every ten seconds.
    ThirtyMinutes,
    /// The last hour, a point every ten seconds.
    OneHour,
}

impl PinnedRange {
    /// Every range, in the order of the switch.
    pub(crate) const ALL: [Self; 3] = [Self::FiveMinutes, Self::ThirtyMinutes, Self::OneHour];

    /// The time the graph covers.
    pub(crate) const fn span(self) -> Duration {
        match self {
            Self::FiveMinutes => Duration::from_mins(5),
            Self::ThirtyMinutes => Duration::from_mins(30),
            Self::OneHour => Duration::from_hours(1),
        }
    }

    /// The time a point stands for.
    pub(crate) const fn step(self) -> Duration {
        match self {
            Self::FiveMinutes => Duration::from_secs(1),
            Self::ThirtyMinutes | Self::OneHour => Duration::from_secs(crate::sensor_feed::SPAN),
        }
    }

    /// The minutes between two labels of the time axis; every other label in a narrow window on
    /// the longer ranges.
    pub(crate) const fn tick_minutes(self, narrow: bool) -> u64 {
        let minutes = match self {
            Self::FiveMinutes => return 1,
            Self::ThirtyMinutes => 5,
            Self::OneHour => 10,
        };
        if narrow { minutes * 2 } else { minutes }
    }
}

/// A choice of the pinned graph's switch: "5 Minutes", "30 Minutes", "1 Hour".
pub(crate) fn pinned_range(range: PinnedRange) -> String {
    match range {
        PinnedRange::FiveMinutes => gettextrs::gettext("5 Minutes"),
        PinnedRange::ThirtyMinutes => gettextrs::gettext("30 Minutes"),
        PinnedRange::OneHour => gettextrs::gettext("1 Hour"),
    }
}

/// The labels of the time axis, newest first: "now", "−1 min", "−30 min", "−1 h".
pub(crate) fn axis_label(minutes: u64) -> String {
    if minutes == 0 {
        gettextrs::gettext("now")
    } else if minutes.is_multiple_of(60) {
        gettext_f(
            // Translators: hours before now on the time axis, as in "−1 h".
            "−{hours} h",
            &[("hours", &(minutes / 60).to_string())],
        )
    } else {
        gettext_f(
            // Translators: minutes before now on the time axis, as in "−5 min".
            "−{minutes} min",
            &[("minutes", &minutes.to_string())],
        )
    }
}

/// The readout's title: "Now", or "12 min 05 s ago"; "About 2 min ago" where a point stands for
/// ten seconds.
pub(crate) fn readout_title(ago: Duration, about: bool) -> String {
    if ago.is_zero() {
        gettextrs::gettext("Now")
    } else if about {
        gettext_f(
            // Translators: the time of a point of the pinned graph that stands for ten seconds.
            "About {duration} ago",
            &[("duration", &format::duration(ago))],
        )
    } else {
        gettext_f("{duration} ago", &[("duration", &format::duration(ago))])
    }
}

/// A missing value in the readout.
pub(crate) fn readout_no_value() -> String {
    gettextrs::gettext("No value")
}

/// The readout's value where Cautes was not open.
pub(crate) fn readout_not_recorded() -> String {
    gettextrs::gettext("Not recorded")
}

/// The readout's note where Cautes was not open.
pub(crate) fn readout_not_open() -> String {
    gettextrs::gettext("Cautes was not open")
}

/// The readout's note where a point stands for ten seconds.
pub(crate) fn readout_span() -> String {
    gettext_f(
        "Lowest to highest in these {seconds} s",
        &[("seconds", &crate::sensor_feed::SPAN.to_string())],
    )
}

/// The lowest and the highest value of a point: "36.8 °C to 37.1 °C".
pub(crate) fn readout_range(low: &str, high: &str) -> String {
    gettext_f(
        // Translators: the lowest and the highest value of ten seconds.
        "{low} to {high}",
        &[("low", low), ("high", high)],
    )
}

/// The label of the time before Cautes was open, on the graph.
pub(crate) fn not_recorded_label() -> String {
    gettextrs::gettext("Not recorded: Cautes was not open")
}

/// The caption under the pinned graph: the range, the time not recorded, the points of ten
/// seconds, and where else the pinned sensors appear.
pub(crate) fn pinned_caption(range: PinnedRange, recorded: Duration) -> String {
    let mut sentences = vec![match range {
        PinnedRange::FiveMinutes => gettextrs::gettext("The last 5 minutes."),
        PinnedRange::ThirtyMinutes => gettextrs::gettext("The last 30 minutes."),
        PinnedRange::OneHour => gettextrs::gettext("The last hour."),
    }];
    let missing = range.span().saturating_sub(recorded);
    if !missing.is_zero() {
        let open = format::duration(recorded);
        sentences.push(if recorded < Duration::from_mins(1) {
            gettext_f(
                "Cautes has been open for {open}, so the rest is not recorded: Cautes keeps history only while it is open.",
                &[("open", &open)],
            )
        } else {
            gettext_f(
                "Cautes has been open for {open}, so the first {missing} is not recorded: Cautes keeps history only while it is open.",
                &[("open", &open), ("missing", &format::duration(missing))],
            )
        });
    }
    if range.step() > Duration::from_secs(1) {
        sentences.push(gettext_f(
            "Each point is the average of {seconds} s; the readout gives the lowest and highest.",
            &[("seconds", &crate::sensor_feed::SPAN.to_string())],
        ));
    }
    sentences.push(gettextrs::gettext(
        "Pinned sensors also appear in the live view of a test.",
    ));
    sentences.join(" ")
}

/// The accessible label of the pinned drawing: the range, and how much of it is recorded.
pub(crate) fn pinned_drawing(range: PinnedRange, recorded: Duration) -> String {
    let missing = !range.span().saturating_sub(recorded).is_zero();
    let open = format::duration(recorded);
    match (range, missing) {
        (PinnedRange::FiveMinutes, false) => {
            gettextrs::gettext("Pinned sensors over the last 5 minutes")
        }
        (PinnedRange::ThirtyMinutes, false) => {
            gettextrs::gettext("Pinned sensors over the last 30 minutes")
        }
        (PinnedRange::OneHour, false) => gettextrs::gettext("Pinned sensors over the last hour"),
        (PinnedRange::FiveMinutes, true) => gettext_f(
            "Pinned sensors over the last 5 minutes, recorded for the last {duration}",
            &[("duration", &open)],
        ),
        (PinnedRange::ThirtyMinutes, true) => gettext_f(
            "Pinned sensors over the last 30 minutes, recorded for the last {duration}",
            &[("duration", &open)],
        ),
        (PinnedRange::OneHour, true) => gettext_f(
            "Pinned sensors over the last hour, recorded for the last {duration}",
            &[("duration", &open)],
        ),
    }
}

/// A temperature on a pinned panel's axis: "40°".
pub(crate) fn axis_temperature(degrees: f64) -> String {
    gettext_f("{value}°", &[("value", &format::decimal(degrees, 0))])
}

/// A fan speed on the axis: "3,000 RPM".
pub(crate) fn axis_rpm(rpm: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a scale label from zero to some tens of thousands"
    )]
    let rpm = rpm.round().max(0.0) as u64;
    gettext_f("{value} RPM", &[("value", &format::integer(rpm))])
}

/// A voltage on the axis: "1.39 V".
pub(crate) fn axis_volts(volts: f64) -> String {
    gettext_f("{value} V", &[("value", &format::decimal(volts, 2))])
}

/// A current on the axis: "9 A".
pub(crate) fn axis_amperes(amperes: f64) -> String {
    gettext_f("{value} A", &[("value", &format::decimal(amperes, 0))])
}

/// A power on the axis: "12 W".
pub(crate) fn axis_watts(watts: f64) -> String {
    gettext_f("{value} W", &[("value", &format::decimal(watts, 0))])
}

/// The note under the map.
pub(crate) fn map_note(clocks: bool, core_temperatures: bool) -> String {
    match (clocks, core_temperatures) {
        (false, _) => gettextrs::gettext("This machine exposes no clock information."),
        (true, true) => {
            gettextrs::gettext("Clock of every logical CPU in GHz, temperature per core.")
        }
        (true, false) => gettextrs::gettext("Clock of every logical CPU in GHz."),
    }
}

/// A cell's tooltip: "CPU 64 · Core 0, second thread", and the clock in the small form.
pub(crate) fn cell_tooltip(
    cpu: u32,
    core: u32,
    thread: Option<crate::cpu_map::Thread>,
    clock: Option<&str>,
) -> String {
    let core = match thread {
        None => format::cores(&[core]),
        Some(crate::cpu_map::Thread::First) => {
            gettext_f("{core}, first thread", &[("core", &format::cores(&[core]))])
        }
        Some(crate::cpu_map::Thread::Second) => gettext_f(
            "{core}, second thread",
            &[("core", &format::cores(&[core]))],
        ),
    };
    let tooltip = gettext_f(
        "{cpu} · {core}",
        &[("cpu", &format::cpus(&[cpu])), ("core", &core)],
    );
    match clock {
        Some(clock) => gettext_f(
            "{tooltip} · {clock} GHz",
            &[("tooltip", &tooltip), ("clock", clock)],
        ),
        None => tooltip,
    }
}

/// The label of a fact of the Processor card.
pub(crate) fn fact_label(fact: Fact) -> String {
    match fact {
        Fact::FrequencyDriver => gettextrs::gettext("Frequency driver"),
        Fact::PowerMode => gettextrs::gettext("Power mode"),
        Fact::Battery => gettextrs::gettext("Battery"),
        Fact::Throttling => gettextrs::gettext("Throttling"),
        Fact::MachineChecks => gettextrs::gettext("Machine checks"),
        Fact::MemoryErrors => gettextrs::gettext("Memory errors"),
    }
}

/// A fact of the Processor card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fact {
    /// "Frequency driver".
    FrequencyDriver,
    /// "Power mode", while the power saver is on.
    PowerMode,
    /// "Battery", on a laptop.
    Battery,
    /// "Throttling", where the processor counts it.
    Throttling,
    /// "Machine checks".
    MachineChecks,
    /// "Memory errors".
    MemoryErrors,
}

/// The frequency driver where the machine does not tell it.
pub(crate) fn not_exposed() -> String {
    gettextrs::gettext("Not exposed in this virtual machine")
}

/// The power mode while the power saver is on.
pub(crate) fn power_saver() -> String {
    gettextrs::gettext("Power Saver")
}

/// What a battery is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BatteryState {
    /// "Charging".
    Charging,
    /// "Discharging".
    Discharging,
    /// "Not charging".
    NotCharging,
    /// "Full".
    Full,
    /// A state the battery does not tell.
    Unknown,
}

/// The battery row: "Charging, 84 % · on mains power", "Discharging, 71 %".
pub(crate) fn battery(state: BatteryState, capacity: Option<u8>, mains: bool) -> String {
    let percent = capacity.map(|capacity| capacity.to_string());
    let percent = percent.as_deref().unwrap_or(format::MISSING);
    let text = match state {
        BatteryState::Charging => gettext_f("Charging, {n} %", &[("n", percent)]),
        BatteryState::Discharging => gettext_f("Discharging, {n} %", &[("n", percent)]),
        BatteryState::NotCharging => gettext_f("Not charging, {n} %", &[("n", percent)]),
        BatteryState::Full => gettextrs::gettext("Full"),
        BatteryState::Unknown => gettext_f("{n} %", &[("n", percent)]),
    };
    if mains {
        gettext_f("{state} · on mains power", &[("state", &text)])
    } else {
        text
    }
}

/// The throttling row: "0 events since boot, package and every core".
pub(crate) fn throttling(events: u64) -> String {
    ngettext_f(
        "{n} event since boot, package and every core",
        "{n} events since boot, package and every core",
        events,
        &[("n", &format::integer(events))],
    )
}

/// A count since boot: "0 since boot".
pub(crate) fn since_boot(count: u64) -> String {
    gettext_f("{n} since boot", &[("n", &format::integer(count))])
}

/// Machine checks where they are not counted.
pub(crate) fn machine_checks_not_counted() -> String {
    gettextrs::gettext("Not counted on this machine")
}

/// Memory errors where they are not reported.
pub(crate) fn memory_errors_not_reported() -> String {
    gettextrs::gettext("Not reported by this machine")
}

/// The heading of the row that offers derived power.
pub(crate) fn power_not_measured() -> String {
    gettextrs::gettext("Power: Not Measured")
}

/// Its caption.
pub(crate) fn derived_offer() -> String {
    gettextrs::gettext(
        "This machine has no power sensor. If you know which current and voltage sensors belong to the processor’s regulator, Cautes can show their product.",
    )
}

/// The toast of a reset of the statistics.
pub(crate) fn statistics_reset() -> String {
    gettextrs::gettext("Statistics reset")
}

/// The toast of the derived power set up.
pub(crate) fn derived_set_up() -> String {
    gettextrs::gettext("Derived power set up")
}

/// An item of the Derived Power dialog's lists: "CPU Core Voltage (in0) · 1.387 V".
pub(crate) fn derived_choice(input: &str, value: &str) -> String {
    gettext_f("{input} · {value}", &[("input", input), ("value", value)])
}

/// What the Derived Power dialog shows for a value it lacks.
pub(crate) fn no_value_dash() -> String {
    "—".to_owned()
}

/// "Derived power now": "12.3 W  =  8.9 A × 1.387 V".
pub(crate) fn derived_now(power: &str, current: &str, voltage: &str) -> String {
    gettext_f(
        // Translators: the derived power and the product it comes from; two spaces on each side
        // of the equals sign.
        "{power}  =  {current} × {voltage}",
        &[("power", power), ("current", current), ("voltage", voltage)],
    )
}

/// The toast of the derived power turned off.
pub(crate) fn derived_off() -> String {
    gettextrs::gettext("Derived power turned off")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_captions() {
        assert_eq!(
            statistics(false, Duration::from_secs(725)),
            "Minimum, average and maximum since Cautes started, 12 min 05 s ago."
        );
        assert_eq!(
            statistics(true, Duration::from_mins(2)),
            "Minimum, average and maximum since you reset them, 2 min ago."
        );
        assert_eq!(
            hidden(1),
            "1 sensor is hidden. Show it with the button in the header bar."
        );
        assert_eq!(
            hidden(3),
            "3 sensors are hidden. Show them with the button in the header bar."
        );
        assert_eq!(
            group_caption("asus_wmi_sensors-virtual-0", 32),
            "asus_wmi_sensors-virtual-0 · 32 values"
        );
        assert_eq!(devices_caption("jc42", 4, 4), "jc42 · 4 devices · 4 values");
    }

    #[test]
    fn the_rows() {
        assert_eq!(
            narrow_line(Some(("43.8 °C", "44.2 °C")), Some("105.0 °C")),
            "Min 43.8 °C · max 44.2 °C · limit 105.0 °C"
        );
        assert_eq!(narrow_line(None, Some("105.0 °C")), " · limit 105.0 °C");
        assert_eq!(narrow_line(None, None), "");
        assert_eq!(fans_at_zero(1), "1 fan input reads 0 RPM");
        assert_eq!(fans_at_zero(6), "6 fan inputs read 0 RPM");
        assert_eq!(
            rename_body("Water In", "temp7", "Motherboard"),
            "The driver calls it “Water In” (temp7 of motherboard). The new name is used everywhere in Cautes. Leave it empty to restore the driver’s name."
        );
    }

    #[test]
    fn the_processor_card() {
        assert_eq!(
            battery(BatteryState::Charging, Some(84), true),
            "Charging, 84 % · on mains power"
        );
        assert_eq!(
            battery(BatteryState::Discharging, Some(71), false),
            "Discharging, 71 %"
        );
        assert_eq!(
            battery(BatteryState::Full, Some(100), true),
            "Full · on mains power"
        );
        assert_eq!(throttling(0), "0 events since boot, package and every core");
        assert_eq!(
            cell_tooltip(64, 0, Some(crate::cpu_map::Thread::Second), Some("3.70")),
            "CPU 64 · Core 0, second thread · 3.70 GHz"
        );
    }

    #[test]
    fn the_pinned_card() {
        assert_eq!(axis_label(0), "now");
        assert_eq!(axis_label(3), "−3 min");
        assert_eq!(axis_label(30), "−30 min");
        assert_eq!(axis_label(60), "−1 h");
        assert_eq!(axis_temperature(40.0), "40°");
        assert_eq!(axis_rpm(3000.0), "3,000 RPM");
        assert_eq!(axis_volts(1.39), "1.39 V");
        assert_eq!(axis_amperes(9.0), "9 A");
        assert_eq!(axis_watts(12.0), "12 W");
        assert_eq!(readout_title(Duration::ZERO, false), "Now");
        assert_eq!(
            readout_title(Duration::from_secs(125), false),
            "2 min 05 s ago"
        );
        assert_eq!(
            readout_title(Duration::from_secs(120), true),
            "About 2 min ago"
        );
        assert_eq!(readout_span(), "Lowest to highest in these 10 s");
        assert_eq!(readout_range("36.8 °C", "37.1 °C"), "36.8 °C to 37.1 °C");
        let ranges: Vec<String> = PinnedRange::ALL.into_iter().map(pinned_range).collect();
        assert_eq!(ranges, ["5 Minutes", "30 Minutes", "1 Hour"]);
    }

    #[test]
    fn the_pinned_caption_says_what_is_not_recorded() {
        let hour = Duration::from_hours(1);
        assert_eq!(
            pinned_caption(PinnedRange::FiveMinutes, hour),
            "The last 5 minutes. Pinned sensors also appear in the live view of a test."
        );
        assert_eq!(
            pinned_caption(PinnedRange::OneHour, Duration::from_mins(10)),
            "The last hour. Cautes has been open for 10 min, so the first 50 min is not recorded: Cautes keeps history only while it is open. Each point is the average of 10 s; the readout gives the lowest and highest. Pinned sensors also appear in the live view of a test."
        );
        assert_eq!(
            pinned_caption(PinnedRange::FiveMinutes, Duration::from_secs(30)),
            "The last 5 minutes. Cautes has been open for 30 s, so the rest is not recorded: Cautes keeps history only while it is open. Pinned sensors also appear in the live view of a test."
        );
        assert_eq!(
            pinned_drawing(PinnedRange::ThirtyMinutes, hour),
            "Pinned sensors over the last 30 minutes"
        );
        assert_eq!(
            pinned_drawing(PinnedRange::OneHour, Duration::from_mins(10)),
            "Pinned sensors over the last hour, recorded for the last 10 min"
        );
    }
}
