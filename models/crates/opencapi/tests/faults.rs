// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault isolation: every fault knob of the endpoint models is caught by exactly its own rule and no other (never by a timeout), a clean run has no report,
//! and every rule has a knob. The rule to scenario table is an exhaustive match: adding a rule without a scenario does not compile.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

mod common;
use common::dump;
use opencapi::chk::ChkCfg;
use opencapi::ep::{Cfg, Fault};
use opencapi::flit::*;
use opencapi::link::*;
use opencapi::pm::Width;
use opencapi::rules::Rule;
use periph::Ps;

struct Sc {
    cat: Cat,
    fault: Fault,
    side: usize,
    /// the other side gets the same fault (FwdProgress)
    both: bool,
    /// set the knob before training (training faults) or after it
    early: bool,
    slots: u64,
    hits: [Vec<u64>; 2],
    traffic: usize,
    data_max: usize,
    short: bool,
    pm: bool,
    dead1: bool,
    depth: usize,
    /// every frame has `data_max` data flits
    fixed: bool,
    /// power management / recalibration scenario (see `run_pm`), 0: none
    pmx: u8,
}

fn sc(cat: Cat, fault: Fault, side: usize) -> Sc {
    Sc { cat, fault, side, both: false, early: false, slots: 500, hits: [vec![], vec![]], traffic: 0, data_max: 4, short: false, pm: false, dead1: false, depth: 128, fixed: false, pmx: 0 }
}

fn scenario(r: Rule) -> Sc {
    let t = |mut s: Sc| {
        s.early = true;
        s.slots = 3500;
        s
    };
    let traf = |mut s: Sc, n: usize| {
        s.traffic = n;
        s
    };
    let hit = |mut s: Sc, d: usize, h: u64| {
        s.hits[d] = vec![h];
        s
    };
    match r {
        Rule::Crc => traf(sc(Cat::Dl40, Fault::Crc, 0), 30),
        Rule::RunLen => traf(sc(Cat::Dl40, Fault::RunLen, 0), 30),
        Rule::Frame => traf(sc(Cat::Dl40, Fault::Frame, 0), 30),
        Rule::Stall => traf(sc(Cat::Dl30, Fault::Stall, 0), 30),
        Rule::ShortFlit => traf(sc(Cat::Dl31, Fault::ShortFlit, 0), 30),
        Rule::ShortPrefix => {
            let mut s = hit(traf(sc(Cat::Dl31, Fault::ShortPrefix, 1), 30), 0, 40);
            s.short = true;
            s
        }
        Rule::ReplayMin => hit(traf(sc(Cat::Dl40, Fault::ReplayMin, 1), 30), 0, 40),
        Rule::ReplayLast => hit(traf(sc(Cat::Dl40, Fault::ReplayLast, 1), 30), 0, 40),
        Rule::ReplayStartSeq => hit(traf(sc(Cat::Dl30, Fault::ReplayStartSeq, 1), 30), 0, 40),
        Rule::PrevRunLen => hit(traf(sc(Cat::Dl40, Fault::PrevRunLen, 1), 30), 0, 40),
        Rule::AckOver => traf(sc(Cat::Dl40, Fault::AckOver, 0), 30),
        Rule::AckLate => {
            let mut s = traf(sc(Cat::Dl40, Fault::AckLate, 0), 12);
            s.slots = 500;
            s
        }
        Rule::AckSeq => {
            let mut s = sc(Cat::Dl31, Fault::AckSeq, 0);
            s.early = true;
            s.slots = 2500;
            s
        }
        Rule::ReplayData => hit(traf(sc(Cat::Dl40, Fault::ReplayData, 0), 30), 0, 40),
        Rule::NackStart => hit(traf(sc(Cat::Dl40, Fault::NackStart, 1), 30), 0, 40),
        Rule::NackSpurious => traf(sc(Cat::Dl40, Fault::NackSpurious, 1), 30),
        Rule::ReplayAnswer => hit(traf(sc(Cat::Dl40, Fault::ReplayAnswer, 0), 30), 0, 40),
        Rule::FwdProgress => {
            let mut s = traf(sc(Cat::Dl40, Fault::FwdProgress, 0), 30);
            s.both = true;
            s.dead1 = true;
            s.slots = 30_000;
            s
        }
        Rule::BufFull => {
            let mut s = traf(sc(Cat::Dl40, Fault::BufFull, 0), 20);
            s.data_max = 7;
            s.fixed = true;
            s.depth = 8;
            s
        }
        Rule::TrOrder => t(sc(Cat::Dl40, Fault::TrOrder, 0)),
        Rule::PatB => t(sc(Cat::Dl30, Fault::PatB, 1)),
        Rule::PatTime => t(sc(Cat::Dl31, Fault::PatTime, 0)),
        Rule::Sync => t(sc(Cat::Dl40, Fault::Sync, 1)),
        Rule::TsFormat => t(sc(Cat::Dl31, Fault::TsFormat, 0)),
        Rule::Deskew => t(sc(Cat::Dl30, Fault::Deskew, 1)),
        Rule::DeskewFields => t(sc(Cat::Dl40, Fault::DeskewFields, 1)),
        Rule::Ts1Exit => t(sc(Cat::Dl40, Fault::Ts1Exit, 1)),
        Rule::Ts2Exit => t(sc(Cat::Dl31, Fault::Ts2Exit, 0)),
        Rule::Ts3Exit => t(sc(Cat::Dl40, Fault::Ts3Exit, 1)),
        Rule::GoodLane => t(sc(Cat::Dl30, Fault::GoodLane, 0)),
        Rule::Version => {
            let mut s = t(sc(Cat::Dl40, Fault::Version, 1));
            s.depth = 0;
            s
        }
        Rule::PmCode => {
            let mut s = sc(Cat::Dl31, Fault::PmCode, 0);
            s.pm = true;
            s
        }
        Rule::PmSeq => {
            let mut s = sc(Cat::Dl31, Fault::PmSeq, 1);
            s.pm = true;
            s
        }
        Rule::Recal => sc(Cat::Dl31, Fault::Recal, 1),
        Rule::PmDead => pmx(Fault::PmDead, 0, 1, 700),
        Rule::PmInit => pmx(Fault::PmInit, 1, 2, 700),
        Rule::PmEcho => pmx(Fault::PmEcho, 1, 3, 700),
        Rule::RecalSeq => pmx(Fault::RecalSeq, 0, 4, 2500),
        Rule::RecalLane => pmx(Fault::RecalLane, 0, 5, 800),
        Rule::PmRecalExcl => pmx(Fault::PmRecalExcl, 0, 6, 1800),
    }
}

fn pmx(fault: Fault, side: usize, x: u8, slots: u64) -> Sc {
    let mut s = sc(Cat::Dl31, fault, side);
    s.pmx = x;
    s.slots = slots;
    s
}

/// Power management and recalibration scenarios: both endpoints run the procedures of `pm.rs`, the checker has them enabled. 1: width change full to half (dead cycles),
/// 2: nothing is requested (the device may not start one), 3: width change (the device answers), 4: recalibrations, 5: the first idle Recal Info, 6: half width, then a wake
/// (full width) while the recalibration timer expires.
fn run_pm(s: &Sc, fault: Fault) -> Link {
    let mut h = Cfg::new(Cat::Dl31, true);
    let mut d = Cfg::new(Cat::Dl31, false);
    h.pm_enabled = true;
    d.pm_enabled = true;
    let recal = matches!(s.pmx, 4..=6);
    if recal {
        h.recal_period = Some(400 * SLOT_PS);
        d.recal_period = Some(400 * SLOT_PS);
    }
    let mut cc = ChkCfg::new(Cat::Dl31);
    cc.pm_enabled = true;
    cc.recal = recal;
    let mut l = Link::with(h, d, cc);
    l.ep[0].pmf.next_cal = u64::MAX / 2;
    l.train(5_000_000);
    let t0 = l.now();
    l.knob(s.side, fault, t0 + 20 * SLOT_PS);
    l.ep[0].pmf.next_cal = t0 + if s.pmx == 6 { 330 * SLOT_PS } else { 50 * SLOT_PS };
    match s.pmx {
        1 | 3 => {
            l.run_until(t0 + 30 * SLOT_PS);
            assert!(l.ep[0].pmf.request(Width::Half));
        }
        6 => {
            l.run_until(t0 + 30 * SLOT_PS);
            assert!(l.ep[0].pmf.request(Width::Half));
            l.run_until(t0 + 120 * SLOT_PS);
            assert!(l.ep[0].pmf.request(Width::Full));
        }
        _ => {}
    }
    l.run_until(t0 + s.slots * SLOT_PS);
    l
}

fn run(s: &Sc, fault: Fault) -> Link {
    if s.pmx != 0 {
        return run_pm(s, fault);
    }
    let mut h = Cfg::new(s.cat, true);
    let mut d = Cfg::new(s.cat, false);
    if s.depth == 0 {
        // the Version scenario: host 0 and endpoint 3 do not interoperate (DL 4.0 row of Table 8-2 has no V3 for host 0)
        h.version = 0;
        d.version = 3;
    } else {
        h.buf_depth = s.depth;
        d.buf_depth = s.depth;
    }
    h.short_idle = s.short;
    d.short_idle = s.short;
    let mut cc = ChkCfg::new(s.cat);
    cc.pm_enabled = s.pm;
    let mut l = Link::with(h, d, cc);
    if s.early {
        l.knob(s.side, fault, 0);
    } else {
        l.train(5_000_000);
    }
    let t0 = l.now();
    if !s.early {
        // power management messages start at t0, the fault 50 slots later
        l.knob(s.side, fault, t0 + if s.pm { 50 * SLOT_PS } else { 0 });
        if s.both {
            l.knob(1 - s.side, fault, t0);
        }
        if s.pm {
            l.ep[0].pm = 3;
            l.ep[1].pm = 3;
        }
    }
    for i in 0..s.traffic {
        let (a, b) = if s.fixed { (s.data_max, s.data_max) } else { (i % (s.data_max + 1), (i + 2) % (s.data_max + 1)) };
        l.submit(0, test_frame(i as u8 + 1, a));
        l.submit(1, test_frame(i as u8 + 100, b));
    }
    if s.dead1 {
        l.dead_after[1] = Some(t0 + 100 * SLOT_PS);
        l.dead_until[1] = t0 + 50_000_000 + 100 * SLOT_PS;
    }
    for d in 0..2 {
        l.hit_flits[d] = s.hits[d].iter().map(|x| x + 20).collect();
    }
    let end: Ps = t0 + s.slots * SLOT_PS;
    l.run_until(end);
    l
}

#[test]
fn every_rule_has_a_scenario_and_its_fault_is_caught_by_exactly_that_rule() {
    let mut n = 0;
    for r in Rule::ALL.iter().copied() {
        let s = scenario(r);
        let l = run(&s, s.fault);
        assert_eq!(l.chk.rules(), vec![r], "{r:?} ({}): {}", r.id(), dump(&l.chk));
        n += 1;
    }
    assert_eq!(n, Rule::ALL.len());
    eprintln!("fault isolation: {n} faults, each caught by exactly its rule");
}

#[test]
fn the_same_scenarios_are_clean_without_the_fault() {
    for r in Rule::ALL.iter().copied() {
        let s = scenario(r);
        if s.depth == 0 {
            continue;
        }
        let l = run(&s, Fault::None);
        assert!(l.chk.violations().is_empty(), "{r:?} without its fault: {}", dump(&l.chk));
    }
}

#[test]
fn every_fault_is_distinct() {
    let mut f: Vec<String> = Rule::ALL.iter().map(|r| format!("{:?}", scenario(*r).fault)).collect();
    let n = f.len();
    f.sort();
    f.dedup();
    assert_eq!(f.len(), n);
}
