// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MST: a clean MTP stream, the sideband message CRCs against an independent polynomial division, PBN to time slots.

use dp::chk::Checker;
use dp::mst::{self, MstEnc, Slot};

/// The remainder of M(x) * x^n modulo `poly` (degree n) by long division on a bit vector.
fn rem(bits: &[bool], poly: u32, n: u32) -> u32 {
    let mut v: Vec<bool> = bits.to_vec();
    v.extend(std::iter::repeat_n(false, n as usize));
    let len = v.len();
    for i in 0..len - n as usize {
        if v[i] {
            for k in 0..=n as usize {
                v[i + k] ^= (poly >> (n as usize - k)) & 1 == 1;
            }
        }
    }
    v[len - n as usize..].iter().fold(0, |a, &b| a << 1 | u32::from(b))
}

fn bits(b: &[u8]) -> Vec<bool> {
    b.iter().flat_map(|x| (0..8).rev().map(move |i| (x >> i) & 1 == 1)).collect()
}

#[test]
fn crcs_match_polynomial_division() {
    for d in [[0u8; 3].to_vec(), vec![1, 2, 3, 4, 5], vec![0xff, 0x80, 0x13, 0xa5, 0x5a, 0x00, 0x11]] {
        // CRC-8 x^8 + x^7 + x^6 + x^4 + x^2 + 1 = 0x1D5
        assert_eq!(u32::from(mst::crc8(&d)), rem(&bits(&d), 0x1d5, 8));
        // CRC-4 x^4 + x + 1 = 0x13 over whole nibbles
        let n = d.len() * 2 - 1;
        assert_eq!(u32::from(mst::crc4(&d, n)), rem(&bits(&d)[..n * 4], 0x13, 4));
    }
}

#[test]
fn sideband_round_trip_and_packets() {
    let h = mst::SbHeader { lct: 4, lcr: 4, rad: vec![1, 2, 3], broadcast: false, path: true, smt: true, emt: true, msn: true };
    let msg: Vec<u8> = (0..100).collect();
    let ps = mst::packets(&h, &msg);
    assert!(ps.iter().all(|p| p.len() <= 48));
    assert!(ps.len() >= 3);
    assert!(mst::check_transaction(&ps).is_empty());
    let single = mst::packets(&h, &[0x10, 1]);
    assert_eq!(single.len(), 1);
    assert!(mst::check(&single[0]).is_empty());
}

#[test]
fn pbn_arithmetic() {
    // HBR2 x4: 2160 MBps / 54 = 40 PBN per slot
    assert_eq!(mst::pbn_slots(40, 5400, 4), 1);
    assert_eq!(mst::pbn_slots(41, 5400, 4), 2);
    assert_eq!(mst::pbn_slots(2520, 5400, 4), 63);
    assert!(mst::check_alloc(1000, 25, 5400, 4).is_empty());
}

#[test]
fn clean_mtp_stream_with_two_acts() {
    let mut c = Checker::new(4);
    let mut e = MstEnc::new();
    e.stage(&[(1, 1, 10), (2, 11, 5)]);
    for a in e.programmed.clone() {
        c.mst.table_write(a.0, a.1, a.2);
    }
    e.request_act();
    let mut src = |id: u8, k: usize| if k % 5 == 2 { Slot::Idx(id % 8) } else { Slot::Data(0x40 + id) };
    for n in 0..5000u64 {
        if n == 1500 {
            e.stage(&[(1, 1, 10), (2, 11, 5), (3, 16, 20)]);
            for a in e.programmed.clone() {
                c.mst.table_write(a.0, a.1, a.2);
            }
            e.request_act();
        }
        let m = e.next_mtp(&mut src);
        c.mtp(n, &m);
    }
    assert!(c.viol.is_empty(), "{:?}", c.viol);
    assert_eq!(c.mst.acts, 2);
    assert_eq!(e.active[40], 0);
    assert_eq!(e.active[20], 3);
}
