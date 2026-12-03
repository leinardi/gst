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

//! Memory of hand-built and synthetic trees: one entry per slot, SPD images assigned only on
//! positive identification, the same assignments after redaction.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeMap, fmt::Write as _, path::Path, path::PathBuf};

use machine::{
    Failure, Reading, Reason, Root,
    memory::{Memory, Slot, SpdImage},
    recording::Recorder,
    spd::{Manufacturer, MemoryType},
    test_util::{Tree, ddr4_image, ddr5_image},
};

fn base(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/trees")
        .join(name)
}

fn slots(memory: &Memory) -> &[Slot] {
    match &memory.slots {
        Reading::Value(slots) => slots,
        Reading::NoValue(reason) => panic!("no slots: {reason}"),
    }
}

fn images(memory: &Memory) -> &[SpdImage] {
    match &memory.images {
        Reading::Value(images) => images,
        Reading::NoValue(reason) => panic!("no images: {reason}"),
    }
}

/// The JEP106 bytes of Crucial (Micron), bank 6, as the SPD stores them.
const CRUCIAL: [u8; 2] = [0x85, 0x9B];
const I2C: &str = "/sys/devices/pci0000:00/0000:00:14.0/i2c-0";

/// A machine with one slot per serial (`None` for an empty slot) and the given DDR4 images.
fn machine(serials: &[Option<&str>], images: &[Vec<u8>]) -> Tree {
    let tree = Tree::new();
    let mut udev = format!("E:MEMORY_ARRAY_NUM_DEVICES={}\n", serials.len());
    for (slot, serial) in serials.iter().enumerate() {
        writeln!(udev, "E:MEMORY_DEVICE_{slot}_LOCATOR=DIMM_{slot}").unwrap();
        match serial {
            Some(serial) => {
                writeln!(udev, "E:MEMORY_DEVICE_{slot}_PRESENT=1").unwrap();
                writeln!(udev, "E:MEMORY_DEVICE_{slot}_SIZE=8589934592").unwrap();
                writeln!(udev, "E:MEMORY_DEVICE_{slot}_SERIAL_NUMBER={serial}").unwrap();
                writeln!(
                    udev,
                    "E:MEMORY_DEVICE_{slot}_MODULE_MANUFACTURER_ID=Bank 6, Hex 0x9B"
                )
                .unwrap();
            }
            None => writeln!(udev, "E:MEMORY_DEVICE_{slot}_PRESENT=0").unwrap(),
        }
    }
    tree.file("/run/udev/data/+dmi:id", udev)
        .dir("/sys/bus/i2c/drivers/ee1004");
    for (index, image) in images.iter().enumerate() {
        let device = format!("0-005{index}");
        tree.file(&format!("{I2C}/{device}/eeprom"), image).link(
            &format!("/sys/bus/i2c/drivers/ee1004/{device}"),
            &format!("../../../../devices/pci0000:00/0000:00:14.0/i2c-0/{device}"),
        );
    }
    tree
}

/// The slot each image is assigned to.
fn assignments(memory: &Memory) -> Vec<Reading<u32>> {
    images(memory).iter().map(|image| image.slot).collect()
}

#[test]
fn one_entry_per_slot_with_empty_slots_marked() {
    let memory = Memory::read(&Root::live(
        machine(&[Some("1A2B3C4D"), None, Some("2B3C4D5E")], &[]).path(),
    ));
    let entries = slots(&memory);
    assert_eq!(entries.len(), 3);
    assert!(
        entries[0].module.is_some() && entries[1].module.is_none() && entries[2].module.is_some()
    );
    assert!(
        entries
            .iter()
            .all(|slot| slot.spd == Reading::NoValue(Reason::NotExposed))
    );
    assert_eq!(
        Reason::NotExposed.to_string(),
        "not exposed for these modules"
    );
}

#[test]
fn absent_spd_files_give_the_reason() {
    let memory = Memory::read(&Root::live(base("intel-hybrid")));
    assert_eq!(slots(&memory).len(), 2);
    assert!(
        slots(&memory)
            .iter()
            .all(|slot| slot.spd == Reading::NoValue(Reason::NotExposed))
    );
    assert_eq!(memory.images, Reading::Value(Vec::new()));
    let Reading::Value(info) = memory.info else {
        panic!("{:?}", memory.info);
    };
    assert_eq!(info.total_bytes, 32_562_044 * 1024);
    let Reading::Value(pressure) = memory.pressure else {
        panic!("{:?}", memory.pressure);
    };
    assert_eq!(pressure.some.avg10_hundredths, 125);
}

#[test]
fn the_desktop_assigns_its_four_images_by_serial() {
    let memory = Memory::read(&Root::live(base("amd-two-ccx")));
    assert_eq!(assignments(&memory), [0, 1, 2, 3].map(Reading::Value));
    let module = slots(&memory)[0].module.as_ref().unwrap();
    assert_eq!(
        module.manufacturer,
        Some(Manufacturer {
            bank: 6,
            code: 0x9B
        })
    );
    assert_eq!(module.part_number.as_deref(), Some("BLM16G40C18U4B.M8FB1"));
    let Reading::Value(identity) = &images(&memory)[0].identity else {
        panic!("no identity");
    };
    assert_eq!(identity.memory_type, MemoryType::Ddr4);
    assert_eq!(
        identity.manufacturer, module.manufacturer,
        "SPD 85 9B and udev Bank 6, Hex 0x9B are one manufacturer"
    );
}

#[test]
fn one_image_for_two_slots_goes_only_where_the_serial_matches() {
    let image = ddr4_image(CRUCIAL, [0x2B, 0x3C, 0x4D, 0x5E], "M471A1K43DB1-CWE");
    let matching = Memory::read(&Root::live(
        machine(
            &[Some("1A2B3C4D"), Some("2B3C4D5E")],
            std::slice::from_ref(&image),
        )
        .path(),
    ));
    assert_eq!(assignments(&matching), [Reading::Value(1)]);
    assert_eq!(
        slots(&matching)[0].spd,
        Reading::NoValue(Reason::NotExposed)
    );
    assert!(matches!(slots(&matching)[1].spd, Reading::Value(_)));

    let unassigned = [Reading::NoValue(Reason::SlotUnknown)];
    let none = Memory::read(&Root::live(
        machine(
            &[Some("1A2B3C4D"), Some("00000001")],
            std::slice::from_ref(&image),
        )
        .path(),
    ));
    assert_eq!(assignments(&none), unassigned, "no slot matches");
    let two = Memory::read(&Root::live(
        machine(
            &[Some("2B3C4D5E"), Some("2B3C4D5E")],
            std::slice::from_ref(&image),
        )
        .path(),
    ));
    assert_eq!(assignments(&two), unassigned, "two slots match");
    for filler in ["Not Specified", "00000000", "SerNum"] {
        let zero_image = ddr4_image(CRUCIAL, [0; 4], "M471A1K43DB1-CWE");
        let filled = Memory::read(&Root::live(machine(&[Some(filler)], &[zero_image]).path()));
        assert_eq!(
            assignments(&filled),
            unassigned,
            "{filler:?}: the only candidate identifies nothing"
        );
    }
    let mut bad_crc = image;
    bad_crc[10] ^= 0xFF;
    let corrupt = Memory::read(&Root::live(machine(&[Some("2B3C4D5E")], &[bad_crc]).path()));
    assert_eq!(
        assignments(&corrupt),
        unassigned,
        "a full image with a matching serial but a bad base CRC"
    );
    assert_eq!(
        images(&corrupt)[0].identity,
        Reading::NoValue(Reason::Malformed)
    );
}

#[test]
fn two_images_matching_one_slot_are_both_unassigned() {
    let serial = [0x2B, 0x3C, 0x4D, 0x5E];
    let images = [
        ddr4_image(CRUCIAL, serial, "A"),
        ddr4_image(CRUCIAL, serial, "B"),
    ];
    let memory = Memory::read(&Root::live(
        machine(&[Some("2B3C4D5E"), Some("Not Specified")], &images).path(),
    ));
    assert_eq!(
        assignments(&memory),
        [Reading::NoValue(Reason::SlotUnknown); 2]
    );
    assert_eq!(slots(&memory)[0].spd, Reading::NoValue(Reason::NotExposed));
}

#[test]
fn a_huge_device_index_gives_at_most_the_slot_bound() {
    let tree = Tree::new();
    tree.file(
        "/run/udev/data/+dmi:id",
        format!(
            "E:MEMORY_DEVICE_{}_SIZE=1\nE:MEMORY_DEVICE_0_SIZE=8589934592\n",
            u32::MAX
        ),
    );
    let memory = Memory::read(&Root::live(tree.path()));
    assert_eq!(slots(&memory).len(), 1);

    let declared = Tree::new();
    declared.file(
        "/run/udev/data/+dmi:id",
        format!("E:MEMORY_ARRAY_NUM_DEVICES={}\n", u32::MAX),
    );
    assert_eq!(
        slots(&Memory::read(&Root::live(declared.path()))).len(),
        256
    );
}

#[test]
fn an_unreadable_driver_directory_hides_only_its_own_images() {
    let tree = machine(&[Some("5E6F7081")], &[]);
    tree.dir("/sys/bus/i2c/drivers/spd5118")
        .file(
            &format!("{I2C}/1-0051/eeprom"),
            ddr5_image(CRUCIAL, [0x5E, 0x6F, 0x70, 0x81], "CT16G56C46S5.M8G1"),
        )
        .link(
            "/sys/bus/i2c/drivers/spd5118/1-0051",
            "../../../../devices/pci0000:00/0000:00:14.0/i2c-0/1-0051",
        );
    let denied = |paths: &[&str]| {
        paths
            .iter()
            .map(|path| ((*path).to_owned(), Failure::Denied))
            .collect::<BTreeMap<_, _>>()
    };
    let one = Memory::read(&Root::live_with_failures(
        tree.path(),
        denied(&["/sys/bus/i2c/drivers/ee1004"]),
    ));
    assert_eq!(assignments(&one), [Reading::Value(0)]);
    let both = Memory::read(&Root::live_with_failures(
        tree.path(),
        denied(&[
            "/sys/bus/i2c/drivers/ee1004",
            "/sys/bus/i2c/drivers/spd5118",
        ]),
    ));
    assert_eq!(both.images, Reading::NoValue(Reason::NeedsPrivileges));
}

#[test]
fn a_ddr5_image_is_identified_too() {
    let tree = machine(&[Some("5E6F7081")], &[]);
    tree.dir("/sys/bus/i2c/drivers/spd5118")
        .file(
            &format!("{I2C}/1-0051/eeprom"),
            ddr5_image(CRUCIAL, [0x5E, 0x6F, 0x70, 0x81], "CT16G56C46S5.M8G1"),
        )
        .link(
            "/sys/bus/i2c/drivers/spd5118/1-0051",
            "../../../../devices/pci0000:00/0000:00:14.0/i2c-0/1-0051",
        );
    let memory = Memory::read(&Root::live(tree.path()));
    assert_eq!(assignments(&memory), [Reading::Value(0)]);
    assert_eq!(images(&memory)[0].driver, "spd5118");
}

#[test]
fn assignments_are_the_same_after_redaction() {
    let images = [
        ddr4_image(CRUCIAL, [0x2B, 0x3C, 0x4D, 0x5E], "A"),
        ddr4_image(CRUCIAL, [0x1A, 0x2B, 0x3C, 0x4D], "B"),
        ddr4_image(CRUCIAL, [0x77, 0x77, 0x77, 0x77], "C"),
    ];
    let tree = machine(
        &[Some("1A2B3C4D"), None, Some("2B3C4D5E"), Some("AB-1234")],
        &images,
    );
    let recorder = Recorder::new(tree.path());
    let before = assignments(&Memory::read(recorder.root()));
    let after = assignments(&Memory::read(&recorder.finish().recording.into_root()));
    assert_eq!(
        before,
        [
            Reading::Value(2),
            Reading::Value(0),
            Reading::NoValue(Reason::SlotUnknown)
        ]
    );
    assert_eq!(after, before);
}
