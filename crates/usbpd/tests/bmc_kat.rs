// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known answers and round trips of the BMC coding.
use usbpd::bmc::{self, Defect, Sop, UI_NOM};
use usbpd::cc::US;

#[test]
fn crc32_check_value() {
    // the standard CRC-32 (reflected 04C11DB7h, init FFFFFFFFh, final complement) of "123456789"
    assert_eq!(bmc::crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn residual_constant() {
    let p = [0x41u8, 0x00];
    let mut v = p.to_vec();
    v.extend_from_slice(&bmc::crc32(&p).to_le_bytes());
    assert_eq!(bmc::residual(&v), bmc::CRC_RESIDUAL);
}

#[test]
fn symbol_table_is_a_bijection_without_k_codes() {
    let mut seen = std::collections::BTreeSet::new();
    for s in bmc::SYM4 {
        assert!(seen.insert(s));
        for k in [bmc::K_SYNC1, bmc::K_SYNC2, bmc::K_SYNC3, bmc::K_RST1, bmc::K_RST2, bmc::K_EOP] {
            assert_ne!(s, k);
        }
    }
    assert_eq!(seen.len(), 16);
}

#[test]
fn goodcrc_round_trip_all_sops() {
    for sop in [Sop::Sop, Sop::SopP, Sop::SopPP, Sop::SopPDebug, Sop::SopPPDebug] {
        let payload = [0x41u8, 0x06];
        let b = bmc::bits(sop, &payload);
        let (e, end) = bmc::edges(&b, 10 * US, UI_NOM);
        let rx = bmc::decode(&e, end + 2 * US);
        assert!(rx.ok(), "{sop:?}: {:?}", rx.defects);
        assert_eq!(rx.sop, Some(sop));
        assert_eq!(rx.payload, payload);
        assert_eq!(rx.ui, UI_NOM);
    }
}

#[test]
fn resets_have_no_payload() {
    for sop in [Sop::HardReset, Sop::CableReset] {
        let b = bmc::bits(sop, &[]);
        assert_eq!(b.len(), 64 + 20);
        let (e, end) = bmc::edges(&b, 0, UI_NOM);
        let rx = bmc::decode(&e, end + US);
        assert!(rx.ok(), "{:?}", rx.defects);
        assert_eq!(rx.sop, Some(sop));
    }
}

#[test]
fn a_flipped_bit_is_a_crc_or_symbol_defect() {
    let mut b = bmc::bits(Sop::Sop, &[0x41, 0x06]);
    let n = b.len();
    b[n - 12] = !b[n - 12];
    let (e, end) = bmc::edges(&b, 0, UI_NOM);
    let rx = bmc::decode(&e, end + US);
    assert!(rx.defects.contains(&Defect::Crc) || rx.defects.contains(&Defect::Symbol));
}

#[test]
fn crc32_of_goodcrc_headers_against_zlib() {
    // the CRC-32 of USB PD is the CRC-32 of zlib / USB 3 (values computed with zlib.crc32)
    assert_eq!(bmc::crc32(&[0x41, 0x00]), 0xa8bb_6cbb);
    assert_eq!(bmc::crc32(&[0x41, 0x06]), 0x41d8_c98e);
    assert_eq!(bmc::crc32(&[0xa1, 0x2c, 0x2c, 0x91, 0x01, 0x08, 0xa4, 0x00]), 0xeb14_ef4e);
}

#[test]
fn a_goodcrc_on_the_wire_bit_by_bit() {
    // preamble 64 bits, Sync-1 Sync-1 Sync-1 Sync-2 (LSB first), then the 4b5b symbols of 41 00 and its CRC, then EOP: 64 + 20 + 6 * 10 + 5 bits
    let b = bmc::bits(Sop::Sop, &[0x41, 0x00]);
    assert_eq!(b.len(), 64 + 20 + 60 + 5);
    let sym = |at: usize| (0..5).fold(0u8, |a, i| a | (u8::from(b[at + i]) << i));
    assert_eq!([sym(64), sym(69), sym(74), sym(79)], [bmc::K_SYNC1, bmc::K_SYNC1, bmc::K_SYNC1, bmc::K_SYNC2]);
    // the low nibble of 41h is 1, the high nibble 4
    assert_eq!(sym(84), bmc::SYM4[1]);
    assert_eq!(sym(89), bmc::SYM4[4]);
    assert_eq!(sym(b.len() - 5), bmc::K_EOP);
}
