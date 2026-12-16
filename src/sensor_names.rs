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

//! How Cautes names a sensor outside its own row of the Sensors view: an input of the derived power
//! (ui.md, "How an input is named") and a pinned sensor of a run, from the sensors of a snapshot,
//! with the user's names applied when they are drawn (rule 5).

use machine::sensors::{Channel, ChannelKind, SensorId, Sensors};

use crate::{
    sensor_settings::SensorSettings,
    words::{sensors as words, setup::device_title},
};

/// A sensor as a snapshot names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    /// Its identity.
    pub(crate) id: SensorId,
    /// Its kind; none when the snapshot lacks it.
    pub(crate) kind: Option<ChannelKind>,
    /// Its name: the user's, else the driver's label, else its input name.
    pub(crate) name: String,
    /// Whether the name is a label (the driver's or the user's), not the input name.
    pub(crate) labelled: bool,
    /// Its input name: "curr1".
    pub(crate) input: String,
    /// Its device's title: "Motherboard".
    pub(crate) device: String,
}

impl Named {
    /// The sensor `id` of `sensors`; a sensor they lack is named by its identity.
    pub(crate) fn of(sensors: &Sensors, id: &SensorId) -> Self {
        match find(sensors, id) {
            Some((driver, channel)) => Self {
                id: id.clone(),
                kind: Some(channel.kind),
                name: channel.driver_name(),
                labelled: channel.label.value().is_some(),
                input: channel.input_name(),
                device: device_title(driver),
            },
            None => Self {
                id: id.clone(),
                kind: None,
                name: id.channel.clone(),
                labelled: false,
                input: id.channel.clone(),
                device: device_title(&id.driver),
            },
        }
    }

    /// The same with the user's name for it, if any.
    #[must_use]
    pub(crate) fn named(&self, settings: &SensorSettings) -> Self {
        let mut named = self.clone();
        if let Some(name) = settings.name(&self.id) {
            name.clone_into(&mut named.name);
            named.labelled = true;
        }
        named
    }

    /// The sensor as an input of the derived power: "CPU Core Voltage (in0)", or "fan1 of
    /// graphics card" without a label.
    pub(crate) fn input_text(&self) -> String {
        if self.labelled {
            words::labelled_input(&self.name, &self.input)
        } else {
            words::bare_input(&self.input, &self.device.to_lowercase())
        }
    }
}

/// The derived power's inputs, `current` and `voltage`: "CPU VRM Output Current (curr1) × CPU
/// Core Voltage (in0)".
pub(crate) fn pair_text(current: &Named, voltage: &Named) -> String {
    words::inputs(&current.input_text(), &voltage.input_text())
}

/// The channel `id` names in `sensors` (the first, when several share it) and its device's
/// driver.
fn find<'sensors>(
    sensors: &'sensors Sensors,
    id: &SensorId,
) -> Option<(&'sensors str, &'sensors Channel)> {
    sensors.devices.value()?.iter().find_map(|device| {
        let driver = device
            .driver
            .value()
            .map_or(device.hwmon.as_str(), String::as_str);
        device
            .channels
            .value()?
            .iter()
            .find(|channel| channel.id.as_ref() == Some(id))
            .map(|channel| (driver, channel))
    })
}

#[cfg(test)]
mod tests {
    use machine::derived;

    use super::*;

    #[test]
    fn an_input_is_named_by_its_label_or_its_device() {
        let labelled = Named {
            id: derived::sensor_id(),
            kind: Some(ChannelKind::Voltage),
            name: "CPU Core Voltage".to_owned(),
            labelled: true,
            input: "in0".to_owned(),
            device: "Motherboard".to_owned(),
        };
        assert_eq!(labelled.input_text(), "CPU Core Voltage (in0)");
        let bare = Named {
            name: "fan1".to_owned(),
            labelled: false,
            input: "fan1".to_owned(),
            device: "Graphics card".to_owned(),
            ..labelled.clone()
        };
        assert_eq!(bare.input_text(), "fan1 of graphics card");
        assert_eq!(
            pair_text(&labelled, &bare),
            "CPU Core Voltage (in0) × fan1 of graphics card"
        );
    }
}
