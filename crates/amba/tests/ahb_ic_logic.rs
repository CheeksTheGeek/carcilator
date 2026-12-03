// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the AHB interconnect models (`amba::ahb::ic`): the decoder / multiplexor [`Bus`] and the arbiter [`MultiBus`] (ARM IHI 0033 C 4.2 - 4.4,
//! A2 3.11.5): the data-phase multiplexor (HWDATA / HWSTRB / HWUSER belong to the Manager in its data phase, not to the address-phase owner), the
//! handover rules (burst boundary, HREADY, no handover around a locked transfer, round robin), HMASTER, the cycle and handover counters, the idle
//! predicate, the reset, and the default Subordinate's seed.

use amba::ahb::ic::{Bus, MultiBus};
use amba::ahb::mgr::{Burst, Manager, MgrCfg};
use amba::ahb::sub::{SubCfg, Subordinate};
use amba::ahb::{self, AhbCfg, AhbM, AhbS};

fn cfg() -> AhbCfg {
    AhbCfg { user_data_bits: 8, user_req_bits: 4, hmaster_bits: 8, ..AhbCfg::ahb5(4) }
}

fn mgr(c: &AhbCfg, n_masters: u32, early: u32, bursts: Vec<Burst>) -> Manager {
    let mut mc = MgrCfg::new(c.clone());
    mc.n_txns = 0;
    mc.check = false;
    mc.n_masters = n_masters;
    mc.early_pct = early;
    mc.junk = early > 0 && early < 100;
    mc.seed = 11 + u64::from(n_masters);
    let mut m = Manager::new(mc);
    for b in bursts {
        m.push(b);
    }
    m
}

fn wr(addr: u64, v: u8, wuser: u64, master: u32, lock: bool, gap: u32) -> Burst {
    Burst { write: true, addr, size: 2, kind: ahb::SINGLE, beats: 1, busy: vec![0], master, lock, gap, wuser, data: vec![vec![v; 4]], strb: vec![0xf], ..Default::default() }
}

fn wr4(addr: u64, v: u8, wuser: u64, master: u32, lock: bool) -> Burst {
    Burst { write: true, addr, size: 2, kind: ahb::INCR4, beats: 4, busy: vec![0; 4], master, lock, wuser, data: (0..4).map(|i| vec![v + i as u8; 4]).collect(), strb: vec![0xf; 4], ..Default::default() }
}

fn bus(c: &AhbCfg) -> Bus {
    Bus::new(c, vec![Subordinate::new(SubCfg::new(c.clone()))], vec![(0, 0x4000)], 5)
}

#[derive(Clone)]
struct Cyc {
    rn: bool,
    owner: usize,
    sig: AhbM,
    view: AhbS,
    mgr: Vec<AhbM>,
}

struct Run {
    mb: MultiBus,
    log: Vec<Cyc>,
}

impl Run {
    fn new(mgrs: Vec<Manager>, c: &AhbCfg) -> Run {
        let mut r = Run { mb: MultiBus::new(mgrs, bus(c)), log: Vec::new() };
        for _ in 0..3 {
            r.step(false);
        }
        r
    }
    fn step(&mut self, rn: bool) {
        self.log.push(Cyc { rn, owner: self.mb.owner(), sig: self.mb.sig.clone(), view: self.mb.bus.view(), mgr: self.mb.mgrs.iter().map(|m| m.sig.clone()).collect() });
        self.mb.clock(rn);
    }
    fn run_until_done(&mut self, max: usize) {
        for _ in 0..max {
            self.step(true);
            if self.mb.done() {
                break;
            }
        }
        for _ in 0..3 {
            self.step(true);
        }
        assert!(self.mb.done(), "scenario did not finish: managers {:?} bus idle {} owner {}", self.mb.mgrs.iter().map(Manager::done).collect::<Vec<_>>(), self.mb.bus.idle(), self.mb.owner());
    }
}

/// The arbiter and multiplexor rules (model documentation, C 4.4, A2 3.11.5) restated and checked on every cycle of a log; returns the handovers seen.
fn check_rules(log: &[Cyc], n_masters: u32) -> (u64, u64) {
    let (mut handovers, mut locked_stays) = (0u64, 0u64);
    let mut dp: Option<usize> = None;
    for i in 0..log.len() - 1 {
        let (a, b) = (&log[i], &log[i + 1]);
        // the muxed pins of cycle i: the owner's address phase, HMASTER offset by the owner index, the data-phase Manager's write data
        let own = &a.mgr[a.owner];
        assert_eq!((a.sig.htrans, a.sig.haddr, a.sig.hwrite, a.sig.hsize, a.sig.hburst, a.sig.hmastlock, a.sig.hauser), (own.htrans, own.haddr, own.hwrite, own.hsize, own.hburst, own.hmastlock, own.hauser), "address phase of cycle {i}");
        assert_eq!(a.sig.hmaster, own.hmaster + a.owner as u32 * n_masters, "HMASTER of cycle {i}");
        if let Some(d) = dp {
            assert_eq!((&a.sig.hwdata, a.sig.hwstrb, a.sig.hwuser), (&a.mgr[d].hwdata, a.mgr[d].hwstrb, a.mgr[d].hwuser), "write data of cycle {i} come from manager {d}");
        }
        if !a.rn {
            assert_eq!(b.owner, 0, "reset: owner 0");
            dp = None;
            continue;
        }
        let accepted = a.sig.htrans >= ahb::NONSEQ && a.view.hready;
        let mut want = a.owner;
        if a.view.hready {
            let o = &b.mgr[a.owner];
            let boundary = matches!(o.htrans, ahb::IDLE | ahb::NONSEQ) && !o.hmastlock && !(a.sig.hmastlock && a.sig.htrans >= ahb::NONSEQ);
            if boundary {
                let n = b.mgr.len();
                if let Some(j) = (1..=n).map(|k| (a.owner + k) % n).find(|&j| b.mgr[j].htrans == ahb::NONSEQ) {
                    want = j;
                }
            } else if b.mgr.iter().enumerate().any(|(j, m)| j != a.owner && m.htrans == ahb::NONSEQ) {
                locked_stays += 1;
            }
        }
        assert_eq!(b.owner, want, "owner after cycle {i}");
        if want != a.owner {
            handovers += 1;
        }
        if a.view.hready {
            dp = if accepted { Some(a.owner) } else { None };
        }
    }
    (handovers, locked_stays)
}

fn contended() -> (Vec<Manager>, AhbCfg) {
    let c = cfg();
    let m0 = mgr(&c, 2, 100, vec![wr(0x100, 0x10, 0x11, 1, false, 0), wr4(0x200, 0x20, 0x12, 0, true), wr(0x104, 0x14, 0x13, 1, false, 2), wr(0x108, 0x18, 0x14, 0, false, 0)]);
    let m1 = mgr(&c, 4, 100, vec![wr(0x300, 0x30, 0x21, 3, false, 0), wr4(0x400, 0x40, 0x22, 2, false), wr(0x304, 0x34, 0x23, 1, true, 0), wr(0x308, 0x38, 0x24, 0, false, 1)]);
    let m2 = mgr(&c, 1, 100, vec![wr(0x500, 0x50, 0x31, 0, false, 0), wr(0x504, 0x54, 0x32, 0, true, 0), wr4(0x600, 0x60, 0x33, 0, false)]);
    (vec![m0, m1, m2], c)
}

#[test]
fn multibus_mux_hmaster_and_handover_rules() {
    let (mgrs, c) = contended();
    let mut r = Run::new(mgrs, &c);
    r.run_until_done(2000);
    let (handovers, locked_stays) = check_rules(&r.log, 4);
    assert_eq!(r.mb.handovers, handovers, "handover counter");
    assert!(handovers >= 6, "{handovers}");
    assert!(locked_stays > 0, "a locked owner kept the bus against a requester");
    assert_eq!(r.mb.cycles, r.log.len() as u64, "cycle counter counts every clock");
    // every write arrived: bytes and strobes of the data phase, whichever Manager was the owner at the time
    let mem = &r.mb.bus.subs[0].mem;
    for (a, v) in [(0x100u64, 0x10u8), (0x104, 0x14), (0x108, 0x18), (0x300, 0x30), (0x304, 0x34), (0x308, 0x38), (0x500, 0x50), (0x504, 0x54)] {
        assert_eq!(mem.read(a, 4), vec![v; 4], "{a:#x}");
    }
    for (base, v) in [(0x200u64, 0x20u8), (0x400, 0x40), (0x600, 0x60)] {
        for i in 0..4u64 {
            assert_eq!(mem.read(base + 4 * i, 4), vec![v + i as u8; 4], "{base:#x}+{i}");
        }
    }
}

#[test]
fn multibus_rules_hold_with_jittering_managers() {
    // Managers that take the permitted early changes while waited: more varied boundaries
    let c = cfg();
    let mk = |n: u32, base: u64, early: u32| {
        let b: Vec<Burst> = (0..6u64).map(|k| if k % 3 == 0 { wr4(base + k * 0x40, k as u8 * 16, k, (k % u64::from(n)) as u32, k == 3) } else { wr(base + k * 0x40, k as u8 * 16 + 1, k + 8, (k % u64::from(n)) as u32, k == 4, (k % 2) as u32) }).collect();
        mgr(&c, n, early, b)
    };
    let mut r = Run::new(vec![mk(3, 0x800, 50), mk(2, 0xc00, 80), mk(4, 0x1000, 30)], &c);
    r.run_until_done(4000);
    let (h, _) = check_rules(&r.log, 4);
    assert_eq!(r.mb.handovers, h);
    assert!(h > 3);
}

#[test]
fn multibus_new_state() {
    let (mgrs, _) = contended();
    let c = cfg();
    let mb = MultiBus::new(mgrs, bus(&c));
    assert_eq!((mb.owner(), mb.handovers, mb.cycles), (0, 0, 0));
    assert!(mb.sig.hwdata == vec![0; 4] && mb.sig.htrans == ahb::IDLE);
}

#[test]
fn multibus_reset_in_flight() {
    // reset while one Manager owns the bus and another is in its data phase / waiting: owner 0, idle bus, and the run still ends cleanly
    for at in [8usize, 11, 14, 19, 27] {
        let (mgrs, c) = contended();
        let mut r = Run::new(mgrs, &c);
        for _ in 0..at {
            r.step(true);
        }
        r.step(false);
        r.step(false);
        assert_eq!(r.mb.owner(), 0, "at {at}");
        assert_eq!(r.mb.sig.htrans, ahb::IDLE);
        assert!(r.mb.bus.idle(), "bus idle after reset (at {at})");
        let cycles = r.mb.cycles;
        assert_eq!(cycles, r.log.len() as u64);
        for _ in 0..40 {
            r.step(true);
        }
        let (h, _) = check_rules(&r.log, 4);
        assert_eq!(r.mb.handovers, h, "at {at}");
    }
}

/// A reset while a handover is in progress, with Managers that jitter (random early changes, junk): the cycles after the reset depend on which Manager the reset left
/// in its data phase, so the pins of the whole run are pinned (the digest is a characterisation, the rules are checked on the same log).
#[test]
fn multibus_reset_with_jittering_managers_pinned() {
    amba::trace::enable();
    let c = cfg();
    for at in [9usize, 13, 17, 22, 30, 41] {
        let mk = |n: u32, base: u64, early: u32| {
            let b: Vec<Burst> = (0..8u64).map(|k| if k % 3 == 0 { wr4(base + k * 0x40, k as u8 * 16, k, (k % u64::from(n)) as u32, k == 3) } else { wr(base + k * 0x40, k as u8 * 16 + 1, k + 8, (k % u64::from(n)) as u32, k == 4, (k % 2) as u32) }).collect();
            mgr(&c, n, early, b)
        };
        let mut r = Run::new(vec![mk(3, 0x800, 50), mk(2, 0xc00, 80), mk(4, 0x1000, 30)], &c);
        for _ in 0..at {
            r.step(true);
        }
        r.step(false);
        r.step(false);
        for _ in 0..120 {
            r.step(true);
        }
        let (h, _) = check_rules(&r.log, 4);
        assert_eq!(r.mb.handovers, h, "at {at}");
        for cyc in &r.log {
            amba::trace::note(&(cyc.owner, &cyc.sig, &cyc.view, &cyc.mgr));
        }
    }
    amba::trace::check(0x4f206ea958bb1173);
}

#[test]
fn bus_idle_tracks_the_data_phase_and_reset_clears_it() {
    let c = cfg();
    let mut b = bus(&c);
    let w = AhbM { htrans: ahb::NONSEQ, haddr: 0x40, hwrite: true, hsize: 2, hwdata: vec![1, 2, 3, 4], hwstrb: 0xf, ..Default::default() };
    let idle = AhbM { htrans: ahb::IDLE, hwdata: vec![1, 2, 3, 4], hwstrb: 0xf, ..Default::default() };
    assert!(b.idle());
    b.clock(true, &w);
    assert!(!b.idle(), "address accepted: data phase pending");
    b.clock(true, &idle);
    b.clock(true, &idle);
    assert!(b.idle());
    // reset in the data phase
    b.clock(true, &w);
    assert!(!b.idle());
    b.clock(false, &idle);
    assert!(b.idle(), "reset clears the data phase");
    assert!(b.view().hready);
    // the other (default Subordinate) path: an address outside every region is answered with ERROR
    let out = AhbM { htrans: ahb::NONSEQ, haddr: 0x8000, hsize: 2, ..Default::default() };
    b.clock(true, &out);
    assert!(!b.idle());
    assert!(!b.view().hready && b.view().hresp, "default Subordinate: first ERROR cycle");
    b.clock(true, &idle);
    assert!(b.view().hready && b.view().hresp, "second ERROR cycle");
    b.clock(true, &idle);
    assert!(b.idle());
}
