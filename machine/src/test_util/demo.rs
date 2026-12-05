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

//! The demo machines D and E of the interface brief (section 14), which no capture covers: D, a
//! workstation with two packages, and E, a virtual machine that knows almost nothing. Each is a
//! [`Tree`] of the files the readers open, published as a recording under
//! `tests/testdata/built/` by the `built` test.

use std::fmt::Write as _;

use super::Tree;

/// The flags of the workstation's processor, 106 of them (ui.md, "All 106 features"): AVX2, FMA and
/// BMI2, no AVX-512.
const ZEN3_FLAGS: &str = "fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht syscall nx mmxext fxsr_opt pdpe1gb rdtscp lm constant_tsc rep_good nopl nonstop_tsc cpuid extd_apicid aperfmperf rapl pni pclmulqdq monitor ssse3 fma cx16 pcid sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm cmp_legacy svm extapic cr8_legacy abm sse4a misalignsse 3dnowprefetch osvw ibs skinit wdt tce topoext perfctr_core perfctr_nb bpext perfctr_llc mwaitx cpb cat_l3 cdp_l3 invpcid_single hw_pstate ssbd mba ibrs ibpb stibp vmmcall fsgsbase bmi1 avx2 smep bmi2 invpcid cqm rdt_a rdseed adx smap clflushopt clwb sha_ni xsaveopt xsavec xgetbv1 xsaves cqm_llc cqm_occup_llc";

/// The flags of the virtual machine's processor, the 41 of ui.md: no AVX of any kind.
const SSE2_FLAGS: &str = "fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 syscall nx lm rep_good nopl cpuid extd_apicid tsc_known_freq pni cx16 x2apic hypervisor lahf_lm cmp_legacy svm 3dnowprefetch vmmcall arat npt";

/// The packages of the workstation.
const D_PACKAGES: u32 = 2;
/// Its cores in each package.
const D_CORES: u32 = 32;
/// Its cores that share one level 3 cache: four core complexes per package.
const D_CORES_PER_L3: u32 = 8;
/// Its memory channels in each package, one slot each: A to H, of which A, C, E and G are filled.
const D_CHANNELS: u8 = 8;
/// The logical CPUs of the virtual machine.
const E_CPUS: u32 = 2;

/// The kernel both machines run.
const KERNEL: &str = "6.17.0-demo";

/// D, "Workstation, 2 packages (layout case)": 2 packages of 32 cores with 2 threads each (128
/// logical CPUs), two level 3 cache groups per package, 16 memory slots with 8 filled, a package
/// temperature per package (no per-core temperature, no reported limit), one power sensor
/// "Processors", clocks, and no core ranking.
#[must_use]
pub fn workstation() -> Tree {
    let tree = Tree::new();
    let threads = D_PACKAGES * D_CORES;
    let cpus = threads * 2;
    common(&tree, cpus);
    let mut cpuinfo = String::new();
    for cpu in 0..cpus {
        workstation_cpu(&tree, cpu, &mut cpuinfo);
    }
    tree.file("/proc/cpuinfo", cpuinfo).file(
        "/proc/meminfo",
        meminfo(268_435_456, 252_706_816, 8_388_604),
    );
    workstation_sensors(&tree);
    tree.file("/run/udev/data/+dmi:id", workstation_slots());
    dmi(
        &tree,
        &[
            ("sys_vendor", "Supermicro"),
            ("product_name", "AS -2024US-TRT"),
            ("board_vendor", "Supermicro"),
            ("board_name", "H12DSU-iN"),
            ("bios_vendor", "American Megatrends International, LLC."),
            ("bios_version", "2.8"),
            ("bios_date", "01/16/2025"),
            ("chassis_type", "7"),
        ],
    );
    tree.file(
        "/usr/lib/os-release",
        "NAME=\"Fedora Linux\"\nVERSION_ID=43\nPRETTY_NAME=\"Fedora Linux 43 (Workstation Edition)\"\nID=fedora\n",
    );
    tree
}

/// One logical CPU of the workstation: its topology, caches and clock, and its block of
/// `/proc/cpuinfo`.
fn workstation_cpu(tree: &Tree, cpu: u32, cpuinfo: &mut String) {
    let threads = D_PACKAGES * D_CORES;
    let core = cpu % threads;
    let package = core / D_CORES;
    let core_id = core % D_CORES;
    let sibling = if cpu < threads {
        cpu + threads
    } else {
        cpu - threads
    };
    let (first, second) = (cpu.min(sibling), cpu.max(sibling));
    let base = format!("/sys/devices/system/cpu/cpu{cpu}");
    tree.file(&format!("{base}/topology/core_id"), format!("{core_id}\n"))
        .file(
            &format!("{base}/topology/physical_package_id"),
            format!("{package}\n"),
        )
        .file(
            &format!("{base}/topology/thread_siblings_list"),
            format!("{first},{second}\n"),
        );
    let pair = format!("{first},{second}\n");
    let group_first = core - core % D_CORES_PER_L3;
    let group_last = group_first + D_CORES_PER_L3 - 1;
    let l3 = format!(
        "{group_first}-{group_last},{}-{}\n",
        group_first + threads,
        group_last + threads
    );
    cache(tree, &base, 0, 1, "Data", "32K", &pair);
    cache(tree, &base, 1, 1, "Instruction", "32K", &pair);
    cache(tree, &base, 2, 2, "Unified", "512K", &pair);
    cache(tree, &base, 3, 3, "Unified", "32768K", &l3);
    tree.file(&format!("{base}/cpufreq/cpuinfo_max_freq"), "3700000\n")
        .file(&format!("{base}/cpufreq/cpuinfo_min_freq"), "1500000\n")
        .file(&format!("{base}/cpufreq/scaling_cur_freq"), "2800000\n")
        .file(&format!("{base}/cpufreq/scaling_driver"), "acpi-cpufreq\n")
        .file(&format!("{base}/cpufreq/scaling_governor"), "performance\n");
    processor(
        cpuinfo,
        cpu,
        ("AuthenticAMD", 25, 1, 1, "AMD EPYC 7543 32-Core Processor"),
        (Some("2800.000"), Some("0xa0011d5")),
        (package, core_id, D_CORES, D_CORES * 2),
        ZEN3_FLAGS,
    );
}

/// The workstation's sensors and error counters: a package temperature from each package's data
/// fabric, the power meter of the board, its Super I/O chip, and the memory controllers.
fn workstation_sensors(tree: &Tree) {
    for package in 0..D_PACKAGES {
        let device = format!("/sys/devices/pci0000:00/0000:00:{:02x}.3", 0x18 + package);
        let hwmon = format!("{device}/hwmon/hwmon{package}");
        tree.file(&format!("{hwmon}/name"), "k10temp\n")
            .file(&format!("{hwmon}/temp1_label"), "Tctl\n")
            .file(&format!("{hwmon}/temp1_input"), "52000\n")
            .link(
                &format!("/sys/class/hwmon/hwmon{package}"),
                &format!(
                    "../../devices/pci0000:00/0000:00:{:02x}.3/hwmon/hwmon{package}",
                    0x18 + package
                ),
            );
    }
    let meter = "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/ACPI000D:00/hwmon/hwmon2";
    tree.file(&format!("{meter}/name"), "acpi_power_meter\n")
        .file(&format!("{meter}/power1_label"), "Processors\n")
        .file(&format!("{meter}/power1_average"), "118000000\n")
        .link(
            "/sys/class/hwmon/hwmon2",
            "../../devices/LNXSYSTM:00/LNXSYBUS:00/ACPI000D:00/hwmon/hwmon2",
        );
    // The board's Super I/O chip at ISA address 0x290: three fans standing still, two temperatures,
    // no limits.
    let board = "/sys/devices/platform/nct6775.656/hwmon/hwmon3";
    tree.file(&format!("{board}/name"), "nct6779\n");
    for fan in 1..=3 {
        tree.file(
            &format!("{board}/fan{fan}_label"),
            format!("SYS_FAN{fan}\n"),
        )
        .file(&format!("{board}/fan{fan}_input"), "0\n");
    }
    tree.file(&format!("{board}/temp1_label"), "SYSTIN\n")
        .file(&format!("{board}/temp1_input"), "34000\n")
        .file(&format!("{board}/temp2_label"), "CPUTIN\n")
        .file(&format!("{board}/temp2_input"), "38000\n")
        .link(
            "/sys/class/hwmon/hwmon3",
            "../../devices/platform/nct6775.656/hwmon/hwmon3",
        );
    // A memory controller per package that reports errors, none counted.
    for controller in 0..D_PACKAGES {
        let dir = format!("/sys/devices/system/edac/mc/mc{controller}");
        tree.file(&format!("{dir}/mc_name"), "amd64_edac\n")
            .file(&format!("{dir}/ce_count"), "0\n")
            .file(&format!("{dir}/ue_count"), "0\n");
    }
}

/// The udev entry of the workstation's memory: one slot per channel, `P1-DIMMA1` to `P1-DIMMH1` and
/// `P2-DIMMA1` to `P2-DIMMH1`, with A, C, E and G of each processor filled with 32 GiB of DDR4.
fn workstation_slots() -> String {
    let mut udev = String::from(
        "E:MEMORY_ARRAY_LOCATION=System Board Or Motherboard\nE:MEMORY_ARRAY_MAX_CAPACITY=4398046511104\n",
    );
    let slots = D_PACKAGES * u32::from(D_CHANNELS);
    let _ = writeln!(udev, "E:MEMORY_ARRAY_NUM_DEVICES={slots}");
    let mut slot = 0_u32;
    for package in 1..=D_PACKAGES {
        for channel in 0..D_CHANNELS {
            let letter = char::from(b'A' + channel);
            let _ = writeln!(
                udev,
                "E:MEMORY_DEVICE_{slot}_LOCATOR=P{package}-DIMM{letter}1"
            );
            let _ = writeln!(
                udev,
                "E:MEMORY_DEVICE_{slot}_BANK_LOCATOR=P{}_Node0_Channel{letter}_Dimm0",
                package - 1
            );
            if channel % 2 == 0 {
                for (field, value) in [
                    ("PRESENT", "1"),
                    ("SIZE", "34359738368"),
                    ("FORM_FACTOR", "DIMM"),
                    ("TYPE", "DDR4"),
                    ("TYPE_DETAIL", "Synchronous Registered (Buffered)"),
                    ("SPEED_MTS", "3200"),
                    ("CONFIGURED_SPEED_MTS", "3200"),
                    ("MANUFACTURER", "Samsung"),
                    ("MODULE_MANUFACTURER_ID", "Bank 1, Hex 0xCE"),
                    ("PART_NUMBER", "M393A4K40DB3-CWE"),
                    ("RANK", "2"),
                    ("DATA_WIDTH", "64"),
                    ("TOTAL_WIDTH", "72"),
                ] {
                    let _ = writeln!(udev, "E:MEMORY_DEVICE_{slot}_{field}={value}");
                }
            } else {
                let _ = writeln!(udev, "E:MEMORY_DEVICE_{slot}_PRESENT=0");
            }
            slot += 1;
        }
    }
    udev
}

/// E, "Virtual machine (empty case)": 2 logical CPUs with SSE2 only, no sensor of any kind, no
/// clock, no cache, no memory module information.
#[must_use]
pub fn virtual_machine() -> Tree {
    let tree = Tree::new();
    common(&tree, E_CPUS);
    let mut cpuinfo = String::new();
    for cpu in 0..E_CPUS {
        let base = format!("/sys/devices/system/cpu/cpu{cpu}");
        tree.file(&format!("{base}/topology/core_id"), format!("{cpu}\n"))
            .file(&format!("{base}/topology/physical_package_id"), "0\n")
            .file(
                &format!("{base}/topology/thread_siblings_list"),
                format!("{cpu}\n"),
            );
        processor(
            &mut cpuinfo,
            cpu,
            ("AuthenticAMD", 15, 107, 1, "QEMU Virtual CPU version 2.5+"),
            (None, None),
            (0, cpu, E_CPUS, E_CPUS),
            SSE2_FLAGS,
        );
    }
    tree.file("/proc/cpuinfo", cpuinfo)
        .file("/proc/meminfo", meminfo(4_194_304, 3_040_870, 0))
        .dir("/sys/class/hwmon")
        .file("/run/udev/data/+dmi:id", "E:ID_VENDOR=QEMU\n");
    dmi(
        &tree,
        &[
            ("sys_vendor", "QEMU"),
            ("product_name", "Standard PC (Q35 + ICH9, 2009)"),
            ("bios_vendor", "SeaBIOS"),
            ("bios_version", "1.16.3-debian-1.16.3-2"),
            ("bios_date", "04/01/2014"),
            ("chassis_type", "1"),
        ],
    );
    tree.file(
        "/usr/lib/os-release",
        "NAME=\"Ubuntu\"\nVERSION_ID=\"24.04\"\nPRETTY_NAME=\"Ubuntu 24.04.3 LTS\"\nID=ubuntu\n",
    );
    tree
}

/// The files every machine has: the kernel, the CPUs online, the load, the interrupts, the memory
/// pressure and the empty classes of power supplies and power limits.
fn common(tree: &Tree, cpus: u32) {
    let last = cpus - 1;
    tree.file("/proc/sys/kernel/osrelease", format!("{KERNEL}\n"))
        .file(
            "/proc/version",
            format!("Linux version {KERNEL} (demo) #1 SMP PREEMPT_DYNAMIC\n"),
        )
        .file("/sys/devices/system/cpu/online", format!("0-{last}\n"))
        .file("/sys/devices/system/cpu/possible", format!("0-{last}\n"))
        .file(
            "/proc/pressure/memory",
            "some avg10=0.00 avg60=0.00 avg300=0.00 total=0\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
        )
        .dir("/sys/class/power_supply")
        .dir("/sys/class/powercap");
    let mut stat = format!(
        "cpu  {} 0 {} {} 0 0 0 0 0 0\n",
        2000 * cpus,
        500 * cpus,
        8000 * cpus
    );
    let mut interrupts = String::from("    ");
    for cpu in 0..cpus {
        let _ = writeln!(stat, "cpu{cpu} 2000 0 500 8000 0 0 0 0 0 0");
        let _ = write!(interrupts, "       CPU{cpu}");
    }
    interrupts.push_str("\nNMI:");
    for _ in 0..cpus {
        interrupts.push_str("          0");
    }
    interrupts.push_str("   Non-maskable interrupts\n");
    tree.file("/proc/stat", stat)
        .file("/proc/interrupts", interrupts);
}

/// One cache of a CPU.
fn cache(tree: &Tree, base: &str, index: u32, level: u32, kind: &str, size: &str, shared: &str) {
    let dir = format!("{base}/cache/index{index}");
    tree.file(&format!("{dir}/level"), format!("{level}\n"))
        .file(&format!("{dir}/type"), format!("{kind}\n"))
        .file(&format!("{dir}/size"), format!("{size}\n"))
        .file(&format!("{dir}/shared_cpu_list"), shared);
}

/// One processor's block of `/proc/cpuinfo`: its identity (vendor, family, model, stepping,
/// name), its clock in MHz and its microcode if any, and its place (package, core, cores,
/// siblings).
fn processor(
    cpuinfo: &mut String,
    cpu: u32,
    (vendor, family, model, stepping, name): (&str, u32, u32, u32, &str),
    (mhz, microcode): (Option<&str>, Option<&str>),
    (package, core, cores, siblings): (u32, u32, u32, u32),
    flags: &str,
) {
    let _ = writeln!(cpuinfo, "processor\t: {cpu}");
    let _ = writeln!(cpuinfo, "vendor_id\t: {vendor}");
    let _ = writeln!(cpuinfo, "cpu family\t: {family}");
    let _ = writeln!(cpuinfo, "model\t\t: {model}");
    let _ = writeln!(cpuinfo, "model name\t: {name}");
    let _ = writeln!(cpuinfo, "stepping\t: {stepping}");
    if let Some(microcode) = microcode {
        let _ = writeln!(cpuinfo, "microcode\t: {microcode}");
    }
    if let Some(mhz) = mhz {
        let _ = writeln!(cpuinfo, "cpu MHz\t\t: {mhz}");
    }
    let _ = writeln!(cpuinfo, "physical id\t: {package}");
    let _ = writeln!(cpuinfo, "siblings\t: {siblings}");
    let _ = writeln!(cpuinfo, "core id\t\t: {core}");
    let _ = writeln!(cpuinfo, "cpu cores\t: {cores}");
    let _ = writeln!(cpuinfo, "flags\t\t: {flags}");
    cpuinfo.push('\n');
}

/// `/proc/meminfo` with the given total, available and swap, in KiB.
fn meminfo(total: u64, available: u64, swap: u64) -> String {
    format!(
        "MemTotal:       {total} kB\nMemFree:        {available} kB\nMemAvailable:   {available} kB\nBuffers:               0 kB\nCached:                0 kB\nSwapCached:            0 kB\nSwapTotal:      {swap} kB\nSwapFree:       {swap} kB\n"
    )
}

/// The firmware's names, below `/sys/devices/virtual/dmi/id` and its link in `/sys/class/dmi`.
fn dmi(tree: &Tree, names: &[(&str, &str)]) {
    for (name, value) in names {
        tree.file(
            &format!("/sys/devices/virtual/dmi/id/{name}"),
            format!("{value}\n"),
        );
    }
    tree.link("/sys/class/dmi/id", "../../devices/virtual/dmi/id");
}
