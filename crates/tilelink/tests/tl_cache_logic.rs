// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TL-C caching client (`cache.rs`) driven beat by beat by a scripted test bench (TileLink 1.8.0 chapter 8): the Acquire it sends for a missing
//! permission, what it does with a Grant, the answer to every Probe (ProbeAck / ProbeAckData with the right transition), Release / ReleaseData on an
//! eviction, a Probe that crosses a Release, and the stores it performs against the golden memory.

use std::collections::VecDeque;
use tilelink::cache::*;
use tilelink::*;

const BASE: u64 = 0x8000_0000;

struct Tb {
    c: Cache,
    golden: Golden,
    qb: VecDeque<Beat>,
    qd: VecDeque<Beat>,
    a: Vec<Beat>,
    cc: Vec<Beat>,
    e: Vec<Beat>,
}

fn tlcfg(w: usize) -> TlCfg {
    let mut c = TlCfg::new(Level::C, w);
    c.source_bits = 4;
    c.sink_bits = 3;
    c
}

fn cfg(id: usize, lines: usize, f: impl Fn(&mut CacheCfg)) -> CacheCfg {
    let mut c = CacheCfg::new(tlcfg(16), id, lines);
    c.valid_pct = 100;
    c.ready_pct = 100;
    c.issue_pct = 100;
    c.n_ops = 0;
    c.evict_pct = 0;
    c.store_pct = 0;
    c.storeline_pct = 0;
    f(&mut c);
    c
}

impl Tb {
    fn new(id: usize, lines: usize, f: impl Fn(&mut CacheCfg)) -> Tb {
        let golden = Golden::new(lines, 2);
        let mut c = Cache::new(cfg(id, lines, f), golden.clone());
        c.clock(true, &SOut::default());
        Tb { c, golden, qb: VecDeque::new(), qd: VecDeque::new(), a: Vec::new(), cc: Vec::new(), e: Vec::new() }
    }

    fn step(&mut self) {
        let front = |q: &VecDeque<Beat>| q.front().map_or(Out::default(), |b| Out { valid: true, beat: b.clone() });
        let s = SOut { b: front(&self.qb), d: front(&self.qd), a_ready: true, c_ready: true, e_ready: true };
        if self.c.out.a.valid {
            self.a.push(self.c.out.a.beat.clone());
        }
        if self.c.out.c.valid {
            self.cc.push(self.c.out.c.beat.clone());
        }
        if self.c.out.e.valid {
            self.e.push(self.c.out.e.beat.clone());
        }
        if self.c.out.b_ready && s.b.valid {
            self.qb.pop_front();
        }
        if self.c.out.d_ready && s.d.valid {
            self.qd.pop_front();
        }
        self.c.clock(false, &s);
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
        assert!(self.c.errors.is_empty(), "{:?}", self.c.errors);
    }

    fn probe(&mut self, opcode: u8, cap: u8, source: u32, line: usize) {
        self.qb.push_back(Beat { opcode, param: cap, size: 6, source, address: BASE + (line * 64) as u64, mask: u128::MAX >> 112, data: vec![0; 16], ..Default::default() });
    }

    fn grant_data(&mut self, cap: u8, source: u32, sink: u32, line: usize, data: &Line) {
        for ch in line_bytes(data).chunks(16) {
            self.qd.push_back(Beat { opcode: D_GRANT_DATA, param: cap, size: 6, source, sink, address: BASE + (line * 64) as u64, data: ch.to_vec(), ..Default::default() });
        }
    }

    fn grant(&mut self, cap: u8, source: u32, sink: u32, line: usize) {
        self.qd.push_back(Beat { opcode: D_GRANT, param: cap, size: 6, source, sink, address: BASE + (line * 64) as u64, data: vec![0; 16], ..Default::default() });
    }

    fn release_ack(&mut self, source: u32, line: usize) {
        self.qd.push_back(Beat { opcode: D_RELEASE_ACK, size: 6, source, address: BASE + (line * 64) as u64, data: vec![0; 16], ..Default::default() });
    }

    fn take_a(&mut self) -> Vec<Beat> {
        std::mem::take(&mut self.a)
    }
    fn take_c(&mut self) -> Vec<Beat> {
        std::mem::take(&mut self.cc)
    }
    fn take_e(&mut self) -> Vec<Beat> {
        std::mem::take(&mut self.e)
    }
}

/// The granted data must be the golden block (a Trunk grant of other data is a scoreboard error of the client).
fn pattern(_seed: u64) -> Line {
    init_line(0)
}

fn data_of(beats: &[Beat]) -> Vec<u8> {
    beats.iter().flat_map(|b| b.data.clone()).collect()
}

/// A store miss acquires Trunk with AcquireBlock NtoT, the Grant is acknowledged on E, the store then happens: the golden and the copy hold the value.
#[test]
fn a_store_miss_acquires_trunk_and_stores_when_the_grant_arrives() {
    let mut t = Tb::new(1, 1, |c| {
        c.store_pct = 100;
        c.n_ops = 1;
    });
    t.run(6);
    let a = t.take_a();
    assert_eq!(a.len(), 1, "one Acquire");
    assert_eq!((a[0].opcode, a[0].param, a[0].size, a[0].source, a[0].address, a[0].mask), (A_ACQUIRE_BLOCK, GROW_NTOT, 6, 0, BASE, u128::from(u16::MAX)));
    assert_eq!(t.c.perm(0), Perm::N);
    assert!(!t.c.done());
    let p = pattern(5);
    t.grant_data(CAP_TOT, 0, 2, 0, &p);
    t.run(12);
    let e = t.take_e();
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].sink, 2, "the GrantAck carries the Grant's sink");
    assert_eq!(t.c.perm(0), Perm::T);
    assert!(t.c.dirty(0));
    let stored: Vec<usize> = (0..WORDS).filter(|&w| t.c.line_data(0)[w] != p[w]).collect();
    assert_eq!(stored.len(), 1, "exactly one word was stored");
    let w = stored[0];
    assert_eq!(t.c.line_data(0)[w], (2u64 << 48) | 1, "the value is (client id + 1) << 48 | 1");
    assert_eq!(t.golden.word(0, w), (2u64 << 48) | 1);
    assert_eq!((t.c.stats.stores, t.c.stats.grant_data, t.c.stats.acquire_block, t.c.stats.loads), (1, 1, 1, 0));
    assert!(t.c.done());
    assert_eq!(t.golden.perms(0), vec![Perm::N, Perm::T], "the golden knows the client (id 1) holds Trunk");
}

/// A load miss acquires Branch (NtoB) and reads the granted data (compared with the golden); a load of a held block needs no message.
#[test]
fn a_load_miss_acquires_branch_and_a_hit_sends_nothing() {
    let mut t = Tb::new(0, 1, |c| c.n_ops = 2);
    t.run(6);
    let a = t.take_a();
    assert_eq!((a[0].opcode, a[0].param), (A_ACQUIRE_BLOCK, GROW_NTOB));
    t.grant_data(CAP_TOB, 0, 5, 0, &init_line(0));
    t.run(30);
    assert_eq!(t.take_e().len(), 1);
    assert_eq!(t.c.perm(0), Perm::B);
    assert_eq!(t.c.line_data(0), init_line(0));
    assert_eq!(t.c.stats.loads, 2);
    assert!(t.take_a().is_empty(), "the second load hits");
    assert!(t.c.done());
    assert_eq!(t.golden.perms(0), vec![Perm::B, Perm::N]);
}

/// A load that returns data differing from the golden is reported as stale data.
#[test]
fn a_load_of_stale_data_is_reported() {
    let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
    t.run(6);
    t.take_a();
    let mut bad = init_line(0);
    for w in bad.iter_mut() {
        *w ^= 1;
    }
    t.grant_data(CAP_TOB, 0, 0, 0, &bad);
    for _ in 0..20 {
        t.step();
    }
    assert!(t.c.errors.iter().any(|e| e.contains("stale data")), "{:?}", t.c.errors);
    assert!(t.c.errors.iter().any(|e| e.contains("holds line 0 as B")), "{:?}", t.c.errors);
}

/// A Grant for a source nobody acquired with is an error; an unexpected D opcode is an error.
#[test]
fn unexpected_d_messages_are_reported() {
    let mut t = Tb::new(0, 1, |_| {});
    t.grant(CAP_TOT, 3, 0, 0);
    for _ in 0..6 {
        t.step();
    }
    assert!(t.c.errors.iter().any(|e| e.contains("Grant for source 3 with no Acquire")), "{:?}", t.c.errors);
    let mut t = Tb::new(0, 1, |_| {});
    t.qd.push_back(Beat { opcode: D_ACCESS_ACK, size: 3, data: vec![0; 16], ..Default::default() });
    for _ in 0..6 {
        t.step();
    }
    assert!(t.c.errors.iter().any(|e| e.contains("unexpected D opcode 0")), "{:?}", t.c.errors);
}

/// The answer to every Probe (TL 8.3.3): the transition from the permission held to the cap, data only with ProbeBlock on a dirty Trunk copy that loses
/// permission, nothing but the (reported) permission otherwise; a Probe of a block never held is answered NtoN.
#[test]
fn probes_are_answered_with_the_transition_the_cache_makes() {
    // a dirty Trunk copy, probed for each cap with ProbeBlock
    for (cap, param, new_perm, data) in [(CAP_TON, PRUNE_TTON, Perm::N, true), (CAP_TOB, PRUNE_TTOB, Perm::B, true), (CAP_TOT, REPORT_TTOT, Perm::T, false)] {
        let mut t = Tb::new(1, 1, |c| {
            c.store_pct = 100;
            c.n_ops = 1;
        });
        t.run(6);
        t.take_a();
        t.grant_data(CAP_TOT, 0, 1, 0, &pattern(9));
        t.run(30);
        t.take_e();
        let held = t.c.line_data(0);
        t.probe(B_PROBE_BLOCK, cap, 6, 0);
        t.run(12);
        let c = t.take_c();
        assert_eq!(c.len(), if data { 4 } else { 1 }, "cap {cap}");
        for b in &c {
            assert_eq!((b.param, b.size, b.source, b.address), (param, 6, 6, BASE), "cap {cap}");
            assert_eq!(b.opcode, if data { C_PROBE_ACK_DATA } else { C_PROBE_ACK }, "cap {cap}");
        }
        if data {
            assert_eq!(data_of(&c), line_bytes(&held), "the dirty data is written back");
        }
        assert_eq!(t.c.perm(0), new_perm, "cap {cap}");
        assert_eq!(t.c.dirty(0), new_perm == Perm::T, "a block written back is clean; an unchanged one is still dirty");
        if new_perm == Perm::N {
            assert_eq!(t.c.line_data(0), [0; WORDS], "an invalid copy holds no data");
        }
        assert_eq!(t.c.stats.probes, 1);
        assert_eq!(t.c.stats.probe_ack_data, u64::from(data));
    }
    // ProbePerm on the dirty Trunk copy: permissions only, no data (the block is about to be overwritten, TL 8.3.2)
    let mut t = Tb::new(1, 1, |c| {
        c.store_pct = 100;
        c.n_ops = 1;
    });
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOT, 0, 1, 0, &pattern(9));
    t.run(30);
    t.take_e();
    t.probe(B_PROBE_PERM, CAP_TON, 3, 0);
    t.run(12);
    let c = t.take_c();
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].opcode, c[0].param, c[0].source), (C_PROBE_ACK, PRUNE_TTON, 3));
    assert_eq!(t.c.perm(0), Perm::N);
    assert!(!t.c.dirty(0));
    // a probe of a block not held: NtoN
    t.probe(B_PROBE_BLOCK, CAP_TOB, 4, 0);
    t.run(12);
    let c = t.take_c();
    assert_eq!((c[0].opcode, c[0].param, c[0].source), (C_PROBE_ACK, REPORT_NTON, 4));
    // a Branch copy: toN -> BtoN, toB / toT -> BtoB
    for (cap, param, perm) in [(CAP_TON, PRUNE_BTON, Perm::N), (CAP_TOB, REPORT_BTOB, Perm::B), (CAP_TOT, REPORT_BTOB, Perm::B)] {
        let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
        t.run(6);
        t.take_a();
        t.grant_data(CAP_TOB, 0, 1, 0, &init_line(0));
        t.run(30);
        t.take_e();
        t.probe(B_PROBE_BLOCK, cap, 1, 0);
        t.run(12);
        let c = t.take_c();
        assert_eq!((c.len(), c[0].opcode, c[0].param), (1, C_PROBE_ACK, param), "cap {cap}");
        assert_eq!(t.c.perm(0), perm);
        assert_eq!(t.golden.perms(0)[0], perm, "the golden is told");
    }
}

/// An eviction releases the block: ReleaseData (dirty) / Release (clean) with the Prune parameter of the transition, a source of the Release range,
/// and the block is busy until the ReleaseAck; a Probe that arrives meanwhile is deferred and answered after the ReleaseAck (TL 8.2).
#[test]
fn an_eviction_releases_and_a_probe_crossing_it_waits_for_the_release_ack() {
    let (mut kept, mut dropped) = (0, 0);
    for seed in 1..40u64 {
        for dirty in [true, false] {
            let mut t = Tb::new(1, 1, |c| {
                c.seed = seed;
                c.store_pct = if dirty { 100 } else { 0 };
                c.n_ops = 1;
            });
            t.run(6);
            let a = t.take_a();
            assert_eq!(a.len(), 1);
            let p = pattern(seed);
            if dirty {
                t.grant_data(CAP_TOT, a[0].source, 1, 0, &p);
            } else {
                t.grant_data(CAP_TOB, a[0].source, 1, 0, &init_line(0));
            }
            t.run(30);
            t.take_e();
            assert!(t.c.done());
            let copy = t.c.line_data(0);
            // now evict: the client has one more operation, an eviction
            t.c.cfg.n_ops = 2;
            t.c.cfg.evict_pct = 100;
            t.run(8);
            let c = t.take_c();
            let rel_dirty = dirty;
            assert_eq!(c.len(), if rel_dirty { 4 } else { 1 }, "seed {seed} dirty {dirty}");
            let keep = c[0].param == PRUNE_TTOB;
            if dirty {
                assert!(c[0].param == PRUNE_TTOB || c[0].param == PRUNE_TTON);
            } else {
                assert_eq!(c[0].param, PRUNE_BTON, "a Branch copy is released BtoN");
            }
            for b in &c {
                assert_eq!(b.opcode, if rel_dirty { C_RELEASE_DATA } else { C_RELEASE });
                assert_eq!((b.size, b.address, b.param), (6, BASE, c[0].param));
                assert_eq!(b.source, 8, "a Release uses the first free source of 8..16");
            }
            if rel_dirty {
                assert_eq!(data_of(&c), line_bytes(&copy), "a ReleaseData carries the dirty block");
            }
            assert_eq!(t.c.perm(0), if keep { Perm::B } else { Perm::N });
            assert!(!t.c.dirty(0));
            assert_eq!((t.c.stats.releases, t.c.stats.release_data, t.c.stats.evicts), (1, u64::from(rel_dirty), 1));
            // a Probe crossing the Release: deferred until the ReleaseAck
            t.probe(B_PROBE_BLOCK, CAP_TON, 2, 0);
            t.run(10);
            assert!(t.take_c().is_empty(), "the ProbeAck waits for the ReleaseAck");
            assert!(t.c.stats.deferred_probes > 0);
            assert_eq!(t.c.stats.probes, 0);
            assert!(!t.c.done(), "a Release is outstanding");
            t.release_ack(8, 0);
            t.run(10);
            let c = t.take_c();
            assert_eq!(c.len(), 1);
            assert_eq!((c[0].opcode, c[0].source), (C_PROBE_ACK, 2));
            assert_eq!(c[0].param, if keep { PRUNE_BTON } else { REPORT_NTON });
            assert_eq!(t.c.perm(0), Perm::N);
            assert!(t.c.done());
            if keep {
                kept += 1;
            } else {
                dropped += 1;
            }
        }
    }
    assert!(kept > 0 && dropped > 0, "both kinds of release were exercised: kept {kept} dropped {dropped}");
}
