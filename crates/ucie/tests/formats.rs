// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Format 1 (Raw) and Format 2 (68B Flit): encode/decode, CRC, stack and protocol identifiers, and the Pause of Data Stream rules of 3.3.2.1.

use ucie::d2d::*;
use ucie::fmt2::*;

fn pay() -> Vec<u8> {
    (0..64u8).map(|i| i.wrapping_mul(3)).collect()
}

#[test]
fn raw_format_is_the_identity() {
    let d: Vec<u8> = (0..64u8).collect();
    assert_eq!(raw_format(&d), d);
}

#[test]
fn a_68b_flit_round_trips_and_every_bit_flip_is_detected() {
    let h = Hdr2 { pid: PID2_CXL_CACHEMEM, stack: true, pds: false, an: AN_ACK, seq: 0xa7 };
    let f = build2(&pay(), h);
    assert_eq!(parse2(&f), h);
    assert!(crc_ok2(&f));
    assert_eq!(&f[2..66], &pay()[..]);
    for bit in 0..f.len() * 8 {
        let mut g = f;
        g[bit / 8] ^= 1 << (bit % 8);
        assert!(!crc_ok2(&g), "bit {bit}");
    }
}

#[test]
fn the_crc_covers_bytes_0_to_65_zero_extended() {
    let f = build2(&pay(), Hdr2 { pid: PID2_CXL_IO, stack: false, pds: false, an: AN_EXPLICIT, seq: 1 });
    assert_eq!(u16::from(f[66]) | u16::from(f[67]) << 8, crc16(&f[..66]));
}

#[test]
fn stack_and_protocol_identifiers_sit_in_byte_0() {
    let f = build2(&pay(), Hdr2 { pid: PID2_ARBMUX, stack: true, pds: false, an: AN_EXPLICIT, seq: 0 });
    assert_eq!(f[0] >> 6, 3);
    assert_eq!(f[0] & 0x20, 0x20);
    assert_eq!(f[0] & 0x10, 0);
}

#[test]
fn pds_header_meets_all_four_conditions_and_regular_headers_do_not() {
    let t = pds_token(0, 0x05);
    assert_eq!(pds_conditions(t[0], t[1]), 4);
    let f = build2(&pay(), Hdr2 { pid: PID2_CXL_IO, stack: false, pds: false, an: AN_EXPLICIT, seq: 9 });
    assert!(!is_pds(f[0], f[1], true, false));
}

#[test]
fn pds_detection_thresholds() {
    // two of four with Retry, conditions (1) and (2) without, three of four for Test Flits
    let (b0, b1) = (0x10u8, 0x80u8 | 0x30);
    assert_eq!(pds_conditions(b0, b1), 2);
    assert!(is_pds(b0, b1, true, false));
    assert!(is_pds(b0, b1, false, false));
    assert!(!is_pds(b0, b1, true, true));
    assert!(!is_pds(0x10, 0x40 | 0x30, false, false), "without Retry both byte 0 bit 4 and byte 1 bit 7 are needed");
    assert!(is_pds(0x10, 0xc0, true, true));
}

#[test]
fn pds_token_length_is_a_256b_multiple_with_two_zero_chunks() {
    for off in [0usize, 66, 68, 132, 200, 254] {
        let t = pds_token(off, 3);
        assert_eq!((off + t.len()) % 256, 0, "offset {off}");
        let pad_start = (off + 2).div_ceil(64) * 64 - off;
        assert!(t.len() >= pad_start + 128, "offset {off}: two all-zero 64B chunks after the header padding");
        assert!(pds_body_ok(&t));
    }
    let mut bad = pds_token(0, 3);
    bad[40] = 1;
    assert!(!pds_body_ok(&bad));
}

#[test]
fn ack_nak_field_encodings() {
    assert!(an_valid(0) && an_valid(1) && an_valid(2));
    assert!(!an_valid(3));
}
