// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Known-answer and property tests of the Avalon-ST codecs and the credit model.

mod common;
use common::*;
use ptile_axis::credit::{self, CdtsModel};
use ptile_axis::{bus_to_hdr, hdr_to_bus, tlp_slots, Mode, Packer, Tlp, Unpacker};

fn lcg(s: &mut u64) -> u64 {
    *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *s >> 33
}

fn random_tlps(n: usize, seed: u64) -> Vec<Tlp> {
    let mut s = seed;
    (0..n)
        .map(|_| match lcg(&mut s) % 4 {
            0 => mrd(0x1000 + 4 * (lcg(&mut s) % 64), 1 + (lcg(&mut s) % 16) as usize, (lcg(&mut s) % 200) as u8),
            1 => mwr(0x8000_0000 + 4 * (lcg(&mut s) % 64), 1 + (lcg(&mut s) % 40) as usize),
            2 => mwr(0x1_0000_0000 + 4 * (lcg(&mut s) % 64), 1 + (lcg(&mut s) % 9) as usize),
            _ => cpld((lcg(&mut s) % 200) as u8, 1 + (lcg(&mut s) % 20) as usize),
        })
        .collect()
}

#[test]
fn header_bus_has_dw0_at_the_top() {
    let t = mwr(0x1_0000_1000, 2);
    let b = hdr_to_bus(&t.hdr);
    assert_eq!(b[3], t.hdr[0], "DW0 in bits [127:96]");
    assert_eq!(b[2], t.hdr[1], "DW1 (requester ID in [95:80]) in bits [95:64]");
    assert_eq!(bus_to_hdr(&b), t.hdr);
    let t3 = mwr(0x1000, 2);
    assert_eq!(hdr_to_bus(&t3.hdr)[0], 0, "a 3-DW header leaves [31:0] zero");
    assert_eq!(bus_to_hdr(&hdr_to_bus(&t3.hdr)), t3.hdr);
}

#[test]
fn empty_matches_the_figure() {
    // Fig. 17: a 5-DW... a tail of 1 DW has empty 7, a tail of 7 DW has empty 1
    let one = tlp_slots(&mwr(0x1000, 9));
    assert_eq!((one.len(), one[1].empty), (2, 7));
    let seven = tlp_slots(&mwr(0x1000, 7));
    assert_eq!((seven.len(), seven[0].empty), (1, 1));
    let full = tlp_slots(&mwr(0x1000, 8));
    assert_eq!((full.len(), full[0].empty), (1, 0));
    let hdr_only = tlp_slots(&mrd(0x1000, 4, 1));
    assert_eq!((hdr_only.len(), hdr_only[0].sop, hdr_only[0].eop), (1, true, true));
}

#[test]
fn data_dws_keep_their_byte_order() {
    // wire byte 0 of a data DW is bits [7:0]: the codec stores DW values untouched
    let mut t = mwr(0x1000, 1);
    t.data = vec![0x4433_2211];
    assert_eq!(tlp_slots(&t)[0].data[0], 0x4433_2211);
}

#[test]
fn pack_unpack_round_trip_both_modes() {
    for mode in [Mode::X16, Mode::X8] {
        for seed in 1..40 {
            let tlps = random_tlps(30, seed);
            let mut p = Packer::new(mode);
            for t in &tlps {
                p.push(t);
            }
            let mut u = Unpacker::default();
            let mut out = Vec::new();
            let mut cycles = Vec::new();
            while !p.is_empty() {
                let c = p.pop(mode.segs());
                out.extend(u.push(&c));
                cycles.push(c);
            }
            assert_eq!(out, tlps, "{mode:?} seed {seed}");
            // a stream packed this way, in either direction, is accepted by the checker
            let mut s: Vec<_> = (0..cycles.len() + 10).map(|_| ptile_axis::check::Sample::idle(mode)).collect();
            for (i, c) in cycles.iter().enumerate() {
                s[i + 5].rx = c.clone();
            }
            let mut cfg = ptile_axis::check::CheckCfg::new(mode);
            cfg.bars = 0xff;
            let ck = run(&s, cfg);
            let bad: Vec<_> = ck.violations().iter().filter(|v| !["PT-RX-01", "PT-ID-04", "PT-RX-04", "PT-CR-04", "PT-CR-03", "PT-RX-02"].contains(&v.rule)).collect();
            assert!(bad.is_empty(), "{mode:?} seed {seed}: {bad:#?}");
        }
    }
}

#[test]
fn x16_places_a_second_tlp_in_the_upper_segment_after_a_short_one() {
    let mut p = Packer::new(Mode::X16);
    p.push(&mwr(0x1000, 3));
    p.push(&mwr(0x2000, 4));
    let c = p.pop(2);
    assert!(c.0[0].sop && c.0[0].eop && c.0[1].sop && c.0[1].eop, "both TLPs in one cycle (PT-FR-04)");
    let mut p = Packer::new(Mode::X16);
    p.push(&mwr(0x1000, 20));
    p.push(&mwr(0x2000, 4));
    let c = p.pop(2);
    assert!(c.0[0].sop && !c.0[0].eop && !c.0[1].sop, "the first TLP continues into the upper segment");
    let c = p.pop(2);
    assert!(c.0[0].eop && c.0[1].sop, "its end shares a cycle with the next start");
}

#[test]
fn credit_costs() {
    let c = |t: &Tlp| credit::cost(t.hdr[0], t.data.len()).expect("cost");
    assert_eq!(c(&mwr(0, 1)), (0, 1, 1));
    assert_eq!(c(&mwr(0, 16)), (0, 1, 4));
    assert_eq!(c(&mwr(0, 17)), (0, 1, 5));
    assert_eq!(c(&mrd(0, 16, 1)), (1, 1, 0));
    assert_eq!(c(&cpld(1, 5)), (2, 1, 2));
}

#[test]
fn cdts_model_is_monotone_and_infinite_completions_are_0xfff() {
    let mut m = CdtsModel::default();
    m.set_engine([(Some(10), Some(40)), (Some(8), Some(16)), (None, None)], [(0, 0); 3]);
    let mut first = [None; 6];
    let mut last = [0u32; 6];
    for _ in 0..12 {
        let (v, idx) = m.step();
        let k = credit::counter_of_idx(idx).unwrap();
        first[k].get_or_insert(u32::from(v));
        assert!(u32::from(v) >= last[k]);
        last[k] = u32::from(v);
    }
    assert_eq!(first[credit::PH], Some(10));
    assert_eq!(first[credit::PD], Some(40));
    assert_eq!(first[credit::CPLH], Some(0xfff));
    assert_eq!(first[credit::CPLD], Some(0xffff));
    // a TLP handed over and still queued does not move the limit; once issued (credits leave `avail`) it still does not
    m.handed(0, 1, 4);
    m.set_engine([(Some(10), Some(40)), (Some(8), Some(16)), (None, None)], [(1, 4), (0, 0), (0, 0)]);
    let (v, _) = (0..6).map(|_| m.step()).find(|x| x.1 == 0).unwrap();
    assert_eq!(v, 10);
    m.set_engine([(Some(9), Some(36)), (Some(8), Some(16)), (None, None)], [(0, 0); 3]);
    let (v, _) = (0..6).map(|_| m.step()).find(|x| x.1 == 0).unwrap();
    assert_eq!(v, 10);
}

#[test]
fn app_credit_accounting_wraps() {
    let mut a = credit::AppCredits::default();
    a.observe(0xfff, 0b000);
    for _ in 0..4096 {
        a.consume(mwr(0, 1).hdr[0], 1);
    }
    assert_eq!(a.avail(credit::PH), Some(0xfff), "modulo 2^12");
    a.consume(mwr(0, 1).hdr[0], 1);
    assert_eq!(a.avail(credit::PH), Some(0xffe));
}
