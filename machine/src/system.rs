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

//! The system around the processor: the firmware's names for the machine, the distribution, the
//! kernel, the graphics cards and the drives.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    private::Private,
    reading::{Reading, Reason, read_string},
    root::{Bound, Failure, Root},
};

/// What the system is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct System {
    /// The firmware's names for the machine.
    pub dmi: Dmi,
    /// The distribution: the host's, also inside a Flatpak sandbox.
    pub os: Reading<OsRelease>,
    /// The kernel, as `/proc/version` gives it.
    pub kernel: Reading<String>,
    /// The graphics cards.
    pub graphics: Reading<Vec<GraphicsCard>>,
    /// The drives: block devices on a device, without their partitions.
    pub drives: Reading<Vec<Drive>>,
    /// The host name (`/proc/sys/kernel/hostname`); private, never serialised.
    #[serde(skip, default = "crate::reading::not_recorded")]
    pub host_name: Reading<Private<String>>,
}

impl System {
    /// Reads the system through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        Self {
            dmi: Dmi::read(root),
            os: read_os_release(root),
            kernel: read_string(root, "/proc/version"),
            graphics: read_graphics(root),
            drives: read_drives(root),
            host_name: read_string(root, HOST_NAME).map(Private::new),
        }
    }
}

const DMI: &str = "/sys/class/dmi/id";

/// The kernel's host name: the host's, also inside a Flatpak sandbox, which shares its UTS
/// namespace.
const HOST_NAME: &str = "/proc/sys/kernel/hostname";

/// The names the firmware gives the machine (`/sys/class/dmi/id`), as it gives them: fillers such
/// as `To be filled by O.E.M.` included. The serials and the UUID are private, and readable only by
/// root on most systems: without privileges they give [`Reason::NeedsPrivileges`], and with them
/// their value is never serialised, only that there is one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dmi {
    /// The system vendor.
    pub sys_vendor: Reading<String>,
    /// The product name.
    pub product_name: Reading<String>,
    /// The product version.
    pub product_version: Reading<String>,
    /// The product family.
    pub product_family: Reading<String>,
    /// The board vendor.
    pub board_vendor: Reading<String>,
    /// The board name.
    pub board_name: Reading<String>,
    /// The board version.
    pub board_version: Reading<String>,
    /// The BIOS vendor.
    pub bios_vendor: Reading<String>,
    /// The BIOS version.
    pub bios_version: Reading<String>,
    /// The BIOS date, as the firmware writes it (`10/03/2025`).
    pub bios_date: Reading<String>,
    /// The SMBIOS chassis type code (3 desktop, 10 notebook, 17 main server chassis, ...).
    pub chassis_type: Reading<String>,
    /// The product serial; private.
    #[serde(serialize_with = "presence", deserialize_with = "presence_back")]
    pub product_serial: Reading<Private<String>>,
    /// The board serial; private.
    #[serde(serialize_with = "presence", deserialize_with = "presence_back")]
    pub board_serial: Reading<Private<String>>,
    /// The chassis serial; private.
    #[serde(serialize_with = "presence", deserialize_with = "presence_back")]
    pub chassis_serial: Reading<Private<String>>,
    /// The product UUID; private.
    #[serde(serialize_with = "presence", deserialize_with = "presence_back")]
    pub product_uuid: Reading<Private<String>>,
}

impl Dmi {
    fn read(root: &Root) -> Self {
        let name = |field: &str| read_string(root, &format!("{DMI}/{field}"));
        let private = |field: &str| match name(field) {
            Reading::Value(value) => Reading::Value(Private::new(value)),
            Reading::NoValue(reason) => Reading::NoValue(reason),
        };
        Self {
            sys_vendor: name("sys_vendor"),
            product_name: name("product_name"),
            product_version: name("product_version"),
            product_family: name("product_family"),
            board_vendor: name("board_vendor"),
            board_name: name("board_name"),
            board_version: name("board_version"),
            bios_vendor: name("bios_vendor"),
            bios_version: name("bios_version"),
            bios_date: name("bios_date"),
            chassis_type: name("chassis_type"),
            product_serial: private("product_serial"),
            board_serial: private("board_serial"),
            chassis_serial: private("chassis_serial"),
            product_uuid: private("product_uuid"),
        }
    }
}

/// A private reading serialised as whether it has a value: `{"value": null}` or its reason.
fn presence<S: Serializer>(
    reading: &Reading<Private<String>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match reading {
        Reading::Value(_) => Reading::Value(()),
        Reading::NoValue(reason) => Reading::NoValue(*reason),
    }
    .serialize(serializer)
}

/// A private reading read back from its presence: a value, never the one that was read, or the
/// reason it had none.
fn presence_back<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Reading<Private<String>>, D::Error> {
    Ok(match Reading::<()>::deserialize(deserializer)? {
        Reading::Value(()) => Reading::Value(Private::default()),
        Reading::NoValue(reason) => Reading::NoValue(reason),
    })
}

/// The distribution, from `os-release`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OsRelease {
    /// The file it was read from: `/etc/os-release`, else `/usr/lib/os-release`; in a Flatpak
    /// sandbox, where both are the runtime's, the host's `/run/host/os-release`.
    pub path: &'static str,
    /// `NAME`.
    pub name: Option<String>,
    /// `VERSION`.
    pub version: Option<String>,
    /// `ID`.
    pub id: Option<String>,
    /// `VERSION_ID`.
    pub version_id: Option<String>,
    /// `PRETTY_NAME`.
    pub pretty_name: Option<String>,
}

/// Where the distribution keeps `os-release` when `/etc/os-release` is absent (os-release(5)).
const USR_OS_RELEASE: &str = "/usr/lib/os-release";

/// The files [`OsRelease::path`] can name.
const OS_RELEASE_PATHS: [&str; 3] = ["/etc/os-release", USR_OS_RELEASE, "/run/host/os-release"];

/// An [`OsRelease`] as a snapshot serialises it, read back.
#[derive(Deserialize)]
struct OsReleaseRead {
    path: String,
    name: Option<String>,
    version: Option<String>,
    id: Option<String>,
    version_id: Option<String>,
    pretty_name: Option<String>,
}

/// Its path is one of the files a snapshot reads, never another. Written by hand: a derived
/// implementation would borrow the `&'static str` from the input.
impl<'de> Deserialize<'de> for OsRelease {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let read = OsReleaseRead::deserialize(deserializer)?;
        let path = OS_RELEASE_PATHS
            .into_iter()
            .find(|known| *known == read.path)
            .ok_or_else(|| {
                serde::de::Error::custom(format!("not an os-release file: {}", read.path))
            })?;
        Ok(Self {
            path,
            name: read.name,
            version: read.version,
            id: read.id,
            version_id: read.version_id,
            pretty_name: read.pretty_name,
        })
    }
}

fn read_os_release(root: &Root) -> Reading<OsRelease> {
    let path = root.os_release_path();
    let read = |path: &'static str| {
        root.read_text(path, Bound::ATTRIBUTE)
            .map(|text| parse_os_release(path, &text))
    };
    // In a sandbox `/usr/lib/os-release` is the runtime's: only the host's file will do.
    let outcome = match read(path) {
        Err(Failure::Absent) if !root.is_flatpak() => read(USR_OS_RELEASE),
        outcome => outcome,
    };
    outcome.into()
}

/// The fields of an `os-release` file: `KEY=value` lines, the value bare or in single or double
/// quotes, where a backslash escapes the next character.
fn parse_os_release(path: &'static str, text: &str) -> OsRelease {
    let field = |key: &str| {
        text.lines()
            .filter_map(|line| line.trim().split_once('='))
            .rfind(|(name, _)| *name == key)
            .map(|(_, value)| unquote(value.trim()))
            .filter(|value| !value.is_empty())
    };
    OsRelease {
        path,
        name: field("NAME"),
        version: field("VERSION"),
        id: field("ID"),
        version_id: field("VERSION_ID"),
        pretty_name: field("PRETTY_NAME"),
    }
}

fn unquote(value: &str) -> String {
    let inner = ['"', '\''].into_iter().find_map(|quote| {
        value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
    });
    let Some(inner) = inner else {
        return value.to_owned();
    };
    let mut unquoted = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(character) = chars.next() {
        if character == '\\' {
            if let Some(escaped) = chars.next() {
                unquoted.push(escaped);
            }
        } else {
            unquoted.push(character);
        }
    }
    unquoted
}

const DRM: &str = "/sys/class/drm";

/// A graphics card: a DRM `card<n>` and the device behind it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphicsCard {
    /// The card: `card1`.
    pub card: String,
    /// The device below `/sys/devices`.
    pub device: Reading<String>,
    /// The PCI vendor id (`0x1002` for AMD); no value for a card that is not on PCI.
    pub vendor_id: Reading<u16>,
    /// The PCI device id.
    pub device_id: Reading<u16>,
    /// The kernel driver bound to the device: `amdgpu`, `i915`, `nvidia`, `vc4`.
    pub driver: Reading<String>,
}

fn read_graphics(root: &Root) -> Reading<Vec<GraphicsCard>> {
    let names = match root.read_dir(DRM) {
        Ok(names) => names,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let mut cards: Vec<(u32, String)> = names
        .into_iter()
        .filter_map(|name| {
            let index = name.strip_prefix("card")?.parse().ok()?;
            Some((index, name))
        })
        .collect();
    cards.sort_unstable();
    Reading::Value(
        cards
            .into_iter()
            .map(|(_, card)| {
                let device = format!("{DRM}/{card}/device");
                GraphicsCard {
                    device: root.real_path(&device).into(),
                    vendor_id: read_hex_id(root, &format!("{device}/vendor")),
                    device_id: read_hex_id(root, &format!("{device}/device")),
                    driver: read_driver(root, &device),
                    card,
                }
            })
            .collect(),
    )
}

/// A PCI id attribute: `0x` and four hexadecimal digits.
fn read_hex_id(root: &Root, path: &str) -> Reading<u16> {
    match read_string(root, path) {
        Reading::Value(text) => text
            .strip_prefix("0x")
            .and_then(|digits| u16::from_str_radix(digits, 16).ok())
            .map_or(Reading::NoValue(Reason::Malformed), Reading::Value),
        Reading::NoValue(reason) => Reading::NoValue(reason),
    }
}

/// The driver bound to `device`: the last component of its `driver` link.
fn read_driver(root: &Root, device: &str) -> Reading<String> {
    match root.read_link(&format!("{device}/driver")) {
        Ok(target) => target
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .map_or(Reading::NoValue(Reason::Malformed), |name| {
                Reading::Value(name.to_owned())
            }),
        Err(failure) => Reading::NoValue(failure.into()),
    }
}

const BLOCK: &str = "/sys/class/block";

/// A drive: a block device with a device behind it (not a loop, RAM, zram or device-mapper one),
/// and not a partition, a hidden NVMe multipath path or an MMC boot area.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drive {
    /// The block device: `nvme0n1`, `sda`, `mmcblk0`.
    pub name: String,
    /// The model, as the drive reports it (`device/model`, or `device/name` for an MMC card).
    pub model: Reading<String>,
    /// The capacity in bytes.
    pub size_bytes: Reading<u64>,
    /// Whether the kernel takes it for a rotating disk.
    pub rotational: Reading<bool>,
    /// Whether its medium is removable.
    pub removable: Reading<bool>,
    /// The serial, where the kernel exposes it (on NVMe drives); private, never serialised.
    #[serde(skip, default = "crate::reading::not_recorded")]
    pub serial: Reading<Private<String>>,
}

/// The sectors of the `size` attribute are 512 bytes, whatever the drive's own.
const SECTOR: u64 = 512;

fn read_drives(root: &Root) -> Reading<Vec<Drive>> {
    let mut names = match root.read_dir(BLOCK) {
        Ok(names) => names,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    names.sort_unstable();
    Reading::Value(
        names
            .into_iter()
            .filter(|name| is_drive(root, name))
            .map(|name| {
                let block = format!("{BLOCK}/{name}");
                let mut model = read_string(root, &format!("{block}/device/model"));
                if model == Reading::NoValue(Reason::NoSuchFile) {
                    model = read_string(root, &format!("{block}/device/name"));
                }
                Drive {
                    model,
                    size_bytes: match crate::reading::read_attribute::<u64>(
                        root,
                        &format!("{block}/size"),
                    ) {
                        Reading::Value(sectors) => sectors
                            .checked_mul(SECTOR)
                            .map_or(Reading::NoValue(Reason::Implausible), Reading::Value),
                        Reading::NoValue(reason) => Reading::NoValue(reason),
                    },
                    rotational: read_flag(root, &format!("{block}/queue/rotational")),
                    removable: read_flag(root, &format!("{block}/removable")),
                    serial: match read_string(root, &format!("{block}/device/serial")) {
                        Reading::Value(serial) => Reading::Value(Private::new(serial)),
                        Reading::NoValue(reason) => Reading::NoValue(reason),
                    },
                    name,
                }
            })
            .collect(),
    )
}

/// Whether the block device `name` is a drive: it has a device behind it, and it is not a
/// partition, a hidden one (the per-path disks of NVMe multipath, `nvme0c0n1`) or an MMC boot
/// area (`mmcblk0boot0`).
fn is_drive(root: &Root, name: &str) -> bool {
    let block = format!("{BLOCK}/{name}");
    let boot_area = name.starts_with("mmcblk") && name.contains("boot");
    root.exists(&format!("{block}/device"))
        && !root.exists(&format!("{block}/partition"))
        && read_flag(root, &format!("{block}/hidden")) != Reading::Value(true)
        && !boot_area
}

/// A sysfs flag: `0` or `1`.
fn read_flag(root: &Root, path: &str) -> Reading<bool> {
    match read_string(root, path) {
        Reading::Value(text) => match text.as_str() {
            "0" => Reading::Value(false),
            "1" => Reading::Value(true),
            _ => Reading::NoValue(Reason::Malformed),
        },
        Reading::NoValue(reason) => Reading::NoValue(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_values_are_unquoted() {
        let release = parse_os_release(
            "/etc/os-release",
            "# comment\nNAME=\"Ubuntu\"\nVERSION_ID='26.04'\nID=ubuntu\nPRETTY_NAME=\"A \\\"quoted\\\" name\"\nVERSION=\n",
        );
        assert_eq!(release.name.as_deref(), Some("Ubuntu"));
        assert_eq!(release.version_id.as_deref(), Some("26.04"));
        assert_eq!(release.id.as_deref(), Some("ubuntu"));
        assert_eq!(release.pretty_name.as_deref(), Some("A \"quoted\" name"));
        assert_eq!(release.version, None);
    }
}
