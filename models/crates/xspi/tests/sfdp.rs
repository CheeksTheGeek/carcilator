// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SFDP (JESD216H): the structural rules XSPI-F1..F14 (every fault reports exactly its own rule, a legal edge case passes), the decoded
//! values of the device image, the CRC-32, and a byte-for-byte comparison with the independent Python generator (tools/xspi/gen_sfdp.py).

use xspi::proto::Profile;
use xspi::rules::Rule;
use xspi::sfdp::{self, crc32, Sfdp};

pub const COVERED: &[&str] = &[
    "SfdpSignature", "SfdpMajor", "SfdpAccess", "SfdpFirst", "SfdpParamId", "SfdpPtpAlign", "SfdpBounds", "SfdpLength", "SfdpUnused", "SfdpErase", "SfdpDensity", "SfdpCrc",
    "SfdpReserved", "SfdpSupport",
];

fn img(p: Profile) -> Vec<u8> {
    sfdp::default_image(&sfdp::Config { profile: p, size_log2: 20, page_log2: 8 })
}

/// Recompute the CRC-32 table after a fault was injected elsewhere.
fn fix_crc(b: &mut [u8]) {
    let n = b.len();
    let c = crc32(&b[..n - 4]);
    b[n - 4..].copy_from_slice(&c.to_le_bytes());
}

fn rules(b: &[u8]) -> Vec<Rule> {
    let mut v: Vec<Rule> = sfdp::validate(b).iter().map(|x| x.0).collect();
    v.dedup();
    v
}

fn set(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
fn get(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[test]
fn the_default_images_are_legal() {
    for p in [Profile::P1, Profile::P2] {
        let b = img(p);
        assert_eq!(rules(&b), vec![], "{p:?}");
        assert_eq!(&b[..4], b"SFDP");
    }
}

#[test]
fn f1_signature() {
    let mut b = img(Profile::P1);
    b[3] = b'Q';
    assert_eq!(rules(&b), vec![Rule::SfdpSignature]);
}

#[test]
fn f2_major_revision() {
    let mut b = img(Profile::P1);
    b[5] = 2;
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpMajor]);
}

#[test]
fn f3_access_protocol() {
    for ap in [0xFFu8, 0xFA, 0xFC, 0xFD, 0xFE, 0xF0] {
        let mut b = img(Profile::P1);
        b[7] = ap;
        fix_crc(&mut b);
        assert_eq!(rules(&b), vec![], "{ap:02X}h is defined");
    }
    for ap in [0x00u8, 0x10, 0xF8, 0xFB] {
        let mut b = img(Profile::P1);
        b[7] = ap;
        fix_crc(&mut b);
        assert_eq!(rules(&b), vec![Rule::SfdpAccess], "{ap:02X}h is reserved");
    }
}

#[test]
fn f4_first_header_is_the_basic_table() {
    let mut b = img(Profile::P1);
    let (h1, h2) = (b[8..16].to_vec(), b[16..24].to_vec());
    b[8..16].copy_from_slice(&h2);
    b[16..24].copy_from_slice(&h1);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpFirst]);
}

#[test]
fn f5_parameter_id() {
    let mut b = img(Profile::P1);
    // FF05h -> FF04h: LSB 04h has odd parity, which JESD216H 6.3.3 calls illegal for JEDEC function tables
    b[16] = 0x04;
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpParamId]);
    // LSB 00h is reserved for the basic table: with an MSB other than FFh it is illegal (6.3.3)
    let mut b = img(Profile::P1);
    b[16] = 0x00;
    b[23] = 0x7F;
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpParamId]);
}

#[test]
fn f6_ptp_is_dword_aligned() {
    let mut b = img(Profile::P1);
    // move the xSPI table to 0x81 (unaligned) with slack so that nothing else is violated: relayout [xspi table at 0x81, crc at 0x9C]
    let xspi: Vec<u8> = b[0x7C..0x94].to_vec();
    b.truncate(0x7C);
    b.extend_from_slice(&[0xFF]);
    b.extend_from_slice(&xspi);
    b.extend_from_slice(&[0xFF; 3]);
    b.extend_from_slice(&[0; 4]);
    let h = get(&b, 12 + 8);
    set(&mut b, 12 + 8, (h & 0xFF00_0000) | 0x7D);
    let h = get(&b, 12 + 16);
    set(&mut b, 12 + 16, (h & 0xFF00_0000) | 0x98);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpPtpAlign]);
    // the same layout with the table at 0x80 is legal
    let mut b = img(Profile::P1);
    let xspi: Vec<u8> = b[0x7C..0x94].to_vec();
    b.truncate(0x7C);
    b.extend_from_slice(&[0xFF; 4]);
    b.extend_from_slice(&xspi);
    b.extend_from_slice(&[0; 4]);
    let h = get(&b, 12 + 8);
    set(&mut b, 12 + 8, (h & 0xFF00_0000) | 0x80);
    let h = get(&b, 12 + 16);
    set(&mut b, 12 + 16, (h & 0xFF00_0000) | 0x98);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![]);
}

#[test]
fn f7_tables_stay_inside_and_do_not_overlap() {
    let mut b = img(Profile::P1);
    let h = get(&b, 12 + 8);
    set(&mut b, 12 + 8, (h & 0xFF00_0000) | 0x1000);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpBounds]);
    // two headers at the same start (a minor revision overlapping an older one) are allowed
    let mut b = img(Profile::P1);
    let h = get(&b, 12 + 8);
    let bf = get(&b, 12);
    set(&mut b, 12 + 8, (h & 0xFF00_0000) | (bf & 0xFF_FFFF));
    fix_crc(&mut b);
    assert!(!rules(&b).contains(&Rule::SfdpBounds), "{:?}", rules(&b));
}

#[test]
fn f8_table_length() {
    let mut b = img(Profile::P1);
    let d = get(&b, 8);
    set(&mut b, 8, (d & 0x00FF_FFFF) | (8 << 24));
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpLength]);
    for n in [9u32, 23] {
        let mut b = img(Profile::P1);
        let d = get(&b, 8);
        set(&mut b, 8, (d & 0x00FF_FFFF) | (n << 24));
        fix_crc(&mut b);
        assert_eq!(rules(&b), vec![], "BFPT length {n}");
    }
}

#[test]
fn f9_unused_bits() {
    let mut b = img(Profile::P1);
    let o = 0x20;
    let d = get(&b, o);
    set(&mut b, o, d & !0x8000_0000);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpUnused]);
    let mut b = img(Profile::P1);
    let d = get(&b, o);
    set(&mut b, o, d & !0x20);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpUnused]);
}

#[test]
fn f10_erase_types() {
    // erase type 4 has an instruction but no size
    let mut b = img(Profile::P1);
    let o = 0x20 + 4 * 8;
    let d = get(&b, o);
    set(&mut b, o, (d & 0x00FF_FFFF) | (0x21 << 24));
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpErase]);
    // the 4 KB erase instruction of DWORD 1 must be an erase type
    let mut b = img(Profile::P1);
    let d = get(&b, 0x20);
    set(&mut b, 0x20, (d & !0xFF00) | (0x21 << 8));
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpErase]);
    // legal: 4 KB erase "not supported" (FFh) and absent type 4 with instruction FFh
    let mut b = img(Profile::P1);
    let d = get(&b, 0x20);
    set(&mut b, 0x20, d | 0xFF00);
    let o = 0x20 + 4 * 8;
    let d = get(&b, o);
    set(&mut b, o, d | 0xFF00_0000);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![]);
}

#[test]
fn f11_density() {
    let mut b = img(Profile::P1);
    set(&mut b, 0x24, 0x8000_0000 | 20);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpDensity]);
    let mut b = img(Profile::P1);
    set(&mut b, 0x24, 0x8000_0000 | 32);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![]);
}

#[test]
fn f12_crc() {
    let mut b = img(Profile::P1);
    let n = b.len();
    b[n - 4] ^= 1;
    assert_eq!(rules(&b), vec![Rule::SfdpCrc]);
    // a change in a field no other rule checks (BFPT DWORD 3, fast read 1S-1S-4S) is caught by the CRC alone
    let mut b = img(Profile::P1);
    b[0x28] ^= 0x80;
    assert_eq!(rules(&b), vec![Rule::SfdpCrc]);
    // the CRC-32 table must be last
    let mut b = img(Profile::P1);
    b.extend_from_slice(&[0; 4]);
    assert!(rules(&b).contains(&Rule::SfdpCrc));
}

#[test]
fn f13_reserved_bits() {
    let mut b = img(Profile::P1);
    let d = get(&b, 0x7C);
    set(&mut b, 0x7C, d | (1 << 17));
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpReserved]);
    let mut b = img(Profile::P2);
    let d = get(&b, 0x7C);
    set(&mut b, 0x7C, d | 1);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpReserved]);
}

#[test]
fn f14_supported_commands_have_codes() {
    let mut b = img(Profile::P1);
    let d = get(&b, 0x80);
    set(&mut b, 0x80, d & 0x00FF_FFFF);
    fix_crc(&mut b);
    assert_eq!(rules(&b), vec![Rule::SfdpSupport]);
}

#[test]
fn decoded_values_of_the_image() {
    let b = img(Profile::P1);
    let s = Sfdp::new(b.clone());
    assert_eq!(s.density_bytes(), 1 << 20);
    assert_eq!(s.page_size(), 256);
    assert_eq!(s.erase_type(1), Some((4096, 0x20)));
    assert_eq!(s.erase_type(2), Some((32768, 0x52)));
    assert_eq!(s.erase_type(3), Some((65536, 0xD8)));
    assert_eq!(s.erase_type(4), None);
    assert_eq!(s.erase_typ(1), xspi::MS);
    assert_eq!(s.erase_typ(2), 4 * xspi::MS);
    assert_eq!(s.erase_typ(3), 16 * xspi::MS);
    assert_eq!(s.erase_max(1), 2 * 3 * xspi::MS);
    assert_eq!(s.chip_erase_typ(), 64 * xspi::MS);
    assert_eq!(s.page_prog_typ(), 64 * xspi::US);
    assert_eq!(s.dpd_exit_delay(), 24 * xspi::US);
    assert_eq!(s.field("xspi1", "read_fast_instr"), Some(0xEE));
    assert_eq!(s.field("bfpt", "cmd_ext"), Some(1));
    assert_eq!(s.access_protocol(), 0xFD);
    assert_eq!(img(Profile::P2)[7], 0xFA);
    assert_eq!(s.headers().len(), 3);
    assert_eq!(s.headers()[0].id, 0xFF00);
    assert_eq!((s.headers()[0].len, s.headers()[0].major, s.headers()[0].minor), (23, 1, 9));
}

#[test]
fn crc32_known_answer() {
    // the IEEE 802.3 check value
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn matches_the_independent_python_generator() {
    for (p, n) in [(Profile::P1, 1), (Profile::P2, 2)] {
        let dir = std::env::var("TMPDIR").unwrap_or_else(|_| "/mnt/bulk/carc-scratch-models/flash-xspi/tmp".into());
        let out = format!("{dir}/sfdp_{n}.bin");
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/xspi/gen_sfdp.py");
        let st = std::process::Command::new("python3").args(["-I", script, "--profile", &n.to_string(), "--bin", &out]).status().expect("python3");
        assert!(st.success());
        let py = std::fs::read(&out).unwrap();
        assert_eq!(py, img(p), "{p:?}: the Rust image differs from tools/xspi/gen_sfdp.py");
    }
}
