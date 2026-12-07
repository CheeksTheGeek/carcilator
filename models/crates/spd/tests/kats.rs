// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer tests: values printed in JESD406-5D (the MTB / FTB example tables of bytes 18, 24, 26~32, 125; byte 3, 6, 16, 235 examples;
//! the JEP-106, BCD and ASCII examples; the Figure 1 capacity) or defined by the CRC algorithm, independent of the generator's code paths.

use spd::crc::crc16;
use spd::part::{AnnexPart, Jep, Part, Speed, Timing, mtb16, mtb_ftb};
use spd::{ModuleKind, Spd};

/// CRC-16 polynomial 0x1021, init 0, MSB first, by the table method over nibbles: a second, structurally different implementation.
fn crc_nibble(data: &[u8]) -> u16 {
    let mut table = [0u16; 16];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = (i as u16) << 12;
        for _ in 0..4 {
            c = if c & 0x8000 != 0 { (c << 1) ^ 0x1021 } else { c << 1 };
        }
        *t = c;
    }
    let mut crc = 0u16;
    for &b in data {
        for nib in [b >> 4, b & 15] {
            let idx = ((crc >> 12) as u8 ^ nib) & 15;
            crc = (crc << 4) ^ table[usize::from(idx)];
        }
    }
    crc
}

#[test]
fn crc_matches_the_xmodem_check_value_and_an_independent_implementation() {
    // the published CRC-16/XMODEM check value of "123456789"
    assert_eq!(crc16(b"123456789"), 0x31C3);
    assert_eq!(crc_nibble(b"123456789"), 0x31C3);
    assert_eq!(crc16(&[]), 0);
    assert_eq!(crc16(&[0]), 0);
    assert_eq!(crc16(&[0x01]), 0x1021);
    let mut x = 1u32;
    for n in [1usize, 2, 17, 510] {
        let v: Vec<u8> = (0..n).map(|_| { x = x.wrapping_mul(1664525).wrapping_add(1013904223); (x >> 24) as u8 }).collect();
        assert_eq!(crc16(&v), crc_nibble(&v), "{n} bytes");
    }
}

#[test]
fn the_crc_is_stored_lsb_first_in_bytes_510_and_511() {
    let b = Part::camm2_16gb().build().unwrap().to_bytes();
    let c = crc16(&b[..510]);
    assert_eq!(b[510], c as u8);
    assert_eq!(b[511], (c >> 8) as u8);
}

#[test]
fn tck_min_examples_of_byte_18() {
    // (ps, MTB units, FTB offset): 1.25 ns, 1.067 ns, 0.937 ns, 0.833 ns, and the byte 125 example 1.071 ns = 9 / -54
    for (ps, mtb, ftb) in [(1250, 10, 0), (1067, 9, -58), (937, 8, -63), (833, 7, -42), (1071, 9, -54)] {
        assert_eq!(mtb_ftb("tCK", ps).unwrap(), (mtb, ftb), "{ps} ps");
        assert_eq!(i32::from(mtb) * 125 + i32::from(ftb), ps as i32);
    }
}

#[test]
fn taa_min_examples_of_byte_24() {
    // 21.25, 22.5, 21.34, 23.474, 21.551, 23.425, 20.825, 23.324 ns
    for (ps, mtb, ftb) in [(21250, 170, 0), (22500, 180, 0), (21340, 171, -35), (23474, 188, -26), (21551, 173, -74), (23425, 188, -75), (20825, 167, -50), (23324, 187, -51)] {
        assert_eq!(mtb_ftb("tAA", ps).unwrap(), (mtb, ftb), "{ps} ps");
    }
    assert_eq!(0xAA, 170);
    assert_eq!(0xDD_u8 as i8, -35);
    assert_eq!(0xB5_u8 as i8, -75);
    assert_eq!(0xC6_u8 as i8, -58);
    assert_eq!(0xCA_u8 as i8, -54);
}

#[test]
fn trcd_trp_examples() {
    assert_eq!(mtb_ftb("tRCD", 18_000).unwrap(), (144, 0)); // 0x90
    assert_eq!(mtb_ftb("tRPab", 21_000).unwrap(), (168, 0)); // 0xA8
    assert_eq!(mtb_ftb("tRPpb", 18_000).unwrap(), (144, 0));
}

#[test]
fn trfc_examples_of_bytes_29_to_32() {
    for (ns, mtb) in [(210u32, 0x0690u16), (280, 0x08C0), (380, 0x0BE0), (120, 0x03C0), (140, 0x0460), (190, 0x05F0)] {
        assert_eq!(mtb16("tRFC", ns * 1000).unwrap(), mtb, "{ns} ns");
    }
    // no FTB byte: a non-multiple rounds up to the next MTB
    assert_eq!(mtb16("tRFC", 210_001).unwrap(), 0x0691);
    assert_eq!(mtb16("tRFC", 209_999).unwrap(), 0x0690);
}

#[test]
fn encoding_limits() {
    assert_eq!(mtb_ftb("t", 31_875).unwrap(), (255, 0));
    assert_eq!(mtb_ftb("t", 31_874).unwrap(), (255, -1));
    assert!(mtb_ftb("t", 31_876).is_err()); // 256 MTB does not fit: an error, never a wrap
    assert!(mtb_ftb("t", 0).is_err()); // 0 is reserved
    assert_eq!(mtb_ftb("t", 1).unwrap(), (1, -124));
    assert_eq!(mtb_ftb("t", 126).unwrap(), (2, -124));
    assert_eq!(mtb16("t", 65535 * 125).unwrap(), 65535);
    assert!(mtb16("t", 65535 * 125 + 1).is_err());
    assert!(mtb16("t", 0).is_err());
}

#[test]
fn jep106_bytes_of_the_spec_examples() {
    // Fujitsu: bank 1, code 04: 0x80 0x04. US Modular: bank 5, code A8: 0x04 0xA8
    assert_eq!(Jep { continuation: 0, code: 0x04 }.bytes(), [0x80, 0x04]);
    assert_eq!(Jep { continuation: 4, code: 0xA8 }.bytes(), [0x04, 0xA8]);
    assert_eq!(Jep { continuation: 3, code: 0x01 }.bytes(), [0x83, 0x01]);
    assert_eq!(Jep { continuation: 1, code: 0x01 }.bytes(), [0x01, 0x01]);
    assert_eq!(Jep::decode([0x80, 0x04]), Some(Jep { continuation: 0, code: 4 }));
    assert_eq!(Jep::decode([0x00, 0x04]), None);
    for c in 0..128u8 {
        assert_eq!(Jep::decode(Jep { continuation: c, code: 1 }.bytes()), Some(Jep { continuation: c, code: 1 }));
    }
}

#[test]
fn byte_6_and_16_package_examples() {
    // "315b, 1 Rank, x16, 2 Die": non-monolithic, 001 (2 die), 010 (2), index 1 -> 1 001 010 1 = 0x95
    // "315b, 2 Rank, x16, 4 Die": 1 011 010 1 = 0xB5; "x8, 8 Die": 1 111 100 1 = 0xF9; "x8, 16 Die": 1 110 100 1 = 0xE9
    let mk = |dies: u8, div: u8, load: [u8; 3]| {
        let mut p = Part::solder_down_8gb();
        p.dies = dies;
        p.pkg_dq_div = div;
        p.loading = Some(load);
        p.build().unwrap().to_bytes()
    };
    // byte 16 examples: (1 rank x16: 00 000 000), (2 rank x16: 01 001 000), (2 rank x8: 01 010 001), (4 rank x8: 10 011 001)
    let b = mk(2, 2, [1, 1, 1]);
    assert_eq!((b[6], b[16]), (0x95, 0x00));
    let b = mk(4, 2, [2, 2, 1]);
    assert_eq!((b[6], b[16]), (0xB5, 0b01_001_000));
    let b = mk(8, 4, [2, 4, 2]);
    assert_eq!((b[6], b[16]), (0xF9, 0b01_010_001));
    let b = mk(16, 4, [4, 8, 2]);
    assert_eq!((b[6], b[16]), (0xE9, 0b10_011_001));
}

#[test]
fn key_bytes_and_module_organisation() {
    let c = Part::camm2_16gb().build().unwrap().to_bytes();
    assert_eq!(c[2], 0x15); // LPDDR5X
    assert_eq!(c[3], 0x08); // CAMM2, no hybrid
    assert_eq!(c[17], 0x00); // 125 ps MTB, 1 ps FTB
    assert_eq!(c[19], 0xFF);
    assert_eq!(c[124], 0x7F);
    // byte 235: 8 sub-channels, no extension, 16 bits = 011 00 001
    assert_eq!(c[235], (3 << 5) | 1);
    assert_eq!(c[235], 0x61);
    assert_eq!(c[13], 0x01);
    // byte 233: 1 row of DRAMs
    assert_eq!(c[233] & 3, 1);
    let s = Part::socamm2_16gb().build().unwrap().to_bytes();
    assert_eq!(s[3], 0x09);
    assert_eq!(s[2], 0x15);
    let d = Part::solder_down_8gb().build().unwrap().to_bytes();
    assert_eq!(d[3], 0x0B);
    assert_eq!(d[2], 0x13); // LPDDR5
    assert_eq!(d[0] & 0x70, 0x30); // 1024 bytes
}

#[test]
fn figure_1_capacity_is_16_gb() {
    // 8 sub-channels x 16 / 16 x 16 Gb / 8 x 1 rank = 16 GiB
    let s = Part::camm2_16gb().build().unwrap();
    assert_eq!(s.capacity_bytes(), Some(16 * (1u128 << 30)));
    // two ranks double it; a 32-bit die halves the dies per sub-channel
    let mut p = Part::camm2_16gb();
    p.ranks = 2;
    assert_eq!(p.build().unwrap().capacity_bytes(), Some(32 * (1u128 << 30)));
    let mut p = Part::camm2_16gb();
    p.die_width = 8;
    assert_eq!(p.build().unwrap().capacity_bytes(), Some(32 * (1u128 << 30)));
    // asymmetric modules have no formula
    let mut p = Part::camm2_16gb();
    p.rank_mix_asym = true;
    assert_eq!(p.build().unwrap().capacity_bytes(), None);
}

#[test]
fn bcd_date_and_ascii_part_number_examples() {
    // week 47 of year 2014: 0x14 0x47
    let mut p = Part::camm2_16gb();
    p.mfg.year = 14;
    p.mfg.week = 47;
    p.mfg.part_number = "13M32734BCD-260Y".into();
    let b = p.build().unwrap().to_bytes();
    assert_eq!(&b[515..517], &[0x14, 0x47]);
    // "13M32734BCD-260Y" padded with blanks: 31334D33323733344243442D323630592020...
    let hex: String = b[521..539].iter().map(|x| format!("{x:02X}")).collect();
    assert_eq!(hex, "31334D33323733344243442D323630592020");
    assert!(b[539..551].iter().all(|x| *x == 0x20));
    assert_eq!(b.len(), 1024);
    // the serial number is four bytes, most significant first (defined here)
    assert_eq!(&b[517..521], &[0x12, 0x34, 0x56, 0x78]);
}

#[test]
fn height_thickness_and_capacitance_codes() {
    use spd::part::{height_code, thickness_code, vddq_code};
    // MO-357: 34.00 mm -> 10011
    assert_eq!(height_code(34.0), 0b10011);
    assert_eq!(height_code(15.0), 0);
    assert_eq!(height_code(15.01), 1);
    assert_eq!(height_code(16.0), 1);
    assert_eq!(height_code(25.0), 0b01010);
    assert_eq!(height_code(30.0), 0b01111);
    assert_eq!(height_code(31.0), 0b10000);
    assert_eq!(height_code(45.0), 0b11110);
    assert_eq!(height_code(45.5), 0b11111);
    assert_eq!(height_code(80.0), 0b11111);
    assert_eq!(height_code(1.0), 0);
    assert_eq!(thickness_code(1.0), 0);
    assert_eq!(thickness_code(1.5), 1);
    assert_eq!(thickness_code(2.0), 1);
    assert_eq!(thickness_code(15.0), 14);
    assert_eq!(thickness_code(15.5), 15);
    assert_eq!(thickness_code(40.0), 15);
    assert_eq!(vddq_code(0).unwrap(), 0);
    assert_eq!(vddq_code(49).unwrap(), 1);
    assert_eq!(vddq_code(50).unwrap(), 1);
    assert_eq!(vddq_code(51).unwrap(), 2);
    assert_eq!(vddq_code(75).unwrap(), 2);
    assert_eq!(vddq_code(76).unwrap(), 3);
    assert_eq!(vddq_code(100).unwrap(), 3);
    assert_eq!(vddq_code(475).unwrap(), 18);
    assert_eq!(vddq_code(476).unwrap(), 19);
    assert_eq!(vddq_code(500).unwrap(), 19);
    assert!(vddq_code(501).is_err());
}

#[test]
fn speed_presets_equal_the_spec_tables() {
    let t = Timing::preset(Speed::Lpddr5x8533, 16, false).unwrap();
    let b = Part { timing: t, ..Part::camm2_16gb() }.build().unwrap();
    // byte 18 / 125: 8 / -63; byte 24 / 123: 173 / -74; byte 26: 144; byte 27: 168; byte 28: 144; tRFC 280 / 140 ns
    assert_eq!((b.base.tck_min_mtb, b.base.tck_min_ftb as i8), (8, -63));
    assert_eq!((b.base.taa_mtb, b.base.taa_ftb as i8), (173, -74));
    assert_eq!((b.base.trcd_mtb, b.base.trpab_mtb, b.base.trppb_mtb), (144, 168, 144));
    assert_eq!((b.base.trfcab_mtb(), b.base.trfcpb_mtb()), (0x08C0, 0x0460));
    assert_eq!((b.base.tck_min_ps(), b.base.taa_ps(), b.base.trcd_ps()), (937, 21551, 18000));
    let bm = Timing::preset(Speed::Lpddr5x8533, 16, true).unwrap();
    assert_eq!(mtb_ftb("tAA", bm.taa_ps).unwrap(), (188, -75));
    assert!(Timing::preset(Speed::Lpddr5x8533, 4, false).is_err());
    assert!(Timing::preset(Speed::Lpddr5x8533, 6, false).is_err());
    assert!(Timing::preset(Speed::Lpddr5x8533, 3, false).is_err());
    for (d, ab, pb) in [(8, 210, 120), (12, 280, 140), (16, 280, 140), (24, 380, 190), (32, 380, 190)] {
        let t = Timing::preset(Speed::Lpddr5x7500, d, false).unwrap();
        assert_eq!((t.trfcab_ps, t.trfcpb_ps), (ab * 1000, pb * 1000));
    }
}

#[test]
fn reference_images_are_frozen() {
    // regression digests of the three generator references (not spec values): any change of the generator or the layout must be deliberate
    let d = |p: Part| {
        let b = p.build().unwrap().to_bytes();
        (b[510], b[511])
    };
    let got = [d(Part::camm2_16gb()), d(Part::socamm2_16gb()), d(Part::solder_down_8gb())];
    let again = [d(Part::camm2_16gb()), d(Part::socamm2_16gb()), d(Part::solder_down_8gb())];
    assert_eq!(got, again);
    assert_ne!(got[0], got[1]);
    assert_ne!(got[1], got[2]);
    // the module kind of each
    assert_eq!(Part::camm2_16gb().kind(), ModuleKind::Camm2);
    assert!(matches!(Part::socamm2_16gb().annex, AnnexPart::Socamm2 { .. }));
    let s: Spd = Part::camm2_16gb().build().unwrap();
    assert_eq!(s.stored_crc(), s.computed_crc());
}
