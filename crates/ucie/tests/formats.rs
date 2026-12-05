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
    assert_eq!(pds_conditions(t[0], t[1], 0x05), 4);
    let f = build2(&pay(), Hdr2 { pid: PID2_CXL_IO, stack: false, pds: false, an: AN_EXPLICIT, seq: 9 });
    assert!(!is_pds(f[0], f[1], true, false, 0x05));
}

#[test]
fn pds_detection_thresholds() {
    // two of four with Retry, conditions (1) and (2) without, three of four for Test Flits
    let (b0, b1) = (0x10u8, 0x80u8 | 0x30);
    assert_eq!(pds_conditions(b0, b1, 0), 2);
    assert!(is_pds(b0, b1, true, false, 0));
    assert!(is_pds(b0, b1, false, false, 0));
    assert!(!is_pds(b0, b1, true, true, 0));
    assert!(!is_pds(0x10, 0x40 | 0x30, false, false, 0), "without Retry both byte 0 bit 4 and byte 1 bit 7 are needed");
    assert!(is_pds(0x10, 0xc0, true, true, 0));
    // condition 4 needs the expected sequence number too: a Test Flit with Explicit Sequence Number 128 (80h) meets it when NEXT_TX_FLIT_SEQ_NUM - 1 = 127 (3.3.2.1: "two out of the four
    // conditions are already met": bit 6 of byte 1 and the sequence match)
    assert_eq!(pds_seq_field(128), 0x80);
    assert_eq!(pds_conditions(0x08, 0x40, 0x80), 2);
    assert_eq!(pds_seq_field(1), 0);
    assert_eq!(pds_seq_field(2), 0xfe);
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

/// Figures 3-12 and 3-13 (page 91 of the 4.0 PDF, rendered): the PDS token starts right after the CRC of the last flit and fills the data up to a 256B multiple.
#[test]
fn pds_token_lengths_of_figures_3_12_and_3_13() {
    // Figure 3-12: one flit (bytes 0..67), PDS B0/B1 at bytes 68/69, 58B of zeros to byte 127, then 2 x 64B of zeros: 256B in all
    assert_eq!(pds_len(68), 256 - 68);
    // Figure 3-13: two flits (bytes 0..135), PDS B0/B1 at bytes 136/137, 54B of zeros to byte 191, then five 64B chunks of zeros: 512B in all
    assert_eq!(pds_len(136), 512 - 136);
    // the next flit after a token always starts 256B aligned
    for off in 0..256 {
        assert_eq!((off + pds_len(off)) % 256, 0);
    }
}

#[test]
fn the_deframer_reads_figure_3_12_and_3_13_streams() {
    // Figure 3-12: one flit, then the PDS token at offset 68 (188 bytes of token)
    let mut s = Stream2Rx::new(true);
    let f = build2(&pay(), Hdr2 { pid: 1, stack: false, pds: false, an: AN_EXPLICIT, seq: 1 });
    s.push(&f);
    s.push(&pds_token(68, pds_seq_field(2)));
    s.expected = pds_seq_field(2);
    assert_eq!(s.next_event(), Some(Ev2::Flit(Box::new(f))));
    match s.next_event() {
        Some(Ev2::Pds { len, body, .. }) => assert_eq!((len, body), (188, PdsBody::Zero)),
        e => panic!("{e:?}"),
    }
    assert_eq!((s.next_event(), s.off), (None, 0));
    // Figure 3-13: two flits (136 bytes), token of 376 bytes
    let mut s = Stream2Rx::new(true);
    s.expected = pds_seq_field(3);
    s.push(&build2(&pay(), Hdr2 { pid: 1, stack: false, pds: false, an: AN_EXPLICIT, seq: 1 }));
    s.push(&build2(&pay(), Hdr2 { pid: 1, stack: false, pds: false, an: AN_EXPLICIT, seq: 2 }));
    s.push(&pds_token(136, pds_seq_field(3)));
    assert!(matches!(s.next_event(), Some(Ev2::Flit(_))) && matches!(s.next_event(), Some(Ev2::Flit(_))));
    assert!(matches!(s.next_event(), Some(Ev2::Pds { len: 376, body: PdsBody::Zero, .. })));
}

#[test]
fn the_deframer_tells_a_short_token_from_a_nonzero_one() {
    // the token ends one chunk early and a flit follows at the 64B boundary: Short, and the flit is read after it
    let seq = pds_seq_field(2);
    let mut t = pds_token(0, seq);
    t.truncate(64 + 64); // header + padding to 64, one chunk
    let f = build2(&pay(), Hdr2 { pid: 1, stack: false, pds: false, an: AN_EXPLICIT, seq: 2 });
    let mut s = Stream2Rx::new(true);
    s.expected = seq;
    s.push(&t);
    s.push(&f);
    s.push(&[0u8; 200]);
    assert!(matches!(s.next_event(), Some(Ev2::Pds { len: 128, body: PdsBody::Short, .. })));
    assert_eq!(s.next_event(), Some(Ev2::Flit(Box::new(f))));
    // a nonzero byte in the padding is a bad body
    let mut t = pds_token(0, seq);
    t[10] = 1;
    let mut s = Stream2Rx::new(true);
    s.expected = seq;
    s.push(&t);
    assert!(matches!(s.next_event(), Some(Ev2::Pds { len: 256, body: PdsBody::NonZero, .. })));
}
