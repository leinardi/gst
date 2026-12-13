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

//! The sensor identities of a support report, replaced the same way in every file of it: the
//! driver stays, the device becomes `device-1`, `device-2`… and the channel `temp1`, `fan1`…
//! per device, each by first appearance. A device path holds whatever its firmware named it, a
//! serial number among them, so none reaches the archive; the mapping itself is not included.

use std::collections::BTreeMap;

use machine::{Reading, Snapshot, sensors::SensorId};

/// The identities replaced so far.
#[derive(Debug, Default)]
pub(crate) struct Remap {
    /// Each device, by its path, and what it became.
    devices: BTreeMap<String, String>,
    /// Each channel of a device (its path), and what it became.
    channels: BTreeMap<(String, String), String>,
    /// The channels each kind of each device numbered so far: `(new device, kind)`.
    numbered: BTreeMap<(String, String), u32>,
}

impl Remap {
    /// What the device at `path` becomes: `device-<n>`, by first appearance.
    pub(crate) fn device(&mut self, path: &str) -> String {
        let next = self.devices.len() + 1;
        self.devices
            .entry(path.to_owned())
            .or_insert_with(|| format!("device-{next}"))
            .clone()
    }

    /// What `id` becomes: its driver, its device's replacement, and its channel numbered again
    /// within its kind (`temp`, `fan`, `in`…) on that device, by first appearance.
    pub(crate) fn id(&mut self, id: &SensorId) -> SensorId {
        let device = self.device(&id.device);
        let key = (id.device.clone(), id.channel.clone());
        if let Some(channel) = self.channels.get(&key) {
            return SensorId {
                driver: id.driver.clone(),
                device,
                channel: channel.clone(),
            };
        }
        let kind: String = id
            .channel
            .chars()
            .take_while(char::is_ascii_alphabetic)
            .collect();
        let count = self
            .numbered
            .entry((device.clone(), kind.clone()))
            .or_default();
        *count += 1;
        let channel = format!("{kind}{count}");
        self.channels.insert(key, channel.clone());
        SensorId {
            driver: id.driver.clone(),
            device,
            channel,
        }
    }

    /// Replaces every sensor identity and device path of `snapshot`'s sensors.
    pub(crate) fn snapshot(&mut self, snapshot: &mut Snapshot) {
        let Reading::Value(devices) = &mut snapshot.sensors.devices else {
            return;
        };
        for device in devices {
            if let Reading::Value(path) = &mut device.device {
                *path = self.device(path);
            }
            if let Reading::Value(channels) = &mut device.channels {
                for channel in channels {
                    if let Some(id) = &mut channel.id {
                        *id = self.id(id);
                    }
                }
            }
        }
    }

    /// The text a diagnostic shows for `id` once replaced: `driver/device-<n>/<channel>`.
    pub(crate) fn shown(&mut self, id: &SensorId) -> String {
        let id = self.id(id);
        format!("{}/{}/{}", id.driver, id.device, id.channel)
    }

    /// How many devices were replaced.
    pub(crate) fn devices(&self) -> usize {
        self.devices.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(driver: &str, device: &str, channel: &str) -> SensorId {
        SensorId {
            driver: driver.to_owned(),
            device: device.to_owned(),
            channel: channel.to_owned(),
        }
    }

    #[test]
    fn devices_and_channels_are_numbered_by_first_appearance() {
        let mut remap = Remap::default();
        let first = remap.id(&id("nvme", "pci0000:00/0000:00:01.1/nvme/SN0042", "temp3"));
        assert_eq!(first, id("nvme", "device-1", "temp1"));
        assert_eq!(
            remap.id(&id("k10temp", "pci0000:00/0000:00:18.3", "temp9")),
            id("k10temp", "device-2", "temp1")
        );
        assert_eq!(
            remap.id(&id("nvme", "pci0000:00/0000:00:01.1/nvme/SN0042", "temp1")),
            id("nvme", "device-1", "temp2")
        );
        assert_eq!(
            remap.id(&id("nvme", "pci0000:00/0000:00:01.1/nvme/SN0042", "temp3")),
            first,
            "the same identity again"
        );
        assert_eq!(
            remap.shown(&id("nct6798", "platform/nct6775.656", "fan2")),
            "nct6798/device-3/fan1"
        );
        assert_eq!(remap.devices(), 3);
    }
}
