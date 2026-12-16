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

//! The system reader over synthetic trees: the host's distribution in a sandbox, DMI serials that
//! need root, graphics cards and drives.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::collections::BTreeMap;

use machine::{
    Failure, Reading, Reason, Root,
    system::{GraphicsCard, System},
    test_util::Tree,
};

const DMI: &str = "/sys/class/dmi/id";
const GPU: &str = "/sys/devices/pci0000:00/0000:00:03.1/0000:0c:00.0";
const NVME: &str = "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0";
const SATA: &str = "/sys/devices/pci0000:00/0000:00:01.3/ata2/host1/target1:0:0/1:0:0:0";

/// The os-release of the host, Ubuntu, and of the GNOME runtime.
const HOST: &str =
    "NAME=\"Ubuntu\"\nVERSION_ID=\"26.04\"\nID=ubuntu\nPRETTY_NAME=\"Ubuntu 26.04.1 LTS\"\n";
const RUNTIME: &str = "NAME=\"GNOME\"\nID=org.gnome.platform\nVERSION_ID=\"50\"\n";

fn dmi(tree: &Tree) {
    for (field, value) in [
        ("sys_vendor", "ASUS"),
        ("product_name", "System Product Name"),
        ("board_name", "ROG CROSSHAIR VII HERO"),
        ("bios_version", "5901"),
        ("bios_date", "10/03/2025"),
        ("chassis_type", "3"),
        ("product_serial", "MB1234567890XYZ"),
        ("board_serial", "BS1234567890XYZ"),
        ("chassis_serial", "CS1234567890XYZ"),
        ("product_uuid", "03000200-0400-0500-0006-000700080009"),
    ] {
        tree.file(&format!("{DMI}/{field}"), format!("{value}\n"));
    }
}

#[test]
fn in_the_sandbox_the_distribution_is_the_hosts() {
    let tree = Tree::new();
    tree.file(
        "/.flatpak-info",
        "[Application]\nname=com.leinardi.Cautes.Devel\n",
    )
    .file("/run/host/os-release", HOST)
    .file("/etc/os-release", RUNTIME);
    let Reading::Value(os) = System::read(&Root::live(tree.path())).os else {
        panic!("no os-release");
    };
    assert_eq!(os.path, "/run/host/os-release");
    assert_eq!(os.name.as_deref(), Some("Ubuntu"));
    assert_eq!(os.version_id.as_deref(), Some("26.04"));

    let host = Tree::new();
    host.file("/etc/os-release", HOST)
        .file("/run/host/os-release", RUNTIME);
    let Reading::Value(os) = System::read(&Root::live(host.path())).os else {
        panic!("no os-release");
    };
    assert_eq!(os.path, "/etc/os-release");
    assert_eq!(os.pretty_name.as_deref(), Some("Ubuntu 26.04.1 LTS"));
}

#[test]
fn dmi_fields_that_need_root_are_absent_with_that_reason() {
    let tree = Tree::new();
    dmi(&tree);
    let denied: BTreeMap<String, Failure> = [
        "product_serial",
        "board_serial",
        "chassis_serial",
        "product_uuid",
    ]
    .into_iter()
    .map(|field| (format!("{DMI}/{field}"), Failure::Denied))
    .collect();
    let dmi = System::read(&Root::live_with_failures(tree.path(), denied)).dmi;
    assert_eq!(
        dmi.board_name,
        Reading::Value("ROG CROSSHAIR VII HERO".to_owned())
    );
    assert_eq!(dmi.bios_date, Reading::Value("10/03/2025".to_owned()));
    for serial in [
        &dmi.product_serial,
        &dmi.board_serial,
        &dmi.chassis_serial,
        &dmi.product_uuid,
    ] {
        assert!(matches!(serial, Reading::NoValue(Reason::NeedsPrivileges)));
    }
    assert_eq!(
        Reason::NeedsPrivileges.to_string(),
        "needs administrator rights"
    );
    assert_eq!(dmi.product_version, Reading::NoValue(Reason::NoSuchFile));
}

#[test]
fn readable_serials_are_present_but_never_serialised() {
    let tree = Tree::new();
    dmi(&tree);
    let system = System::read(&Root::live(tree.path()));
    assert!(
        matches!(&system.dmi.board_serial, Reading::Value(serial) if serial.expose() == "BS1234567890XYZ")
    );
    let json = serde_json::to_string(&system).unwrap();
    for private in [
        "MB1234567890XYZ",
        "BS1234567890XYZ",
        "CS1234567890XYZ",
        "03000200-0400",
    ] {
        assert!(!json.contains(private), "{private} in {json}");
    }
    assert!(
        json.contains(r#""product_serial":{"value":null}"#),
        "{json}"
    );
}

#[test]
fn graphics_cards_are_the_card_entries_with_their_ids_and_driver() {
    let tree = Tree::new();
    tree.file(&format!("{GPU}/vendor"), "0x1002\n")
        .file(&format!("{GPU}/device"), "0x744c\n")
        .dir("/sys/bus/pci/drivers/amdgpu")
        .link(
            &format!("{GPU}/driver"),
            "../../../../bus/pci/drivers/amdgpu",
        )
        .dir(&format!("{GPU}/drm/card1"))
        .link(&format!("{GPU}/drm/card1/device"), "../../../0000:0c:00.0")
        .link("/sys/class/drm/card1", &format!("../../..{GPU}/drm/card1"))
        .link(
            "/sys/class/drm/card1-DP-1",
            &format!("../../..{GPU}/drm/card1/card1-DP-1"),
        )
        .dir("/sys/class/drm/renderD128")
        // A platform card, as on a Raspberry Pi: no PCI ids.
        .dir("/sys/devices/platform/gpu/drm/card0")
        .dir("/sys/bus/platform/drivers/vc4-drm")
        .link(
            "/sys/devices/platform/gpu/driver",
            "../../../bus/platform/drivers/vc4-drm",
        )
        .link("/sys/devices/platform/gpu/drm/card0/device", "../../../gpu")
        .link(
            "/sys/class/drm/card0",
            "../../devices/platform/gpu/drm/card0",
        );
    let Reading::Value(cards) = System::read(&Root::live(tree.path())).graphics else {
        panic!("no cards");
    };
    assert_eq!(
        cards,
        [
            GraphicsCard {
                card: "card0".to_owned(),
                device: Reading::Value("/sys/devices/platform/gpu".to_owned()),
                vendor_id: Reading::NoValue(Reason::NoSuchFile),
                device_id: Reading::NoValue(Reason::NoSuchFile),
                driver: Reading::Value("vc4-drm".to_owned()),
            },
            GraphicsCard {
                card: "card1".to_owned(),
                device: Reading::Value(GPU.to_owned()),
                vendor_id: Reading::Value(0x1002),
                device_id: Reading::Value(0x744C),
                driver: Reading::Value("amdgpu".to_owned()),
            },
        ]
    );
}

#[test]
fn drives_are_block_devices_on_a_device_without_partitions() {
    let tree = Tree::new();
    let block = |name: &str, device: &str| {
        let path = format!("{device}/block/{name}");
        tree.file(&format!("{path}/size"), "7814037168\n")
            .file(&format!("{path}/removable"), "0\n")
            .file(&format!("{path}/queue/rotational"), "0\n")
            .link(
                &format!("/sys/class/block/{name}"),
                &format!("../../..{path}"),
            );
        path
    };
    let nvme = block("nvme0n1", NVME);
    tree.file(
        &format!("{NVME}/model"),
        "Samsung SSD 990 PRO 4TB                 \n",
    )
    .file(&format!("{NVME}/serial"), "S7DSNJ0X123456A\n")
    .link(&format!("{nvme}/device"), "../../../nvme0");
    tree.file(&format!("{nvme}/nvme0n1p1/partition"), "1\n")
        .file(&format!("{nvme}/nvme0n1p1/size"), "614400\n")
        .link(
            "/sys/class/block/nvme0n1p1",
            &format!("../../..{nvme}/nvme0n1p1"),
        );
    let sata = block("sda", SATA);
    tree.file(&format!("{SATA}/model"), "WDC WD40EFRX-68N\n")
        .file(&format!("{sata}/queue/rotational"), "1\n")
        .link(&format!("{sata}/device"), "../../../1:0:0:0");
    tree.file("/sys/devices/virtual/block/loop0/size", "41440\n")
        .link(
            "/sys/class/block/loop0",
            "../../devices/virtual/block/loop0",
        );
    let Reading::Value(drives) = System::read(&Root::live(tree.path())).drives else {
        panic!("no drives");
    };
    let summary: Vec<_> = drives
        .iter()
        .map(|drive| {
            (
                drive.name.as_str(),
                drive.model.clone(),
                drive.size_bytes,
                drive.rotational,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (
                "nvme0n1",
                Reading::Value("Samsung SSD 990 PRO 4TB".to_owned()),
                Reading::Value(7_814_037_168 * 512),
                Reading::Value(false)
            ),
            (
                "sda",
                Reading::Value("WDC WD40EFRX-68N".to_owned()),
                Reading::Value(7_814_037_168 * 512),
                Reading::Value(true)
            ),
        ]
    );
    assert!(
        matches!(&drives[0].serial, Reading::Value(serial) if serial.expose() == "S7DSNJ0X123456A")
    );
    assert!(matches!(
        drives[1].serial,
        Reading::NoValue(Reason::NoSuchFile)
    ));
    let json = serde_json::to_string(&drives).unwrap();
    assert!(!json.contains("S7DSNJ0X123456A"), "{json}");
}

#[test]
fn the_kernel_is_proc_version() {
    let tree = Tree::new();
    tree.file(
        "/proc/version",
        "Linux version 7.0.0-44-generic (buildd@lcy02) #44-Ubuntu SMP\n",
    );
    assert_eq!(
        System::read(&Root::live(tree.path())).kernel,
        Reading::Value("Linux version 7.0.0-44-generic (buildd@lcy02) #44-Ubuntu SMP".to_owned())
    );
}

#[test]
fn multipath_paths_and_mmc_boot_areas_are_no_drives_and_an_mmc_card_has_its_name() {
    let tree = Tree::new();
    let block = |name: &str, device: &str| {
        let path = format!("{device}/block/{name}");
        tree.file(&format!("{path}/size"), "1000\n")
            .link(
                &format!("{path}/device"),
                &format!("../../../{}", device.rsplit('/').next().unwrap()),
            )
            .link(
                &format!("/sys/class/block/{name}"),
                &format!("../../..{path}"),
            );
        path
    };
    block("nvme0n1", NVME);
    let hidden = block("nvme0c0n1", NVME);
    tree.file(&format!("{hidden}/hidden"), "1\n");
    tree.file(&format!("{NVME}/model"), "Dual Port NVMe\n");
    let mmc = "/sys/devices/platform/emmc2bus/fe340000.mmc/mmc_host/mmc0/mmc0:aaaa";
    tree.file(&format!("{mmc}/name"), "SC64G\n");
    block("mmcblk0", mmc);
    block("mmcblk0boot0", mmc);
    let Reading::Value(drives) = System::read(&Root::live(tree.path())).drives else {
        panic!("no drives");
    };
    let names: Vec<_> = drives
        .iter()
        .map(|drive| (drive.name.as_str(), drive.model.clone()))
        .collect();
    assert_eq!(
        names,
        [
            ("mmcblk0", Reading::Value("SC64G".to_owned())),
            ("nvme0n1", Reading::Value("Dual Port NVMe".to_owned())),
        ]
    );
}

#[test]
fn without_etc_os_release_the_distribution_is_in_usr_lib() {
    let tree = Tree::new();
    tree.file("/usr/lib/os-release", HOST);
    let Reading::Value(os) = System::read(&Root::live(tree.path())).os else {
        panic!("no os-release");
    };
    assert_eq!(os.path, "/usr/lib/os-release");
    assert_eq!(os.id.as_deref(), Some("ubuntu"));

    // In a sandbox /usr/lib/os-release is the runtime's: without the host's file there is none.
    tree.file("/.flatpak-info", "[Application]\n");
    assert_eq!(
        System::read(&Root::live(tree.path())).os,
        Reading::NoValue(Reason::NoSuchFile)
    );
}

/// The NAS trees stand in for the NAS machines of spike 4, which were not captured: their system
/// files are written by hand from the spike's table (the distribution and its version 25.10,
/// kernel 6.12, the boards), and their serials were denied there.
#[test]
fn the_nas_trees_read_truenas_on_kernel_6_12() {
    for (tree, board) in [
        ("nas-ryzen", "B550M Pro4"),
        ("nas-xeon", "C246 mini-ITX board"),
    ] {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/trees")
            .join(tree);
        let denied: BTreeMap<String, Failure> = [
            "product_serial",
            "board_serial",
            "chassis_serial",
            "product_uuid",
        ]
        .into_iter()
        .map(|field| (format!("{DMI}/{field}"), Failure::Denied))
        .collect();
        let system = System::read(&Root::live_with_failures(base, denied));
        let Reading::Value(kernel) = &system.kernel else {
            panic!("{tree}: no kernel");
        };
        assert!(
            kernel.starts_with("Linux version 6.12."),
            "{tree}: {kernel}"
        );
        let Reading::Value(os) = &system.os else {
            panic!("{tree}: no os-release");
        };
        assert_eq!(
            (os.name.as_deref(), os.version_id.as_deref()),
            (Some("TrueNAS"), Some("25.10")),
            "{tree}"
        );
        assert_eq!(
            system.dmi.board_name,
            Reading::Value(board.to_owned()),
            "{tree}"
        );
        assert!(
            matches!(
                system.dmi.product_serial,
                Reading::NoValue(Reason::NeedsPrivileges)
            ),
            "{tree}"
        );
    }
}
