// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The initialization rules of the checker at their limits: the Device Router's first high level (I1), the Broadcast RT interval (I3), the Phase 4 gate (I4), the Table 4-30
//! decision (I5), unknown sideband levels (E1) and a Gen 2 / Gen 3 unit at Gen 4 (E2).
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::line::*;
use usb4_ll::port::decide;
use usb4_ll::sb::*;
use usb4_ll::t::*;

const STEP: u64 = 100 * NS;

#[derive(Clone)]
struct Wave {
    e: Vec<(u64, bool)>,
    /// The level before the first change.
    start: bool,
}

impl Wave {
    fn new(start: bool) -> Wave {
        Wave { e: Vec::new(), start }
    }
    fn level(&self, t: u64) -> bool {
        self.e.iter().rev().find(|x| x.0 <= t).map_or(self.start, |x| x.1)
    }
    fn at(&mut self, t: u64, lvl: bool) {
        self.e.push((t, lvl));
    }
    fn txn(&mut self, t0: u64, bytes: &[u8]) -> u64 {
        let mut t = t0;
        for &b in bytes {
            let mut cur = true;
            let bits: Vec<bool> = std::iter::once(false).chain((0..8).map(|i| (b >> i) & 1 == 1)).chain(std::iter::once(true)).collect();
            for bit in bits {
                if bit != cur {
                    self.e.push((t, bit));
                    cur = bit;
                }
                t += SB_UI_NOM;
            }
        }
        t
    }
}

struct Sim {
    w: [Wave; 2],
    lanes: Vec<(u64, usize, usize, Word)>,
    cfg: CheckCfg,
}

impl Sim {
    fn new(cfg: CheckCfg) -> Sim {
        Sim { w: [Wave::new(true), Wave::new(true)], lanes: Vec::new(), cfg }
    }
    fn run(&self, end: u64) -> Checker {
        let mut chk = Checker::new(self.cfg.clone());
        let mut t = 0;
        while t < end {
            let mut p = [Pins { lane: [Word::EI; 3], sb: Some(self.w[0].level(t)), ssc: false }, Pins { lane: [Word::EI; 3], sb: Some(self.w[1].level(t)), ssc: false }];
            for (lt, d, l, w) in &self.lanes {
                if *lt >= t && *lt < t + STEP {
                    p[*d].lane[*l] = *w;
                }
            }
            chk.feed(t, &p[0], &p[1]);
            t += STEP;
        }
        chk
    }
}

fn cfg(tscale: u64, a_is_dfp: bool) -> CheckCfg {
    CheckCfg { tscale, a_is_dfp, cable_gen3: true, cable_gen4: true, cable_asym: true, tol: 0, ..CheckCfg::default() }
}

fn ids(chk: &Checker) -> BTreeSet<&'static str> {
    chk.rule_ids()
}

#[test]
fn i1_the_device_router_drives_high_only_after_25_us_of_high_sbrx() {
    for a_is_dfp in [true, false] {
        let (dfp, ufp) = if a_is_dfp { (0usize, 1usize) } else { (1, 0) };
        for (delay, bad) in [(T_CONNECT_RX_MIN - STEP, true), (T_CONNECT_RX_MIN, false), (T_CONNECT_RX_MIN + STEP, false), (0, true)] {
            let mut s = Sim::new(cfg(1000, a_is_dfp));
            // both lines start low; the Host side rises at 10 us, the Device side `delay` later
            s.w[dfp] = Wave::new(false);
            s.w[dfp].at(10 * US, true);
            s.w[ufp] = Wave::new(false);
            s.w[ufp].at(10 * US + delay, true);
            let c = s.run(200 * US);
            assert_eq!(ids(&c).contains("U4L-I1"), bad, "dfp is A {a_is_dfp}, delay {delay}: {:?}", ids(&c));
        }
    }
}

#[test]
fn e1_an_unknown_sideband_level() {
    let mut chk = Checker::new(cfg(1000, true));
    let ok = Pins { lane: [Word::EI; 3], sb: Some(true), ssc: false };
    let unk = Pins { lane: [Word::EI; 3], sb: None, ssc: false };
    chk.feed(0, &ok, &ok);
    assert!(!chk.rule_ids().contains("U4L-E1"));
    chk.feed(STEP, &ok, &unk);
    assert!(chk.rule_ids().contains("U4L-E1"));
}

fn bcast(t: &mut Wave, at: u64, b2: u8, b3: u8) -> u64 {
    t.txn(at, &Txn::rt_broadcast(b2, b3).encode())
}

#[test]
fn i3_broadcast_rt_interval_at_the_limits() {
    let c = cfg(10, true);
    let (lo, hi) = (c.scaled(T_LANE_PARAMS_LANEINIT_MIN), c.lane_params_max());
    // the interval is measured from the end of one Transaction to the end of the next, which have the same length: start to start
    for (gap, bad) in [(lo - STEP, true), (lo, false), (hi, false), (hi + STEP, true)] {
        let mut s = Sim::new(c.clone());
        let t1 = 200 * US;
        // phase 3 first: dir 0 reads register 12 of dir 1 (so I2 stays quiet)
        let rd = s.w[0].txn(50 * US, &Txn::at_read(12, 3).encode());
        s.w[1].txn(rd + 5 * US, &Txn::At { stx: stx_at(false), data: vec![12, 3, 1, 0, 0] }.encode());
        bcast(&mut s.w[0], t1, 0x09, 0x23);
        bcast(&mut s.w[0], t1 + gap, 0x09, 0x23);
        let chk = s.run(t1 + gap + 400 * US);
        assert_eq!(ids(&chk).contains("U4L-I3"), bad, "gap {gap} (limits {lo} .. {hi}): {:?}", ids(&chk));
    }
}

fn reg_bytes(v: u32) -> Vec<u8> {
    vec![12, 3, v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// The Broadcast RT parameters a Port with decision `d` sends (4.1.2.4, Tables 4-10 / 4-11).
fn params(d: &usb4_ll::port::Decision) -> (u8, u8) {
    let g = match d.gn {
        Some(Gen::G4) => 4u8,
        Some(Gen::G3) => 2,
        _ => 1,
    };
    let b2 = 0x01 | if d.fec { 0x04 } else { 0 } | if g == 4 { 0 } else { 0x08 };
    let b3 = (g << 4) | ((d.asym == 1) as u8) << 3 | ((d.asym == 2) as u8) << 2 | (d.en[1] as u8) << 1 | d.en[0] as u8;
    (b2, b3)
}

fn link(ra: u32, rb: u32, pa: (u8, u8), pb: (u8, u8), cfg: CheckCfg) -> Checker {
    let mut s = Sim::new(cfg);
    // phase 3: both read register 12 of the other, then the Broadcast RT of phase 4
    let c0 = s.w[0].txn(50 * US, &Txn::at_read(12, 3).encode());
    s.w[1].txn(c0 + 5 * US, &Txn::At { stx: stx_at(false), data: reg_bytes(rb) }.encode());
    let c1 = s.w[1].txn(300 * US, &Txn::at_read(12, 3).encode());
    s.w[0].txn(c1 + 5 * US, &Txn::At { stx: stx_at(false), data: reg_bytes(ra) }.encode());
    bcast(&mut s.w[0], 600 * US, pa.0, pa.1);
    bcast(&mut s.w[1], 700 * US, pb.0, pb.1);
    s.run(900 * US)
}

#[test]
fn i5_the_broadcast_rt_is_the_decision_of_table_4_30_bit_by_bit() {
    let mut x: u64 = 0x1234_5678_9ABC_DEF1;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };
    let mask = lc::EN_REQ_L0 | lc::EN_REQ_L1 | lc::BONDING | lc::GEN3 | lc::RSFEC_G2 | lc::RSFEC_G3 | lc::SB_SUPPORT | lc::GEN4 | lc::ASYM3TX | lc::ASYM3RX | lc::REQ_ASYM_TX | lc::REQ_ASYM_RX;
    let mut seen = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for _ in 0..200 {
        // three of four samples start from a Gen 4 capable Port with both lanes and bonding so that the asymmetric and two-lane decisions occur
        let base = lc::SB_SUPPORT | lc::GEN4 | lc::GEN3 | lc::RSFEC_G3 | lc::EN_REQ_L0 | lc::EN_REQ_L1 | lc::BONDING | lc::ASYM3TX | lc::ASYM3RX;
        let (sa, sb) = (next(), next());
        let ra = (next() as u32 & mask) | lc::SB_SUPPORT | if sa & 3 != 0 { base } else { 0 };
        let rb = (next() as u32 & mask) | lc::SB_SUPPORT | if sb & 3 != 0 { base } else { 0 };
        let c = cfg(1000, true);
        let da = decide(ra, rb, c.cable_gen3, c.cable_gen4, c.cable_asym);
        let db = decide(rb, ra, c.cable_gen3, c.cable_gen4, c.cable_asym);
        seen.0.insert(da.asym);
        seen.1.insert(da.en);
        seen.2.insert(da.fec);
        seen.3.insert(da.gn.map(|g| g as u8));
        let (pa, pb) = (params(&da), params(&db));
        let chk = link(ra, rb, pa, pb, c.clone());
        assert!(!ids(&chk).contains("U4L-I5"), "reg12 {ra:06x} {rb:06x}: the right parameters are flagged: {:?}", chk.violations().iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
        // every parameter bit of either side's Broadcast RT, flipped, is a wrong decision
        for (side, base) in [(0usize, pa), (1, pb)] {
            for bit in 0..8 {
                for byte in 0..2 {
                    let mut p = base;
                    if byte == 0 {
                        // byte 2: only the bits the decision owns (RS-FEC, bit 2) change the verdict here; the others are S9
                        if bit != 2 {
                            continue;
                        }
                        p.0 ^= 1 << bit;
                    } else {
                        p.1 ^= 1 << bit;
                    }
                    let (qa, qb) = if side == 0 { (p, pb) } else { (pa, p) };
                    let chk = link(ra, rb, qa, qb, c.clone());
                    assert!(ids(&chk).contains("U4L-I5"), "reg12 {ra:06x} {rb:06x}: side {side} byte {byte} bit {bit} flipped is not noticed");
                }
            }
        }
    }
    // the sample reaches every kind of decision
    assert!(seen.0.len() >= 3, "asym {:?}", seen.0);
    assert!(seen.1.len() >= 2, "lanes {:?}", seen.1);
    assert!(seen.2.len() == 2, "fec {:?}", seen.2);
    assert!(seen.3.len() >= 3, "gen {:?}", seen.3);
}

#[test]
fn e2_a_gen_2_3_unit_at_gen_4_is_flagged_and_a_gen_4_set_at_gen_3_too() {
    for (sel, unit, id) in [(4u8, Word::blk(Gen::G3, 0, true), "U4L-E2"), (2, Word::set(&[0u8; 28], true), "U4L-E2")] {
        let mut s = Sim::new(cfg(1000, true));
        s.w[0].txn(50 * US, &Txn::at_read(12, 3).encode());
        bcast(&mut s.w[0], 200 * US, if sel == 4 { 0x01 } else { 0x09 }, sel << 4 | 0x03);
        s.lanes.push((400 * US, 0, 0, unit));
        let c = s.run(500 * US);
        assert!(ids(&c).contains(id), "SelectedGen {sel}: {:?}", ids(&c));
    }
}

#[test]
fn i4_the_phase_4_gate_counts_broadcasts_sent_received_and_time() {
    let c = cfg(10, true);
    let min = c.scaled(T_LT_PHASE4_MIN);
    // both lines high from 10 us / 12 us: Phase 2 ends 25 us after the later one
    let p2 = 12 * US + T_CONNECT_RX_MIN;
    let slack = 2 * T_CONNECT_RX_MIN;
    let start_ok = p2 + min - slack;
    for (nb, rxd, start, bad) in [
        (2usize, 1usize, start_ok, false),
        (2, 1, start_ok - STEP, true),
        (3, 2, start_ok, false),
        (1, 1, start_ok + 100 * US, true),
        (2, 0, start_ok + 100 * US, true),
        (1, 0, start_ok + 100 * US, true),
        (3, 1, start_ok + 100 * US, false),
        (2, 2, start_ok + 100 * US, false),
    ] {
        let mut s = Sim::new(c.clone());
        s.w[0] = Wave::new(false);
        s.w[0].at(10 * US, true);
        s.w[1] = Wave::new(false);
        s.w[1].at(12 * US, true);
        for k in 0..nb {
            bcast(&mut s.w[0], 100 * US + k as u64 * 300 * US, 0x09, 0x23);
        }
        for k in 0..rxd {
            bcast(&mut s.w[1], 150 * US + k as u64 * 300 * US, 0x09, 0x23);
        }
        // the first Gen 3 unit of dir 0: the transmitter starts
        s.lanes.push((start, 0, 0, Word::blk(Gen::G3, 0, true)));
        let chk = s.run(start + 100 * US);
        let got = chk.violations().iter().any(|v| v.rule.id() == "U4L-I4");
        assert_eq!(got, bad, "{nb} sent, {rxd} received, start {start} (ok from {start_ok}): {:?}", ids(&chk));
    }
}
