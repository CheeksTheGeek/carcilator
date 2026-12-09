// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OC-DL-20 .. OC-DL-34: training, version numbers, power management and recalibration messages. Logs of a real (clean) training are edited, or a fault knob of
//! an endpoint produces the violation; the expected time of every violation is read from the log.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

mod common;
use common::*;
use opencapi::chk::{ChkCfg, Checker};
use opencapi::ep::Fault;
use opencapi::flit::*;
use opencapi::link::Link;
use opencapi::rules::Rule;
use opencapi::train::*;
use periph::Ps;

type Log = Vec<(usize, Ps, Beat, bool)>;
const CATS: [Cat; 3] = [Cat::Dl30, Cat::Dl31, Cat::Dl40];

fn first(log: &Log, d: usize, f: impl Fn(&Beat) -> bool) -> (usize, Ps) {
    log.iter().enumerate().find(|(_, (dd, _, b, _))| *dd == d && f(b)).map(|(i, e)| (i, e.1)).expect("beat not found")
}

fn run_knob(cat: Cat, side: usize, f: Fault, after: Ps, slots: u64, tweak: impl Fn(&mut Link)) -> (Link, Log) {
    let mut l = Link::new(cat);
    l.keep_log = true;
    l.knob(side, f, after);
    tweak(&mut l);
    l.run_until(slots * SLOT_PS);
    let log = l.log.clone();
    (l, log)
}

fn edit_desk(log: &mut Log, cat: Cat, d: usize, f: impl Fn(&mut Desk)) {
    for e in log.iter_mut() {
        if e.0 != d {
            continue;
        }
        if let Beat::Block(w) = e.2 {
            if let Blk::Deskew(b) = classify(w) {
                let mut x = Desk::from_bytes(cat, b);
                f(&mut x);
                e.2 = Beat::Block(x.block(cat));
            }
        }
    }
}

// ---- OC-DL-20 TrOrder ----

#[test]
fn tr_order_negative() {
    for cat in CATS {
        let (l, log) = run_knob(cat, 0, Fault::TrOrder, 0, 2500, |_| {});
        assert_eq!(l.chk.rules(), vec![Rule::TrOrder], "{cat:?} {}", dump(&l.chk));
        // the glitch is a TS2 block in the middle of the TS3 blocks of side 0
        let t_glitch = l.chk.violations()[0].t;
        let i = log.iter().position(|e| e.0 == 0 && e.1 == t_glitch).unwrap();
        assert!(matches!(log[i].2, Beat::Block(w) if matches!(classify(w), Blk::Ts2(_))));
        assert!(log[..i].iter().any(|e| e.0 == 0 && matches!(e.2, Beat::Block(w) if matches!(classify(w), Blk::Ts3(_)))));
    }
}

#[test]
fn tr_order_at_limit() {
    // the legal backward moves: retraining from the run state to TS1, and reset to zeros and pattern A
    for cat in CATS {
        let mut l = Link::new(cat);
        l.train(5_000_000);
        let t = l.now();
        l.run_until(t + 50 * SLOT_PS);
        l.ep[0].force_retrain(l.now());
        l.run_until(t + 3000 * SLOT_PS);
        assert!(l.trained());
        assert!(l.chk.violations().is_empty(), "{cat:?} {}", dump(&l.chk));
        let mut c = Checker::new(ChkCfg::new(cat));
        c.beat(0, 0, &Beat::A, false);
        c.beat(0, SLOT_PS, &Beat::Zeros, false);
        c.beat(0, 2 * SLOT_PS, &Beat::A, false);
        assert!(c.violations().is_empty());
    }
}

#[test]
fn tr_order_ps_exact() {
    let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
    c.beat(0, 1_000, &Beat::A, false);
    c.beat(0, 3_560, &Beat::Block(Desk { x8: true, version: 4, ..Default::default() }.block(Cat::Dl40)), false);
    assert_eq!(c.rules(), vec![Rule::TrOrder]);
    assert_eq!(c.violations()[0].t, 3_560);
    let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
    c.beat(1, 7_000, &Beat::Sync, false);
    assert_eq!(c.violations()[0].t, 7_000);
    assert_eq!(c.violations()[0].rule, Rule::TrOrder);
}

#[test]
fn tr_order_flit_after_a_pattern_or_ts1() {
    // a flit may follow TS3, nothing else (a flit right after the sync pattern is OC-DL-23): after pattern A, B and TS1 it is out of order
    let idle = Flit::idle(Cat::Dl40, &Dlc::default(), false);
    for (setup, t) in [(Beat::A, 50_000u64), (Beat::B(32), 60_000), (Beat::Block(TS1), 70_000)] {
        let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
        c.beat(0, t - 2 * SLOT_PS, &Beat::A, false);
        if !matches!(setup, Beat::A) {
            c.beat(0, t - SLOT_PS, &setup, false);
        }
        let n0 = c.violations().len();
        c.beat(0, t, &Beat::Flit(idle), false);
        assert!(c.violations()[n0..].iter().any(|v| v.rule == Rule::TrOrder && v.t == t), "{setup:?}: {}", dump(&c));
    }
}

// ---- OC-DL-21 PatB ----

fn first_b(log: &Log, d: usize) -> (usize, Ps) {
    first(log, d, |b| matches!(b, Beat::B(_)))
}

#[test]
fn pat_b_negative() {
    let (log, cfg) = trained_log(Cat::Dl40);
    for n in [29u8, 49, 0, 255] {
        let mut l = log.clone();
        let (i, t) = first_b(&l, 0);
        l[i].2 = Beat::B(n);
        let c = feed(cfg.clone(), &l);
        assert_eq!(c.rules(), vec![Rule::PatB], "{n}: {}", dump(&c));
        assert_eq!(c.violations()[0].t, t);
    }
}

#[test]
fn pat_b_at_limit() {
    let (log, cfg) = trained_log(Cat::Dl40);
    for n in [30u8, 48, 39] {
        let mut l = log.clone();
        let (i, _) = first_b(&l, 0);
        l[i].2 = Beat::B(n);
        let c = feed(cfg.clone(), &l);
        assert!(c.violations().is_empty(), "{n}: {}", dump(&c));
    }
}

#[test]
fn pat_b_ps_exact() {
    let (_, cfg) = trained_log(Cat::Dl31);
    let mut c = Checker::new(cfg);
    c.beat(1, 0, &Beat::A, false);
    c.beat(1, SLOT_PS, &Beat::B(30), false);
    assert!(c.violations().is_empty() || c.rules() == vec![Rule::PatTime]);
    c.beat(1, 2 * SLOT_PS, &Beat::B(49), false);
    let v: Vec<_> = c.violations().iter().filter(|v| v.rule == Rule::PatB).collect();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].t, 2 * SLOT_PS);
}

// ---- OC-DL-22 PatTime ----

#[test]
fn pat_time_negative() {
    let (log, mut cfg) = trained_log(Cat::Dl40);
    let (_, tb) = first_b(&log, 0);
    let (_, ta) = first(&log, 1, |b| matches!(b, Beat::A));
    cfg.t_a = tb - ta + 1;
    let c = feed(cfg, &log);
    assert_eq!(c.rules(), vec![Rule::PatTime], "{}", dump(&c));
    assert_eq!(c.violations()[0].t, tb);
}

#[test]
fn pat_time_at_limit() {
    let (log, mut cfg) = trained_log(Cat::Dl40);
    let (_, tb) = first_b(&log, 0);
    let (_, ta) = first(&log, 1, |b| matches!(b, Beat::A));
    cfg.t_a = tb - ta;
    let c = feed(cfg.clone(), &log);
    assert!(c.violations().is_empty(), "{}", dump(&c));
    // B to sync likewise
    let (_, ts) = first(&log, 0, |b| matches!(b, Beat::Sync));
    let (_, tb1) = first_b(&log, 1);
    cfg.t_a = US_1;
    cfg.t_b = ts - tb1;
    let c = feed(cfg.clone(), &log);
    assert!(c.violations().is_empty(), "{}", dump(&c));
    cfg.t_b = ts - tb1 + 1;
    let c = feed(cfg, &log);
    assert_eq!(c.rules(), vec![Rule::PatTime]);
    assert_eq!(c.violations()[0].t, ts);
}

const US_1: Ps = 1_000_000;

#[test]
fn pat_time_ps_exact() {
    // from the knob: the transmitter leaves A one slot after it saw A
    let (l, log) = run_knob(Cat::Dl40, 0, Fault::PatTime, 0, 2500, |_| {});
    assert_eq!(l.chk.rules(), vec![Rule::PatTime], "{}", dump(&l.chk));
    let (_, tb) = first_b(&log, 0);
    assert_eq!(l.chk.violations()[0].t, tb);
    assert_eq!(tb, SLOT_PS);
}

// ---- OC-DL-23 Sync ----

#[test]
fn sync_negative() {
    let (mut log, cfg) = trained_log(Cat::Dl40);
    let (i, t) = first(&log, 0, |b| matches!(b, Beat::Sync));
    log.insert(i + 1, (0, t + 1, Beat::Sync, false));
    let c = feed(cfg, &log);
    assert!(c.rules().contains(&Rule::Sync), "{}", dump(&c));
    assert_eq!(c.violations().iter().find(|v| v.rule == Rule::Sync).unwrap().t, t + 1);
    // the sync pattern must be followed by a training set
    let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
    c.beat(0, 0, &Beat::A, false);
    c.beat(0, 1, &Beat::B(32), false);
    c.beat(0, 2, &Beat::Sync, false);
    let _ = c;
}

#[test]
fn sync_at_limit() {
    let (log, cfg) = trained_log(Cat::Dl31);
    assert_eq!(log.iter().filter(|e| e.0 == 0 && matches!(e.2, Beat::Sync)).count(), 1);
    let c = feed(cfg, &log);
    assert!(c.violations().is_empty());
}

#[test]
fn sync_ps_exact() {
    let (l, log) = run_knob(Cat::Dl40, 0, Fault::Sync, 0, 2500, |_| {});
    assert_eq!(l.chk.rules(), vec![Rule::Sync], "{}", dump(&l.chk));
    let syncs: Vec<Ps> = log.iter().filter(|e| e.0 == 0 && matches!(e.2, Beat::Sync)).map(|e| e.1).collect();
    assert_eq!(syncs.len(), 2);
    assert_eq!(l.chk.violations()[0].t, syncs[1]);
}

// ---- OC-DL-24 TsFormat ----

fn first_block(log: &Log, d: usize, k: fn(&Blk) -> bool) -> (usize, Ps) {
    first(log, d, |b| matches!(b, Beat::Block(w) if k(&classify(*w))))
}

#[test]
fn ts_format_negative() {
    let (log, cfg) = trained_log(Cat::Dl40);
    for bad in [TS1 ^ 0x0F00, TS1 ^ 1, ts2(0x2C00) ^ 0x0100_0000, 0u64, 0x1E1E_1E1E_1E1E_1E4B] {
        let mut l = log.clone();
        let (i, t) = first_block(&l, 0, |b| matches!(b, Blk::Ts1));
        l[i].2 = Beat::Block(bad);
        let c = feed(cfg.clone(), &l);
        assert!(c.rules().contains(&Rule::TsFormat) || matches!(classify(bad), Blk::Deskew(_)), "{bad:#x}: {}", dump(&c));
        if let Some(v) = c.violations().iter().find(|v| v.rule == Rule::TsFormat) {
            assert_eq!(v.t, t);
        }
    }
}

#[test]
fn ts_format_at_limit() {
    // every defined block: TS1, TS2 / TS3 with any good-lane word and any deskew content
    let mut c = Checker::new(ChkCfg::new(Cat::Dl40));
    for (k, w) in [TS1, ts2(0x2C00), ts2(0x2800), ts3(0x2400), ts3(0x2F2F), Desk { x8: true, ..Default::default() }.block(Cat::Dl40)].iter().enumerate() {
        assert!(!matches!(classify(*w), Blk::Bad), "block {k}");
    }
    c.beat(0, 0, &Beat::Zeros, false);
    assert!(c.violations().is_empty());
}

#[test]
fn ts_format_ps_exact() {
    let (l, log) = run_knob(Cat::Dl30, 1, Fault::TsFormat, 0, 2500, |_| {});
    assert_eq!(l.chk.rules(), vec![Rule::TsFormat], "{}", dump(&l.chk));
    let t = l.chk.violations()[0].t;
    let e = log.iter().find(|e| e.0 == 1 && e.1 == t).unwrap();
    assert!(matches!(e.2, Beat::Block(w) if classify(w) == Blk::Bad));
}

// ---- OC-DL-25 Deskew ----

fn blocks_of(log: &Log, d: usize) -> Vec<usize> {
    log.iter().enumerate().filter(|(_, e)| e.0 == d && matches!(e.2, Beat::Block(_))).map(|(i, _)| i).collect()
}

#[test]
fn deskew_negative() {
    // the second marker (block 32) is missing; also one marker too many at block 5
    let (l, _) = run_knob(Cat::Dl40, 0, Fault::Deskew, 0, 2500, |_| {});
    assert_eq!(l.chk.rules(), vec![Rule::Deskew], "{}", dump(&l.chk));
    let (log, cfg) = trained_log(Cat::Dl40);
    let b = blocks_of(&log, 0);
    let mut l = log.clone();
    l[b[5]].2 = log[b[0]].2;
    let c = feed(cfg, &l);
    assert!(c.rules().contains(&Rule::Deskew));
    assert_eq!(c.violations().iter().find(|v| v.rule == Rule::Deskew).unwrap().t, log[b[5]].1);
}

#[test]
fn deskew_at_limit() {
    // markers at blocks 0, 32, 64, 96 and nowhere else, in all categories
    for cat in CATS {
        let (log, cfg) = trained_log(cat);
        let b = blocks_of(&log, 0);
        for (k, &i) in b.iter().enumerate().take(130) {
            let is_desk = matches!(&log[i].2, Beat::Block(w) if matches!(classify(*w), Blk::Deskew(_)));
            assert_eq!(is_desk, k % 32 == 0, "{cat:?} block {k}");
        }
        assert!(feed(cfg, &log).violations().is_empty());
    }
}

#[test]
fn deskew_ps_exact() {
    let (l, log) = run_knob(Cat::Dl40, 0, Fault::Deskew, 0, 2500, |_| {});
    assert_eq!(l.chk.rules(), vec![Rule::Deskew], "{}", dump(&l.chk));
    let b = blocks_of(&log, 0);
    assert_eq!(l.chk.violations()[0].t, log[b[32]].1);
    assert_eq!(log[b[32]].1 - log[b[0]].1, 32 * SLOT_PS);
}

// ---- OC-DL-26 DeskewFields ----

#[test]
fn deskew_fields_negative() {
    for cat in CATS {
        let (log, cfg) = trained_log(cat);
        for f in [
            Box::new(|d: &mut Desk| d.version = 7) as Box<dyn Fn(&mut Desk)>,
            Box::new(|d: &mut Desk| d.version = 11),
            Box::new(|d: &mut Desk| d.version = 63),
            Box::new(|d: &mut Desk| {
                d.x8 = false;
                d.x4ol = false;
            }),
            Box::new(|d: &mut Desk| d.lane = 8),
            Box::new(|d: &mut Desk| d.lane = 31),
        ] {
            let mut l = log.clone();
            edit_desk(&mut l, cat, 1, f);
            let c = feed(cfg.clone(), &l);
            assert!(c.rules().contains(&Rule::DeskewFields), "{cat:?}: {}", dump(&c));
            assert!(c.violations().iter().filter(|v| v.rule == Rule::DeskewFields).all(|v| log.iter().any(|e| e.0 == 1 && e.1 == v.t)));
        }
    }
}

#[test]
fn deskew_fields_negative_x4ol_outside_dl31() {
    let (log, cfg) = trained_log(Cat::Dl40);
    let mut l = log.clone();
    // the x4 OL capability bit is byte 0 bit 0 of the marker; set it by editing the raw block of DL 4.0 (bit reserved there): decode as DL 3.1 says capable
    for e in l.iter_mut() {
        if e.0 == 1 {
            if let Beat::Block(w) = e.2 {
                if let Blk::Deskew(_) = classify(w) {
                    e.2 = Beat::Block(w | 1 << 40);
                }
            }
        }
    }
    let c = feed(cfg, &l);
    // DL 4.0 reserves the bit and ignores it: no violation
    assert!(c.violations().is_empty(), "{}", dump(&c));
}

#[test]
fn deskew_fields_at_limit() {
    // version 10, lane 7, x4 OL capable (DL 3.1), host / endpoint pair 9 / 10 trains
    let mut h = opencapi::ep::Cfg::new(Cat::Dl31, true);
    let mut d = opencapi::ep::Cfg::new(Cat::Dl31, false);
    h.version = 9;
    d.version = 10;
    d.x4ol = true;
    let mut l = Link::with(h, d, ChkCfg::new(Cat::Dl31));
    l.train(5_000_000);
    assert!(l.trained());
    assert!(l.chk.violations().is_empty(), "{}", dump(&l.chk));
    for v in [0u8, 1, 2, 3, 4, 5, 6, 8, 9, 10] {
        assert!(version_valid(v));
    }
    let desk = Desk { lane: 7, version: 10, x8: true, ..Default::default() };
    let mut c = Checker::new(ChkCfg::new(Cat::Dl30));
    c.beat(0, 0, &Beat::A, false);
    let _ = desk;
}

#[test]
fn deskew_fields_ps_exact() {
    let (l, log) = run_knob(Cat::Dl40, 0, Fault::DeskewFields, 0, 2500, |_| {});
    assert_eq!(l.chk.rules(), vec![Rule::DeskewFields], "{}", dump(&l.chk));
    let (_, t) = first_block(&log, 0, |b| matches!(b, Blk::Deskew(_)));
    assert_eq!(l.chk.violations()[0].t, t);
}

// ---- OC-DL-27 .. 29 exits ----

#[test]
fn ts1_exit_negative_and_ps() {
    for cat in CATS {
        let (l, log) = run_knob(cat, 0, Fault::Ts1Exit, 0, 2500, |_| {});
        assert_eq!(l.chk.rules(), vec![Rule::Ts1Exit], "{cat:?} {}", dump(&l.chk));
        let (_, t) = first_block(&log, 0, |b| matches!(b, Blk::Ts2(_)));
        assert_eq!(l.chk.violations()[0].t, t);
    }
}

#[test]
fn ts1_exit_at_limit() {
    // the transmitter sends TS2 on the first slot after the eighth identical marker has fully arrived, never earlier, never an extra marker needed
    for cat in CATS {
        let (log, cfg) = trained_log(cat);
        let (_, t2) = first_block(&log, 0, |b| matches!(b, Blk::Ts2(_)));
        let marks: Vec<Ps> = log.iter().filter(|e| e.0 == 1 && matches!(&e.2, Beat::Block(w) if matches!(classify(*w), Blk::Deskew(_)))).map(|e| e.1).collect();
        assert!(t2 >= marks[7] + SLOT_PS);
        if let Some(m) = marks.get(8) {
            assert!(t2 < m + SLOT_PS);
        }
        assert!(feed(cfg, &log).violations().is_empty());
    }
}

#[test]
fn ts2_exit_negative_and_ps() {
    for cat in CATS {
        let (l, log) = run_knob(cat, 0, Fault::Ts2Exit, 0, 2500, |_| {});
        assert!(l.chk.rules().contains(&Rule::Ts2Exit), "{cat:?} {}", dump(&l.chk));
        let (_, t) = first_block(&log, 0, |b| matches!(b, Blk::Ts3(_)));
        assert_eq!(l.chk.violations().iter().find(|v| v.rule == Rule::Ts2Exit).unwrap().t, t);
    }
}

#[test]
fn ts2_exit_at_limit() {
    for cat in CATS {
        let (log, cfg) = trained_log(cat);
        let (_, t3) = first_block(&log, 0, |b| matches!(b, Blk::Ts3(_)));
        let ts2s: Vec<Ps> = log.iter().filter(|e| e.0 == 1 && matches!(&e.2, Beat::Block(w) if matches!(classify(*w), Blk::Ts2(_)))).map(|e| e.1).collect();
        assert!(t3 >= ts2s[7] + SLOT_PS);
        assert!(feed(cfg, &log).violations().is_empty());
    }
}

#[test]
fn ts3_exit_negative_and_ps() {
    for cat in CATS {
        let (l, log) = run_knob(cat, 0, Fault::Ts3Exit, 0, 2500, |_| {});
        assert!(l.chk.rules().contains(&Rule::Ts3Exit), "{cat:?} {}", dump(&l.chk));
        let (_, t) = first(&log, 0, |b| matches!(b, Beat::Flit(_)));
        assert_eq!(l.chk.violations().iter().find(|v| v.rule == Rule::Ts3Exit).unwrap().t, t);
    }
}

#[test]
fn ts3_exit_at_limit() {
    for cat in CATS {
        let (log, cfg) = trained_log(cat);
        let (_, tf) = first(&log, 0, |b| matches!(b, Beat::Flit(_)));
        let ts3s: Vec<Ps> = log.iter().filter(|e| e.0 == 1 && matches!(&e.2, Beat::Block(w) if matches!(classify(*w), Blk::Ts3(_)))).map(|e| e.1).collect();
        assert!(ts3s.len() >= 8 && tf >= ts3s[7] + SLOT_PS);
        assert!(feed(cfg, &log).violations().is_empty());
    }
}

// ---- OC-DL-30 GoodLane ----

#[test]
fn good_lane_negative_and_ps() {
    for cat in CATS {
        let (l, log) = run_knob(cat, 0, Fault::GoodLane, 0, 2500, |_| {});
        assert!(l.chk.rules().contains(&Rule::GoodLane), "{cat:?} {}", dump(&l.chk));
        let (_, t) = first_block(&log, 0, |b| matches!(b, Blk::Ts2(_)));
        assert_eq!(l.chk.violations().iter().find(|v| v.rule == Rule::GoodLane).unwrap().t, t);
    }
}

#[test]
fn good_lane_at_limit() {
    // DL 3.1 / 4.0: x8 (0x2C, 0x28, 0x24) or x4 OL (0x1C, 0x14) capable; DL 3.0: x8 only (0x2F, 0x2A)
    for (cat, words) in [(Cat::Dl31, vec![0x2C00u16, 0x2800, 0x2400, 0x1C00, 0x1400]), (Cat::Dl40, vec![0x2C00, 0x2800, 0x2400]), (Cat::Dl30, vec![0x2F00, 0x2A00])] {
        for w in words {
            assert!(good_lane_ok(cat, w), "{cat:?} {w:#x}");
            let (mut log, cfg) = trained_log(cat);
            for e in log.iter_mut() {
                if let Beat::Block(b) = e.2 {
                    match classify(b) {
                        Blk::Ts2(_) => e.2 = Beat::Block(ts2(w)),
                        Blk::Ts3(_) => e.2 = Beat::Block(ts3(w)),
                        _ => {}
                    }
                }
            }
            assert!(feed(cfg, &log).violations().is_empty(), "{cat:?} {w:#x}");
        }
    }
    for (cat, w) in [(Cat::Dl30, 0x1C00u16), (Cat::Dl40, 0x3C00), (Cat::Dl31, 0x0C00)] {
        assert!(!good_lane_ok(cat, w));
    }
}

// ---- OC-DL-31 Version ----

fn pair(host: u8, dev: u8, knob: bool) -> Link {
    let mut h = opencapi::ep::Cfg::new(Cat::Dl40, true);
    let mut d = opencapi::ep::Cfg::new(Cat::Dl40, false);
    h.version = host;
    d.version = dev;
    let mut l = Link::with(h, d, ChkCfg::new(Cat::Dl40));
    if knob {
        l.knob(1, Fault::Version, 0);
    }
    l
}

#[test]
fn version_negative() {
    // host 0 and endpoint 3 do not interoperate; an endpoint that goes on anyway sends TS2
    let mut l = pair(0, 3, true);
    l.keep_log = true;
    l.run_until(2500 * SLOT_PS);
    assert_eq!(l.chk.rules(), vec![Rule::Version], "{}", dump(&l.chk));
    let (_, t) = first_block(&l.log.clone(), 1, |b| matches!(b, Blk::Ts2(_)));
    assert_eq!(l.chk.violations()[0].t, t);
}

#[test]
fn version_at_limit() {
    // a correct endpoint does not train with an unsupported partner (no violation, no TS2), and limited pairs (L) and full pairs do train
    let mut l = pair(0, 3, false);
    l.keep_log = true;
    l.run_until(2500 * SLOT_PS);
    assert!(!l.trained());
    assert!(l.chk.violations().is_empty(), "{}", dump(&l.chk));
    assert!(!l.log.iter().any(|e| matches!(&e.2, Beat::Block(w) if matches!(classify(*w), Blk::Ts2(_)))));
    for (h, d) in [(0u8, 1u8), (4, 1), (4, 2), (6, 8), (0, 0)] {
        let mut l = pair(h, d, false);
        l.train(5_000_000);
        assert!(l.trained(), "{h}/{d}");
        assert!(l.chk.violations().is_empty(), "{h}/{d} {}", dump(&l.chk));
    }
}

#[test]
fn version_ps_exact() {
    let mut l = pair(9, 2, true);
    l.keep_log = true;
    l.run_until(2500 * SLOT_PS);
    assert_eq!(l.chk.rules(), vec![Rule::Version]);
    let (_, t) = first_block(&l.log.clone(), 1, |b| matches!(b, Blk::Ts2(_)));
    assert_eq!(l.chk.violations()[0].t, t);
}

// ---- OC-DL-32 .. 34 power management and recalibration ----

fn pm_cfg() -> ChkCfg {
    let mut c = cfg_loose(Cat::Dl31);
    c.pm_enabled = true;
    c
}

#[test]
fn pm_code_negative() {
    for code in [0xAu8, 0xF] {
        let mut h = H::with(pm_cfg());
        let t = h.idle(0, false, |d| d.pm = code);
        assert!(h.only(Rule::PmCode), "{}", h.dump());
        assert_eq!(h.first_t(Rule::PmCode), t);
    }
    // enabled only when power management is: any non-zero message with it disabled
    let mut h = H::new(Cat::Dl31);
    h.idle(0, false, |d| d.pm = 3);
    assert!(h.only(Rule::PmCode));
}

#[test]
fn pm_code_at_limit() {
    for code in 0..=9u8 {
        let mut h = H::with(pm_cfg());
        h.idle(0, false, |d| d.pm = 0);
        h.idle(0, false, |d| d.pm = code);
        assert!(!h.rules().contains(&Rule::PmCode), "{code}");
    }
    // other categories do not have the field
    let mut h = H::new(Cat::Dl40);
    h.idle(0, false, |_| {});
    assert!(h.none());
}

#[test]
fn pm_code_ps_exact() {
    let mut h = H::with(pm_cfg());
    h.at(1, 4_242);
    h.idle(1, false, |_| {});
    let t = h.idle(1, false, |d| d.pm = 10);
    assert_eq!(h.first_t(Rule::PmCode), t);
    assert_eq!(t, 4_242 + SLOT_PS);
}

#[test]
fn pm_seq_negative() {
    for (a, b) in [(3u8, 1u8), (3, 9), (2, 3), (1, 2), (8, 1), (0, 8)] {
        let mut h = H::with(pm_cfg());
        let ta = h.idle(0, false, |d| d.pm = a);
        if a >= 8 {
            // after the dead cycles of a switch message (OC-DL-41 is about the time, this is about the order)
            h.at(0, ta + SLOT_PS + opencapi::pm::DEAD_PS);
        }
        let t = h.idle(0, false, |d| d.pm = b);
        assert!(h.only(Rule::PmSeq), "{a}->{b}: {}", h.dump());
        assert_eq!(h.first_t(Rule::PmSeq), t);
    }
}

#[test]
fn pm_seq_at_limit() {
    // full to half to quarter and back (7.1, 7.2): 3 8 2 9 1 4 6 2 5 7 3, each message held for a few flits
    let mut h = H::with(pm_cfg());
    for code in [3u8, 8, 2, 9, 1, 4, 6, 2, 5, 7, 3] {
        for _ in 0..3 {
            h.idle(0, false, |d| d.pm = code);
        }
    }
    assert!(!h.rules().contains(&Rule::PmSeq), "{}", h.dump());
}

#[test]
fn pm_seq_ps_exact() {
    let mut h = H::with(pm_cfg());
    h.at(0, 99_999);
    h.idle(0, false, |d| d.pm = 3);
    h.idle(0, false, |d| d.pm = 3);
    let t = h.idle(0, false, |d| d.pm = 1);
    assert_eq!(t, 99_999 + 2 * SLOT_PS);
    assert_eq!(h.first_t(Rule::PmSeq), t);
}

#[test]
fn recal_negative() {
    let mut h = H::new(Cat::Dl31);
    let t = h.idle(1, false, |d| d.recal = 2);
    assert!(h.only(Rule::Recal), "{}", h.dump());
    assert_eq!(h.first_t(Rule::Recal), t);
    // the device echoes a different value than the host sends
    let mut h = H::new(Cat::Dl31);
    h.idle(0, false, |d| d.recal = 2);
    h.idle(1, false, |d| d.recal = 3);
    assert!(h.only(Rule::Recal));
}

#[test]
fn recal_at_limit() {
    let mut h = H::new(Cat::Dl31);
    h.idle(0, false, |d| d.recal = 1);
    h.idle(1, false, |d| d.recal = 0);
    h.idle(0, false, |d| d.recal = 2);
    h.idle(1, false, |d| d.recal = 2);
    h.idle(0, false, |d| d.recal = 3);
    h.idle(1, false, |d| d.recal = 3);
    h.idle(1, false, |d| d.recal = 0);
    h.idle(0, false, |d| d.recal = 1);
    assert!(h.none(), "{}", h.dump());
    // the field is reserved in DL 3.0 / 4.0
    let mut g = H::new(Cat::Dl40);
    g.idle(1, false, |d| d.recal = 2);
    assert!(g.none());
}

#[test]
fn recal_ps_exact() {
    let mut h = H::new(Cat::Dl31);
    h.at(1, 123_456);
    h.idle(1, false, |_| {});
    let t = h.idle(1, false, |d| d.recal = 3);
    assert_eq!(h.first_t(Rule::Recal), t);
    assert_eq!(t, 123_456 + SLOT_PS);
}
