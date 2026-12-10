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

use std::fmt::Write as _;

use super::*;
use crate::demo::Machine;

/// The text of machine A.
const DESKTOP: &str = r"Processor
  AMD Ryzen 9 5950X 16-Core Processor
  AuthenticAMD, Family 25, model 33, stepping 2
  1 package, 16 cores, 32 threads
  Features: SSE2 yes, AVX2 yes, FMA yes, AVX-512 no
  All 140 instruction-set features: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht syscall nx mmxext fxsr_opt pdpe1gb rdtscp lm constant_tsc rep_good nopl xtopology nonstop_tsc cpuid extd_apicid aperfmperf rapl pni pclmulqdq monitor ssse3 fma cx16 sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm cmp_legacy svm extapic cr8_legacy abm sse4a misalignsse 3dnowprefetch osvw ibs skinit wdt tce topoext perfctr_core perfctr_nb bpext perfctr_llc mwaitx cpb cat_l3 cdp_l3 hw_pstate ssbd mba ibrs ibpb stibp vmmcall fsgsbase bmi1 avx2 smep bmi2 erms invpcid cqm rdt_a rdseed adx smap clflushopt clwb sha_ni xsaveopt xsavec xgetbv1 xsaves cqm_llc cqm_occup_llc cqm_mbm_total cqm_mbm_local user_shstk clzero irperf xsaveerptr rdpru wbnoinvd arat npt lbrv svm_lock nrip_save tsc_scale vmcb_clean flushbyasid decodeassists pausefilter pfthreshold avic v_vmsave_vmload vgif v_spec_ctrl umip pku ospke vaes vpclmulqdq rdpid overflow_recov succor smca fsrm debug_swap

Memory
  60.7 GiB total, 26.1 GiB available, swap 16.0 GiB
  DIMM_A1: 16 GiB DDR4 DIMM, 3600 MT/s, Crucial Technology BLM16G40C18U4B.M8FB1
  DIMM_A2: 16 GiB DDR4 DIMM, 3600 MT/s, Crucial Technology BLM16G40C18U4B.M8FB1
  DIMM_B1: 16 GiB DDR4 DIMM, 3600 MT/s, Crucial Technology BLM16G40C18U4B.M8FB1
  DIMM_B2: 16 GiB DDR4 DIMM, 3600 MT/s, Crucial Technology BLM16G40C18U4B.M8FB1

Machine
  ASUS System Product Name
  Board: ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO
  Firmware: American Megatrends Inc. · 5901 · 2025-10-03
  Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic";

/// The text of machine B.
const HYBRID_LAPTOP: &str = r"Processor
  13th Gen Intel(R) Core(TM) i7-13700H
  GenuineIntel, Family 6, model 186, stepping 2
  1 package, 14 cores, 20 threads
  Features: SSE2 yes, AVX2 yes, FMA yes, AVX-512 no
  All 138 instruction-set features: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush dts acpi mmx fxsr sse sse2 ss ht tm pbe syscall nx pdpe1gb rdtscp lm constant_tsc art arch_perfmon pebs bts rep_good nopl xtopology nonstop_tsc cpuid aperfmperf tsc_known_freq pni pclmulqdq dtes64 monitor ds_cpl vmx smx est tm2 ssse3 sdbg fma cx16 xtpr pdcm pcid sse4_1 sse4_2 x2apic movbe popcnt tsc_deadline_timer aes xsave avx f16c rdrand lahf_lm abm 3dnowprefetch cpuid_fault epb ssbd ibrs ibpb stibp ibrs_enhanced tpr_shadow flexpriority ept vpid ept_ad fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid rdseed adx smap clflushopt clwb intel_pt sha_ni xsaveopt xsavec xgetbv1 xsaves split_lock_detect user_shstk avx_vnni dtherm ida arat pln pts hwp hwp_notify hwp_act_window hwp_epp hwp_pkg_req hfi vnmi umip pku ospke waitpkg gfni vaes vpclmulqdq rdpid movdiri movdir64b fsrm md_clear serialize arch_lbr ibt flush_l1d arch_capabilities

Memory
  61.5 GiB total, 59.0 GiB available, swap none
  Controller0-ChannelA-DIMM0: 32 GiB DDR5 SO-DIMM, 4800 MT/s, Samsung M425R4GA3BB0-CQKOL
  Controller1-ChannelA-DIMM0: 32 GiB DDR5 SO-DIMM, 4800 MT/s, Samsung M425R4GA3BB0-CQKOL

Machine
  TUXEDO TUXEDO InfinityBook Pro Gen8 (MK1)
  Board: NB02 PH4PRX1_PH6PRX1
  Firmware: American Megatrends International, LLC. · N.1.10A04 · 2023-07-11
  Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic";

/// The text of machine C.
const OLDER_LAPTOP: &str = r"Processor
  Intel(R) Core(TM) i7-6600U CPU @ 2.60GHz
  GenuineIntel, Family 6, model 78, stepping 3
  1 package, 2 cores, 4 threads
  Features: SSE2 yes, AVX2 yes, FMA yes, AVX-512 no
  All 117 instruction-set features: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush dts acpi mmx fxsr sse sse2 ss ht tm pbe syscall nx pdpe1gb rdtscp lm constant_tsc art arch_perfmon pebs bts rep_good nopl xtopology nonstop_tsc cpuid aperfmperf pni pclmulqdq dtes64 monitor ds_cpl vmx smx est tm2 ssse3 sdbg fma cx16 xtpr pdcm pcid sse4_1 sse4_2 x2apic movbe popcnt tsc_deadline_timer aes xsave avx f16c rdrand lahf_lm abm 3dnowprefetch cpuid_fault epb pti ssbd ibrs ibpb stibp tpr_shadow flexpriority ept vpid ept_ad fsgsbase tsc_adjust bmi1 avx2 smep bmi2 erms invpcid mpx rdseed adx smap clflushopt intel_pt xsaveopt xsavec xgetbv1 xsaves dtherm ida arat pln pts hwp hwp_notify hwp_act_window hwp_epp vnmi md_clear flush_l1d arch_capabilities

Memory
  31.2 GiB total, 28.7 GiB available, swap 2.0 GiB
  DIMM A: 16 GiB DDR4 SO-DIMM, 2133 MT/s, 04CD000080CE F4-2400C16-16GRS
  DIMM B: 16 GiB DDR4 SO-DIMM, 2133 MT/s, 04CD000080CE F4-2400C16-16GRS

Machine
  Dell Inc. Latitude 7480
  Board: Dell Inc. 00F6D3
  Firmware: Dell Inc. · 1.24.1 · 2021-12-15
  Ubuntu 24.04.1 LTS, kernel 6.8.0-52-generic";

/// The text of machine D.
const WORKSTATION: &str = r"Processor
  AMD EPYC 7543 32-Core Processor
  AuthenticAMD, Family 25, model 1, stepping 1
  2 packages, 64 cores, 128 threads
  Features: SSE2 yes, AVX2 yes, FMA yes, AVX-512 no
  All 106 instruction-set features: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht syscall nx mmxext fxsr_opt pdpe1gb rdtscp lm constant_tsc rep_good nopl nonstop_tsc cpuid extd_apicid aperfmperf rapl pni pclmulqdq monitor ssse3 fma cx16 pcid sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm cmp_legacy svm extapic cr8_legacy abm sse4a misalignsse 3dnowprefetch osvw ibs skinit wdt tce topoext perfctr_core perfctr_nb bpext perfctr_llc mwaitx cpb cat_l3 cdp_l3 invpcid_single hw_pstate ssbd mba ibrs ibpb stibp vmmcall fsgsbase bmi1 avx2 smep bmi2 invpcid cqm rdt_a rdseed adx smap clflushopt clwb sha_ni xsaveopt xsavec xgetbv1 xsaves cqm_llc cqm_occup_llc

Memory
  256 GiB total, 241 GiB available, swap 8.0 GiB
  P1-DIMMA1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P1-DIMMB1: empty
  P1-DIMMC1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P1-DIMMD1: empty
  P1-DIMME1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P1-DIMMF1: empty
  P1-DIMMG1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P1-DIMMH1: empty
  P2-DIMMA1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P2-DIMMB1: empty
  P2-DIMMC1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P2-DIMMD1: empty
  P2-DIMME1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P2-DIMMF1: empty
  P2-DIMMG1: 32 GiB DDR4 RDIMM, 3200 MT/s, Samsung M393A4K40DB3-CWE
  P2-DIMMH1: empty

Machine
  Supermicro AS -2024US-TRT
  Board: Supermicro H12DSU-iN
  Firmware: American Megatrends International, LLC. · 2.8 · 2025-01-16
  Fedora Linux 43 (Workstation Edition), kernel 6.17.0-demo";

/// The text of machine E.
const VIRTUAL: &str = r"Processor
  QEMU Virtual CPU version 2.5+
  AuthenticAMD, Family 15, model 107, stepping 1
  1 package, 2 cores, 2 threads
  Features: SSE2 yes, AVX2 no, FMA no, AVX-512 no
  All 41 instruction-set features: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 syscall nx lm rep_good nopl cpuid extd_apicid tsc_known_freq pni cx16 x2apic hypervisor lahf_lm cmp_legacy svm 3dnowprefetch vmmcall arat npt

Memory
  4.0 GiB total, 2.9 GiB available, swap none

Machine
  QEMU Standard PC (Q35 + ICH9, 2009)
  Board: not described
  Firmware: SeaBIOS · 1.16.3-debian-1.16.3-2 · 2014-04-01
  Ubuntu 24.04.3 LTS, kernel 6.17.0-demo";

/// The view of a demo machine.
fn view_with(machine: Machine, settings: &SensorSettings, serials: Serials) -> HardwareView {
    let snapshot = machine.snapshot();
    let map = MapFrame::new(&snapshot);
    hardware_view(&Input {
        snapshot: &snapshot,
        map: &map,
        sensors: None,
        settings,
        unit: TemperatureUnit::Celsius,
        power_saver: false,
        serials,
        version: "1.0.0",
    })
}

fn view_of(machine: Machine) -> HardwareView {
    view_with(machine, &SensorSettings::default(), Serials::Hidden)
}

fn text_of(machine: Machine, serials: Serials) -> String {
    let snapshot = machine.snapshot();
    let map = MapFrame::new(&snapshot);
    text(&snapshot, &map, serials)
}

fn value<'view>(rows: &'view [Row], label: &str) -> &'view Value {
    &rows
        .iter()
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("no row {label}"))
        .value
}

fn modules(view: &HardwareView) -> &[ModuleView] {
    match &view.slots {
        Slots::Described { modules, .. } => modules,
        Slots::None(note) => panic!("no slots: {note}"),
    }
}

/// The values that identify the machine or its parts, as `machine::redact` collects them from a
/// recording: the serials of the modules (the firmware's and the SPD's), of the machine and of the
/// drives, and the machine's UUID.
fn private_values(snapshot: &Snapshot) -> Vec<String> {
    let dmi = &snapshot.system.dmi;
    let mut values: Vec<String> = [
        &dmi.product_serial,
        &dmi.board_serial,
        &dmi.chassis_serial,
        &dmi.product_uuid,
    ]
    .into_iter()
    .filter_map(|reading| reading.value().map(|private| private.expose().clone()))
    .collect();
    values.extend(
        described_slots(snapshot)
            .iter()
            .filter_map(|slot| slot.module.as_ref()?.serial.expose().clone()),
    );
    if let Some(drives) = snapshot.system.drives.value() {
        values.extend(
            drives
                .iter()
                .filter_map(|drive| drive.serial.value().map(|serial| serial.expose().clone())),
        );
    }
    if let Some(images) = snapshot.memory.images.value() {
        for image in images {
            if let Some(identity) = image.identity.value() {
                let serial = identity.serial.expose();
                let upper = serial.iter().fold(String::new(), |mut text, byte| {
                    let _ = write!(text, "{byte:02X}");
                    text
                });
                values.push(upper.to_lowercase());
                values.push(upper);
            }
        }
    }
    values.retain(|value| value.trim().len() >= 4);
    values
}

#[test]
fn the_text_of_each_machine_is_the_documented_one() {
    let specification = include_str!("../../docs/internal/ui.md");
    assert!(
        specification.contains(&format!("```text\n{DESKTOP}\n```")),
        "ui.md's example of the copied text is machine A's"
    );
    for (machine, expected) in [
        (Machine::Desktop, DESKTOP),
        (Machine::HybridLaptop, HYBRID_LAPTOP),
        (Machine::OlderLaptop, OLDER_LAPTOP),
        (Machine::Workstation, WORKSTATION),
        (Machine::Virtual, VIRTUAL),
    ] {
        assert_eq!(text_of(machine, Serials::Hidden), expected, "{machine:?}");
    }
}

#[test]
fn the_text_has_three_sections_and_no_trailing_line_break() {
    for machine in Machine::ALL {
        let text = text_of(machine, Serials::Hidden);
        assert!(!text.ends_with('\n'), "{machine:?}");
        let sections: Vec<&str> = text.split("\n\n").collect();
        assert_eq!(sections.len(), 3, "{machine:?}");
        for (section, title) in sections.iter().zip(["Processor", "Memory", "Machine"]) {
            let mut lines = section.lines();
            assert_eq!(lines.next(), Some(title));
            assert!(
                lines.all(|line| line.starts_with("  ") && !line.starts_with("   ")),
                "{machine:?} {title}"
            );
        }
    }
}

#[test]
fn the_features_line_lists_every_flag_of_the_row() {
    let view = view_of(Machine::Desktop);
    let text = text_of(Machine::Desktop, Serials::Hidden);
    let line = text
        .lines()
        .find(|line| line.starts_with("  All "))
        .expect("a features line");
    assert_eq!(view.instruction_sets.all_title, "All 140 features");
    assert!(line.starts_with("  All 140 instruction-set features: fpu vme de pse tsc"));
    assert!(line.ends_with(&view.instruction_sets.all));
}

#[test]
fn no_private_value_is_in_the_text_while_the_serials_are_hidden() {
    let mut checked = 0;
    for machine in Machine::ALL {
        let snapshot = machine.snapshot();
        let map = MapFrame::new(&snapshot);
        let hidden = text(&snapshot, &map, Serials::Hidden);
        for value in private_values(&snapshot) {
            assert!(!hidden.contains(&value), "{machine:?}: {value}");
            checked += 1;
        }
    }
    assert!(
        checked >= 4,
        "the demo's machines have private values: {checked}"
    );
}

#[test]
fn the_serials_are_in_the_text_and_the_view_only_while_shown() {
    let snapshot = Machine::HybridLaptop.snapshot();
    let serials: Vec<String> = described_slots(&snapshot)
        .iter()
        .filter_map(|slot| slot.module.as_ref()?.serial.expose().clone())
        .collect();
    assert!(!serials.is_empty(), "the demo's modules have serials");
    let shown = text_of(Machine::HybridLaptop, Serials::Shown);
    let view = view_with(
        Machine::HybridLaptop,
        &SensorSettings::default(),
        Serials::Shown,
    );
    for (serial, module) in serials.iter().zip(modules(&view)) {
        assert!(shown.contains(&format!(", serial {serial}")), "{serial}");
        assert_eq!(value(&module.rows, "Serial number").text, *serial);
    }
    for module in modules(&view_of(Machine::HybridLaptop)) {
        assert_eq!(value(&module.rows, "Serial number").text, "Hidden");
    }
}

#[test]
fn the_rows_follow_the_documented_examples() {
    let desktop = view_of(Machine::Desktop);
    assert_eq!(
        value(&desktop.processor, "Configured power limits"),
        &Value::missing(Missing::AmdLimits)
    );
    assert_eq!(
        value(&desktop.processor, "Frequency driver and power mode").text,
        "amd-pstate-epp"
    );
    assert_eq!(
        value(&desktop.machine, "Product").text,
        "System Product Name (a placeholder from the firmware)"
    );
    assert_eq!(
        value(&desktop.machine, "Board").text,
        "ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO"
    );
    assert_eq!(
        value(&desktop.machine, "Versions").text,
        concat!(
            "GST 1.0.0 · Mlucas 21.0.2 (development snapshot 9a4faa9, with GST’s patches) · ",
            "OpenDCDiag (snapshot bb5eb89) · GST memory engine 1.0.0"
        )
    );
    let hybrid = view_of(Machine::HybridLaptop);
    assert_eq!(
        value(&hybrid.processor, "Kinds of cores").text,
        "6 performance cores (2 threads each), 8 efficiency cores"
    );
    assert_eq!(
        value(&hybrid.processor, "Configured power limits").text,
        "Long term 45 W"
    );
    assert_eq!(value(&hybrid.memory, "Swap").text, "None");
    let older = view_of(Machine::OlderLaptop);
    assert_eq!(
        value(&older.processor, "Configured power limits").text,
        "15 W long term, 25 W for the first 32 s"
    );
    let virtual_machine = view_of(Machine::Virtual);
    assert_eq!(
        value(&virtual_machine.processor, "Microcode"),
        &Value::missing(Missing::VirtualNotExposed)
    );
    assert_eq!(
        value(&virtual_machine.processor, "Test variant on this processor").text,
        "SSE2 workers. The diagnostic test needs AVX2."
    );
    assert_eq!(
        value(&virtual_machine.machine, "Board"),
        &Value::missing(Missing::NotDescribed)
    );
    assert_eq!(
        virtual_machine.slots,
        Slots::None("The firmware of this virtual machine describes no memory modules.".to_owned())
    );
}

#[test]
fn the_structure_shows_the_ranks_and_no_state() {
    let view = view_of(Machine::Desktop);
    assert!(view.structure.switch.is_none());
    assert!(view.structure.legend.is_empty());
    assert!(
        view.structure
            .cells
            .values()
            .all(|cell| cell.state == CpuState::Idle && cell.value.is_empty())
    );
    assert!(
        view.structure
            .cores
            .values()
            .all(|core| core.rank.is_some())
    );
    let older = view_of(Machine::OlderLaptop);
    assert!(
        older
            .structure
            .cores
            .values()
            .all(|core| core.rank.is_none())
    );
    assert_eq!(
        older.structure.note.as_deref(),
        Some("Cells are logical CPUs; boxes are cores, grouped by shared cache.")
    );
}

#[test]
fn a_module_temperature_follows_the_name_and_goes_while_its_sensor_is_hidden() {
    let snapshot = Machine::Desktop.snapshot();
    let slot = &described_slots(&snapshot)[0];
    let id = snapshot
        .sensors
        .devices
        .value()
        .into_iter()
        .flatten()
        .filter(|device| {
            device.device.value().is_some_and(|device| {
                slot.spd
                    .value()
                    .is_some_and(|spd| is_module_sensor(device, spd))
            })
        })
        .filter_map(|device| device.channels.value())
        .flatten()
        .find_map(|channel| channel.id.clone())
        .expect("the first module's sensor");
    let mut settings = SensorSettings::default();
    let target = settings
        .target(&snapshot.sensors, &id, "")
        .expect("the sensor is a target");
    settings.rename(&target, "DIMM A1");
    let named = view_with(Machine::Desktop, &settings, Serials::Hidden);
    assert!(
        value(&modules(&named)[0].rows, "Temperature")
            .text
            .ends_with("(sensor DIMM A1, no limit)")
    );
    let _ = settings.hide(&target);
    let hidden = view_with(Machine::Desktop, &settings, Serials::Hidden);
    assert!(
        modules(&hidden)[0]
            .rows
            .iter()
            .all(|row| row.label != "Temperature")
    );
}

#[test]
fn what_a_module_declares_comes_from_its_spd() {
    let view = view_of(Machine::Desktop);
    let Declared::Rows(rows) = &modules(&view)[0].declared else {
        panic!("the desktop's modules expose their SPD");
    };
    assert_eq!(value(rows, "Memory chips").text, "Micron Technology");
    assert_eq!(
        value(rows, "Standard timings, DDR4-2666").text,
        "19-19-19-43 at 1.20 V"
    );
    assert_eq!(
        value(rows, "XMP profile 1").text,
        "DDR4-4000, 18-19-19-39 at 1.35 V"
    );
    let hybrid = view_of(Machine::HybridLaptop);
    assert_eq!(
        modules(&hybrid)[0].declared,
        Declared::NotExposed(
            "Declared by the module (SPD)".to_owned(),
            "Not exposed by the kernel for these modules".to_owned()
        )
    );
}

#[test]
fn slot_names_are_shortened_for_the_tiles() {
    assert_eq!(short_slot_name("Controller0-ChannelA-DIMM0"), "C0 ChA");
    assert_eq!(short_slot_name("ChannelB-DIMM0"), "ChannelB");
    assert_eq!(short_slot_name("DIMM_A1"), "DIMM_A1");
    assert_eq!(short_slot_name("P1-DIMMA1"), "P1-DIMMA1");
}

#[test]
fn the_kernel_release_and_the_firmware_date_are_read() {
    assert_eq!(
        kernel_release("Linux version 6.17.8-arch1-1 (linux@archlinux) (gcc 15) #1 SMP"),
        Some("6.17.8-arch1-1")
    );
    assert_eq!(kernel_release(""), None);
    assert_eq!(iso_date("09/14/2021"), "2021-09-14");
    assert_eq!(iso_date("2021-09-14"), "2021-09-14");
}

#[test]
fn a_jc42_sensor_belongs_to_the_module_at_its_address() {
    let spd = "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0051";
    assert!(is_module_sensor(
        "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0019",
        spd
    ));
    assert!(is_module_sensor(spd, spd));
    assert!(!is_module_sensor(
        "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0018",
        spd
    ));
    assert!(!is_module_sensor(
        "/sys/devices/pci0000:00/0000:00:14.0/i2c-1/0-0019",
        spd
    ));
}

/// Run by hand on a real machine: `cargo test -p gst -- --ignored this_machine`.
#[test]
#[ignore = "reads this machine"]
#[expect(
    clippy::print_stdout,
    reason = "run by hand, it shows the text it checked and how many values"
)]
fn no_private_value_of_this_machine_is_in_its_text() {
    use machine::Root;
    let snapshot = Snapshot::read(&Root::live("/"));
    let map = MapFrame::new(&snapshot);
    let hidden = text(&snapshot, &map, Serials::Hidden);
    let mut values = private_values(&snapshot);
    if let Ok(host) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        values.push(host.trim().to_owned());
    }
    println!("{} private values checked\n{hidden}", values.len());
    for value in values {
        assert!(!hidden.contains(&value), "{value}");
    }
}
