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

//! The SPD decoder against published images (`tests/spd/`, with their sources in its README) and
//! images built field by field from the JEDEC and XMP 2.0 layouts and the values their vendors
//! document.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::path::Path;

use proptest::prelude::*;

use machine::{
    spd::{
        self, Checked, Crc, Expo, Manufacturer, MemoryType, ModuleType, NamedProfile, Organisation,
        Profile, Spd, UnknownLayout, Xmp, XmpVersion,
    },
    test_util::set_crc,
};

const GIB: u64 = 1 << 30;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/spd")
            .join(name),
    )
    .unwrap()
}

fn decode(image: &[u8]) -> Spd {
    spd::decode(image).unwrap()
}

fn valid<T>(checked: &Checked<T>) -> &T {
    match checked {
        Checked::Valid(value) => value,
        Checked::BadCrc => panic!("bad CRC"),
    }
}

/// A profile as its datasheet gives it: data rate, CL-tRCD-tRP-tRAS, and VDD, VDDQ and VPP.
type Summary = (u32, [u32; 4], [Option<u32>; 3]);

fn summary(profile: &Profile) -> Summary {
    let cycles = profile.cycles;
    let voltages = profile.voltages;
    (
        profile.data_rate_mts,
        [cycles.cl, cycles.trcd, cycles.trp, cycles.tras],
        [voltages.vdd_mv, voltages.vddq_mv, voltages.vpp_mv],
    )
}

fn summaries(profiles: &[NamedProfile]) -> Vec<(u8, Option<&str>, Summary)> {
    profiles
        .iter()
        .map(|named| {
            (
                named.number,
                named.profile_name.as_deref(),
                summary(valid(&named.profile)),
            )
        })
        .collect()
}

fn xmp(spd: &Spd) -> &Xmp {
    valid(spd.xmp.as_ref().expect("an XMP block"))
}

fn expo(spd: &Spd) -> &Expo {
    valid(spd.expo.as_ref().expect("an EXPO block"))
}

#[test]
fn the_team_group_module_decodes_to_its_profile_names() {
    let spd = decode(&fixture("teamgroup-ud5-6000.bin"));
    assert_eq!(spd.memory_type, MemoryType::Ddr5);
    assert_eq!(spd.base_crc, Crc::Valid);
    assert_eq!(spd.module_type, ModuleType::Udimm);
    assert_eq!(
        spd.organisation,
        Some(Organisation {
            ranks: 1,
            device_width: 8,
            bus_width: 64,
            ecc: false,
            size_bytes: Some(16 * GIB),
        })
    );
    // JEP106: Team Group is bank 5, 0xEF; SK hynix bank 1, 0xAD.
    assert_eq!(
        spd.manufacturer,
        Some(Manufacturer {
            bank: 5,
            code: 0xEF
        })
    );
    assert_eq!(
        spd.dram_manufacturer,
        Some(Manufacturer {
            bank: 1,
            code: 0xAD
        })
    );
    assert_eq!(spd.part_number.as_deref(), Some("UD5-6000"));
    let jedec = spd.jedec.unwrap();
    assert_eq!(
        summary(&jedec),
        (4800, [40, 40, 40, 77], [Some(1100), Some(1100), Some(1800)]),
        "DDR5-4800 at CL40, the nominal voltages"
    );
    assert_eq!(jedec.timings.tck_ps, 416);
    assert_eq!(jedec.timings.trfc1_ps, 295_000, "16 Gb dies");
    let xmp = xmp(&spd);
    assert_eq!(xmp.version, XmpVersion::V3);
    let profiles = [
        (6000, [38, 38, 38, 78], [Some(1250), Some(1250), Some(1800)]),
        (5600, [40, 40, 40, 84], [Some(1200), Some(1200), Some(1800)]),
    ];
    assert_eq!(
        summaries(&xmp.profiles),
        [
            (1, Some("TG-6000-38-38-78"), profiles[0]),
            (2, Some("TG-5600-40-40-84"), profiles[1]),
        ]
    );
    assert_eq!(
        summaries(&expo(&spd).profiles),
        [(1, None, profiles[0]), (2, None, profiles[1])]
    );
}

#[test]
fn the_editor_samples_decode_to_their_values() {
    let jedec_only = decode(&fixture("ddr5-5600-jedec.bin"));
    assert_eq!(jedec_only.base_crc, Crc::Valid);
    let jedec = jedec_only.jedec.unwrap();
    assert_eq!(jedec.timings.tck_ps, 357);
    assert_eq!(summary(&jedec).0, 5600);
    assert_eq!(jedec.cycles.cl, 46);
    assert_eq!(jedec_only.part_number.as_deref(), Some("TEST PARTNO"));
    assert_eq!(
        jedec_only.manufacturer, None,
        "bank and code 0 fail the parity"
    );
    assert_eq!(
        jedec_only
            .organisation
            .and_then(|organisation| organisation.size_bytes),
        Some(32 * GIB),
        "two ranks of 16 Gb x8 dies"
    );
    assert_eq!((jedec_only.xmp, jedec_only.expo), (None, None));

    let both = decode(&fixture("ddr5-5600-xmp-expo.bin"));
    let fast = (
        6400,
        [52, 52, 52, 103],
        [Some(1100), Some(1100), Some(1800)],
    );
    assert_eq!(
        summaries(&xmp(&both).profiles),
        [(1, Some("Profile 1"), fast)],
        "profile 2 is enabled but has no clock"
    );
    assert_eq!(summaries(&expo(&both).profiles), [(1, None, fast)]);
}

/// An image built field by field: DDR4 (JESD21-C annex L) with the bytes set at their offsets
/// and the two base CRCs computed.
struct Ddr4(Vec<u8>);

impl Ddr4 {
    fn new() -> Self {
        let mut image = vec![0; 512];
        image[0] = 0x23; // 384 bytes used of 512
        image[1] = 0x11; // revision 1.1
        image[2] = 0x0C; // DDR4
        Self(image)
    }

    fn set(mut self, at: usize, bytes: &[u8]) -> Self {
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
        self
    }

    fn build(mut self) -> Vec<u8> {
        set_crc(&mut self.0, 0..126, 126);
        set_crc(&mut self.0, 128..254, 254);
        self.0
    }
}

/// A Crucial Ballistix BLM16G40C18U4B as its datasheet gives it: 16 GB, one rank of x8 devices,
/// JEDEC DDR4-2666 CL19 at 1.2 V, and one XMP profile, DDR4-4000 18-19-19-39 at 1.35 V.
fn ballistix() -> Ddr4 {
    Ddr4::new()
        .set(3, &[0x02]) // UDIMM
        .set(4, &[0x86]) // 16 Gb per die, 4 bank groups of 4 banks
        .set(11, &[0x03]) // 1.2 V operable and endurant
        .set(12, &[0x01]) // one package rank, x8
        .set(13, &[0x03]) // 64 bits, no ECC
        .set(18, &[0x06]) // tCKmin 6 x 125 ps = 750 ps
        .set(24, &[0x72, 0x72, 0x72]) // tAA, tRCD, tRP 114 x 125 ps = 14.25 ns
        .set(27, &[0x11, 0x00, 0x72]) // tRAS 32 ns, tRC 46.25 ns
        .set(30, &[0xF0, 0x0A]) // tRFC1 350 ns
        .set(41, &[0x00, 0x78]) // tWR 15 ns
        .set(320, &[0x85, 0x9B]) // Crucial: bank 6, 0x9B
        .set(329, b"BLM16G40C18U4B.M8FB1")
        .set(350, &[0x80, 0x2C]) // Micron dies: bank 1, 0x2C
        .set(384, &[0x0C, 0x4A, 0x01, 0x20]) // XMP 2.0, profile 1 enabled
        .set(393, &[0xA3]) // 1.35 V
        .set(396, &[0x04]) // tCKmin 500 ps
        .set(401, &[0x48, 0x4C, 0x4C]) // tAA 9 ns, tRCD and tRP 9.5 ns
        .set(404, &[0x10, 0x9C, 0x00]) // tRAS 19.5 ns, tRC 32 ns
        .set(407, &[0xF0, 0x0A]) // tRFC1 350 ns
}

#[test]
fn a_built_ballistix_decodes_to_its_datasheet() {
    let spd = decode(&ballistix().build());
    assert_eq!(spd.base_crc, Crc::Valid);
    assert_eq!(spd.module_type, ModuleType::Udimm);
    assert_eq!(
        spd.organisation,
        Some(Organisation {
            ranks: 1,
            device_width: 8,
            bus_width: 64,
            ecc: false,
            size_bytes: Some(16 * GIB),
        })
    );
    assert_eq!(
        spd.manufacturer,
        Some(Manufacturer {
            bank: 6,
            code: 0x9B
        })
    );
    assert_eq!(
        spd.dram_manufacturer,
        Some(Manufacturer {
            bank: 1,
            code: 0x2C
        })
    );
    assert_eq!(spd.part_number.as_deref(), Some("BLM16G40C18U4B.M8FB1"));
    let jedec = spd.jedec.unwrap();
    assert_eq!(jedec.timings.tck_ps, 750);
    assert_eq!(
        summary(&jedec),
        (2666, [19, 19, 19, 43], [Some(1200), None, None])
    );
    assert_eq!(jedec.timings.twr_ps, Some(15_000));
    let xmp = xmp(&spd);
    assert_eq!(xmp.version, XmpVersion::V2);
    assert_eq!(
        summaries(&xmp.profiles),
        [(1, None, (4000, [18, 19, 19, 39], [Some(1350), None, None]))]
    );
    assert_eq!(spd.expo, None);
}

#[test]
fn a_second_xmp2_profile_is_read_at_its_own_offsets() {
    // Only profile 2: DDR4-3600 16-19-19-39 at 1.40 V, whose times need negative and positive
    // fine corrections: tCK 5 x 125 - 70 = 555 ps.
    let image = ballistix()
        .set(386, &[0x02])
        .set(440, &[0xA8])
        .set(443, &[0x05])
        .set(448, &[71, 84, 84]) // tAA 8875 ps, tRCD and tRP 10500 ps
        .set(451, &[0x00, 0xAD]) // tRAS 21625 ps
        .set(454, &[0xF0, 0x0A])
        .set(475, &[55, 55, 13, 0xBA]) // fine: tRP, tRCD +55, tAA +13, tCK -70
        .build();
    let spd = decode(&image);
    let profiles = &xmp(&spd).profiles;
    assert_eq!(
        summaries(profiles),
        [(2, None, (3600, [16, 19, 19, 39], [Some(1400), None, None]))]
    );
    assert_eq!(valid(&profiles[0].profile).timings.tck_ps, 555);
}

#[test]
fn a_built_registered_module_decodes_its_ecc_and_ranks() {
    // A Samsung M393A4K40CB2-CVF as its datasheet gives it: 32 GB, two ranks of x4 devices, ECC,
    // DDR4-2933 CL21.
    let image = Ddr4::new()
        .set(3, &[0x01]) // RDIMM
        .set(4, &[0x85]) // 8 Gb per die
        .set(12, &[0x08]) // two package ranks, x4
        .set(13, &[0x0B]) // 64 bits and 8 ECC bits
        .set(18, &[0x06]) // 750 ps, corrected by -68 at byte 125: 682 ps
        .set(24, &[115, 115, 115]) // 14375 ps, corrected by -55: 14320 ps
        .set(27, &[0x11, 0x00, 0x73])
        .set(121, &[0xC9, 0xC9, 0xC9, 0x00, 0xBC])
        .set(320, &[0x80, 0xCE]) // Samsung: bank 1, 0xCE
        .build();
    let spd = decode(&image);
    assert_eq!(spd.module_type, ModuleType::Rdimm);
    assert_eq!(
        spd.organisation,
        Some(Organisation {
            ranks: 2,
            device_width: 4,
            bus_width: 64,
            ecc: true,
            size_bytes: Some(32 * GIB),
        })
    );
    assert_eq!(
        spd.manufacturer,
        Some(Manufacturer {
            bank: 1,
            code: 0xCE
        })
    );
    let jedec = spd.jedec.unwrap();
    assert_eq!(jedec.timings.tck_ps, 682);
    assert_eq!(summary(&jedec).0, 2933);
    assert_eq!(jedec.cycles.cl, 21);
    assert_eq!(spd.xmp, None);
}

#[test]
fn a_bad_profile_crc_takes_out_only_its_block() {
    let image = fixture("teamgroup-ud5-6000.bin");
    let mut profile = image.clone();
    profile[704 + 13] ^= 0x01; // XMP profile 1, tAA
    let spd = decode(&profile);
    let profiles = &xmp(&spd).profiles;
    assert_eq!(profiles[0].profile, Checked::BadCrc);
    assert!(matches!(profiles[1].profile, Checked::Valid(_)));
    assert_eq!(expo(&spd).profiles.len(), 2);

    let mut header = image.clone();
    header[654] ^= 0x01; // the first profile name
    assert_eq!(decode(&header).xmp, Some(Checked::BadCrc));

    let mut expo_block = image.clone();
    expo_block[842 + 6] ^= 0x01; // EXPO profile 1, tAA
    let spd = decode(&expo_block);
    assert_eq!(spd.expo, Some(Checked::BadCrc));
    assert_eq!(xmp(&spd).profiles.len(), 2);
}

#[test]
fn a_bad_base_crc_is_reported_and_identity_refused() {
    for mut image in [fixture("teamgroup-ud5-6000.bin"), ballistix().build()] {
        image[30] ^= 0x01;
        assert_eq!(decode(&image).base_crc, Crc::Invalid);
        assert_eq!(spd::identity(&image), Err(spd::IdentityError::Crc));
    }
}

#[test]
fn a_device_wider_than_its_bus_has_no_size() {
    let mut image = fixture("teamgroup-ud5-6000.bin");
    image[6] = 0x60; // x32 devices
    image[235] = 0x20; // two subchannels of 8 bits
    let organisation = decode(&image).organisation.unwrap();
    assert_eq!(
        (organisation.device_width, organisation.size_bytes),
        (32, None)
    );
}

#[test]
fn an_expo_block_takes_the_place_of_xmp_profile_3() {
    let mut image = fixture("teamgroup-ud5-6000.bin");
    image[643] = 0x07; // profiles 1, 2 and 3 enabled
    set_crc(&mut image, 640..702, 702);
    assert_eq!(xmp(&decode(&image)).profiles.len(), 2);
}

/// Arbitrary bytes in a DDR5 image whose XMP 3.0 and EXPO structures have their magic and valid
/// CRCs, so that every profile path is reached.
fn ddr5_with_valid_blocks() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(any::<u8>(), 1024).prop_map(|mut image| {
        image[2] = 0x12;
        image[640..643].copy_from_slice(&[0x0C, 0x4A, 0x30]);
        image[832..836].copy_from_slice(b"EXPO");
        set_crc(&mut image, 0..510, 510);
        set_crc(&mut image, 640..702, 702);
        set_crc(&mut image, 704..766, 766);
        set_crc(&mut image, 768..830, 830);
        set_crc(&mut image, 832..958, 958);
        image
    })
}

/// Arbitrary bytes in a DDR4 image with the XMP 2.0 magic and version.
fn ddr4_with_xmp() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(any::<u8>(), 512).prop_map(|mut image| {
        image[2] = 0x0C;
        image[17] = 0;
        image[384..388].copy_from_slice(&[0x0C, 0x4A, 0x03, 0x20]);
        set_crc(&mut image, 0..126, 126);
        set_crc(&mut image, 128..254, 254);
        image
    })
}

proptest! {
    #[test]
    fn arbitrary_profiles_never_panic(image in prop_oneof![ddr5_with_valid_blocks(), ddr4_with_xmp()]) {
        let spd = decode(&image);
        prop_assert_eq!(spd.base_crc, Crc::Valid);
        prop_assert!(spd.xmp.is_some());
    }

    #[test]
    fn the_ddr5_blocks_are_reached(image in ddr5_with_valid_blocks()) {
        let spd = decode(&image);
        prop_assert!(matches!(spd.xmp, Some(Checked::Valid(_))));
        prop_assert!(matches!(spd.expo, Some(Checked::Valid(_))));
    }
}

#[test]
fn a_short_or_unknown_image_is_an_unknown_layout() {
    let image = fixture("teamgroup-ud5-6000.bin");
    assert_eq!(spd::decode(&image[..512]), Err(UnknownLayout));
    assert_eq!(spd::decode(&[]), Err(UnknownLayout));
    let mut ddr3 = ballistix().build();
    ddr3[2] = 0x0B;
    assert_eq!(spd::decode(&ddr3), Err(UnknownLayout));
}
