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

mod branch_neg;

use dp::Rule;
use dp::branch::{BranchFault, forward_header};
use dp::mst::MstFault;
use dp::mstvid;
use std::collections::BTreeSet;

fn ecf_run(f: MstFault, ecf_before_act: bool, mtps: u64) -> BTreeSet<Rule> {
    let mut c = Checker::new(4);
    let mut e = MstEnc::new();
    e.fault = f;
    e.ecf = Some(0x1122_3344_5566_7788);
    e.ecf_before_act = ecf_before_act;
    e.stage(&[(1, 1, 10), (2, 11, 5)]);
    for a in e.programmed.clone() {
        c.mst.table_write(a.0, a.1, a.2);
    }
    e.request_act();
    let mut src = |id: u8, _k: usize| Slot::Data(0x40 + id);
    for n in 0..mtps {
        let m = e.next_mtp(&mut src);
        c.mtp(n, &m);
    }
    if !c.viol.is_empty() {
        eprintln!("{:?}", c.viol);
    }
    c.rules()
}

#[test]
fn ecfs_in_the_fixed_location_and_in_front_of_the_act_are_clean() {
    // four Link Frames: the fixed ECF location of every one, and with `ecf_before_act` the ECFs in front of the ACT
    for before in [false, true] {
        assert!(ecf_run(MstFault::None, before, 4300).is_empty(), "ecf_before_act {before}");
    }
    // the second ACT is preceded by ECFs as well
    let mut c = Checker::new(4);
    let mut e = MstEnc::new();
    e.ecf = Some(0xdead_beef_0102_0304);
    e.ecf_before_act = true;
    let mut src = |id: u8, _k: usize| Slot::Data(0x40 + id);
    for round in 0..2u64 {
        e.stage(&[(1, 1, 10 + 5 * round as u8)]);
        for a in e.programmed.clone() {
            c.mst.table_write(a.0, a.1, a.2);
        }
        e.request_act();
        for n in 0..1500u64 {
            let m = e.next_mtp(&mut src);
            c.mtp(round * 1500 + n, &m);
        }
    }
    assert!(c.viol.is_empty(), "{:?}", c.viol);
    assert_eq!(c.mst.acts, 2);
    assert!(c.mst.ecfs >= 4);
}

#[test]
fn every_ecf_defect_is_rule_t12_and_nothing_else() {
    for f in [MstFault::EcfCopy, MstFault::EcfMissing, MstFault::EcfLoose] {
        let r = ecf_run(f, false, 4300);
        assert_eq!(r, [Rule::EcfFraming].into_iter().collect(), "{f:?}");
    }
}

#[test]
fn a_stray_mtph_data_symbol_is_still_rule_t1() {
    // a single non-zero data symbol is T1: no ECF can explain it
    assert_eq!(ecf_run(MstFault::DataInMtph, false, 2500), [Rule::MtpStructure].into_iter().collect());
}

#[test]
fn the_video_streams_are_exact_frames_and_every_defect_is_t13() {
    for id in [1u8, 2] {
        let f = mstvid::frame(id);
        assert_eq!(f.len(), mstvid::FRAME_LEN);
        assert!(mstvid::check_frame(id, &f).is_empty());
        let mut rx = mstvid::StreamRx::new(id);
        for n in 0..(3 * mstvid::FRAME_LEN) as u64 {
            rx.push(mstvid::symbol(id, n));
        }
        assert_eq!((rx.frames, rx.bit_exact), (3, 3));
    }
    // the two streams differ
    assert_ne!(mstvid::frame(1), mstvid::frame(2));
    // defects: a pixel, a missing BE, a wrong VB-ID, a missing BS, a short frame, nothing at all
    let base = mstvid::frame(1);
    let mut cases: Vec<Vec<Slot>> = vec![];
    let mut a = base.clone();
    a[10] = Slot::Data(0xaa);
    cases.push(a);
    let mut a = base.clone();
    a[0] = Slot::Data(0);
    cases.push(a);
    let mut a = base.clone();
    let last = a.len() - 1;
    a[last] = Slot::Data(3);
    cases.push(a);
    let mut a = base.clone();
    a[mstvid::FRAME_LEN - 2] = Slot::Idx(1);
    cases.push(a);
    cases.push(base[..base.len() - 1].to_vec());
    cases.push(base[..5].to_vec());
    cases.push(vec![]);
    for (i, c) in cases.iter().enumerate() {
        let r: BTreeSet<Rule> = mstvid::check_frame(1, c).into_iter().map(|x| x.0).collect();
        assert_eq!(r, [Rule::MstVideo].into_iter().collect(), "case {i}");
    }
}

#[test]
fn a_branch_carries_both_video_streams_bit_exact_to_its_two_ports() {
    let o = branch_neg::run_n(BranchFault::None, 900);
    assert!(o.0.is_empty(), "{:?}", o.0);
    assert!(o.1[0] > 600 * 3 && o.1[1] > 600 * 3, "symbols forwarded {:?}", o.1);
    assert!(o.2[0] >= 3 && o.2[1] >= 3, "bit-exact frames {:?}", o.2);
    assert_eq!(o.3, 2, "one downstream ACT per port");
}

#[test]
fn branch_defects_are_caught_by_their_own_rule() {
    for (f, r) in [(BranchFault::WrongPort, Rule::BranchPayload), (BranchFault::DropSymbol, Rule::BranchPayload), (BranchFault::DownstreamGap, Rule::PayloadCompact)] {
        assert_eq!(branch_neg::run_n(f, 900).0, [r].into_iter().collect(), "{f:?}");
    }
    for f in [BranchFault::RadNotShifted, BranchFault::LcrNotDecremented, BranchFault::InputPortMissing] {
        assert_eq!(branch_neg::run_rad(f), [Rule::BranchRad].into_iter().collect(), "{f:?}");
    }
    assert!(branch_neg::run_rad(BranchFault::None).is_empty());
}

#[test]
fn the_relative_address_is_updated_as_figure_2_140_shows() {
    // Source Device 2 to Branch Device 3 (LCT 3): RAD 2.2 arrives at Branch 1 with LCR 2, 2.0 with LCR 1 at Branch 2 and 1.0 with LCR 0 at Branch 3
    let h = dp::mst::SbHeader { lct: 3, lcr: 2, rad: vec![2, 2], broadcast: false, path: false, smt: true, emt: true, msn: false };
    let h2 = forward_header(&h, 0);
    assert_eq!((h2.lcr, h2.rad.clone()), (1, vec![2, 0]));
    // Branch Device 2 received it on its port 1 (the Concentrator is attached there): Branch Device 3 sees 1.0 with LCR 0
    let h3 = forward_header(&h2, 1);
    assert_eq!((h3.lcr, h3.rad), (0, vec![1, 0]));
}
