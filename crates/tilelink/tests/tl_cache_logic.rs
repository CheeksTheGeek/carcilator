// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TL-C caching client (`cache.rs`) driven beat by beat by a scripted test bench (TileLink 1.8.0 chapter 8): the Acquire it sends for a missing
//! permission, what it does with a Grant, the answer to every Probe (ProbeAck / ProbeAckData with the right transition), Release / ReleaseData on an
//! eviction, a Probe that crosses a Release, and the stores it performs against the golden memory.

#![allow(clippy::needless_range_loop)]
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
    a_ready: bool,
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
        Tb { c, golden, qb: VecDeque::new(), qd: VecDeque::new(), a: Vec::new(), cc: Vec::new(), e: Vec::new(), a_ready: true }
    }

    fn step(&mut self) {
        let front = |q: &VecDeque<Beat>| q.front().map_or(Out::default(), |b| Out { valid: true, beat: b.clone() });
        let s = SOut { b: front(&self.qb), d: front(&self.qd), a_ready: self.a_ready, c_ready: true, e_ready: true };
        if self.c.out.a.valid && self.a_ready {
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
            if !keep {
                assert_eq!(t.c.line_data(0), [0; WORDS], "a released block holds no data");
            }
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

/// A whole-line store on a block not held asks for permission only (AcquirePerm NtoT: the block will be overwritten); the Grant carries no data and
/// the eight words are stored at once; on a Branch copy it is AcquirePerm BtoT.
#[test]
fn a_whole_line_store_uses_acquire_perm_and_overwrites_every_word() {
    for held_b in [false, true] {
        let mut t = Tb::new(0, 1, |c| {
            c.storeline_pct = 100;
            c.n_ops = 1;
        });
        if held_b {
            // first a load: n_ops 1 with no store knobs
            t.c.cfg.storeline_pct = 0;
            t.run(6);
            t.take_a();
            t.grant_data(CAP_TOB, 0, 0, 0, &init_line(0));
            t.run(20);
            t.take_e();
            assert_eq!(t.c.perm(0), Perm::B);
            t.c.cfg.storeline_pct = 100;
            t.c.cfg.n_ops = 2;
        }
        t.run(6);
        let a = t.take_a();
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].opcode, a[0].param), (A_ACQUIRE_PERM, if held_b { GROW_BTOT } else { GROW_NTOT }), "held_b {held_b}");
        t.grant(CAP_TOT, a[0].source, 6, 0);
        t.run(20);
        let e = t.take_e();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].sink, 6);
        assert_eq!(t.c.perm(0), Perm::T);
        assert!(t.c.dirty(0));
        let d = t.c.line_data(0);
        for w in 0..WORDS {
            assert_eq!(d[w], (1u64 << 48) | (w as u64 + 1), "word {w}: the stores are numbered 1, 2, ... with the client's tag in the top bits");
            assert_eq!(t.golden.word(0, w), d[w]);
        }
        assert_eq!(t.c.stats.store_lines, 1);
        assert_eq!(t.c.stats.acquire_perm, 1);
        assert_eq!(t.c.stats.btot, u64::from(held_b));
        assert!(t.c.done());
    }
}

/// A store to a Branch copy upgrades it with AcquireBlock BtoT (the grant may carry data or not).
#[test]
fn a_store_to_a_branch_copy_asks_for_btot() {
    let mut t = Tb::new(1, 1, |c| c.n_ops = 1);
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOB, 0, 0, 0, &init_line(0));
    t.run(20);
    t.take_e();
    t.c.cfg.store_pct = 100;
    t.c.cfg.n_ops = 2;
    t.run(6);
    let a = t.take_a();
    assert_eq!((a[0].opcode, a[0].param, a[0].source), (A_ACQUIRE_BLOCK, GROW_BTOT, 0));
    t.grant(CAP_TOT, 0, 3, 0);
    t.run(20);
    assert_eq!(t.c.perm(0), Perm::T);
    assert_eq!(t.c.stats.stores, 1);
    assert_eq!(t.c.stats.grants, 1);
    assert_eq!(t.c.stats.grant_data, 1);
    assert_eq!(t.c.stats.btot, 1);
}

/// An Acquire for Branch -> Trunk that is not on the wire yet is rewritten to None -> Trunk when a Probe takes the copy away meanwhile (TL 8.2).
#[test]
fn a_probe_turns_a_queued_btot_acquire_into_ntot() {
    let mut t = Tb::new(1, 1, |c| c.n_ops = 1);
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOB, 0, 0, 0, &init_line(0));
    t.run(20);
    t.take_e();
    t.a_ready = false;
    t.c.cfg.store_pct = 100;
    t.c.cfg.n_ops = 2;
    t.run(6);
    assert!(t.c.out.a.valid, "the Acquire is offered");
    assert_eq!(t.c.out.a.beat.param, GROW_BTOT);
    t.probe(B_PROBE_BLOCK, CAP_TON, 2, 0);
    t.run(8);
    assert_eq!(t.c.perm(0), Perm::N);
    assert_eq!(t.c.out.a.beat.param, GROW_NTOT, "the beat on the wire (not accepted) now starts from None");
    t.a_ready = true;
    t.run(4);
    let a = t.take_a();
    assert_eq!(a.last().map(|b| b.param), Some(GROW_NTOT));
    assert_eq!(t.c.stats.probes_while_acquiring, 1);
}

/// A probe while the Acquire is on the wire is answered with the permissions the cache has now; a Grant that arrives later installs the granted ones.
#[test]
fn a_probe_while_acquiring_is_answered_at_once() {
    let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
    t.run(6);
    let a = t.take_a();
    assert_eq!(a.len(), 1);
    t.probe(B_PROBE_BLOCK, CAP_TOB, 3, 0);
    t.run(8);
    let c = t.take_c();
    assert_eq!((c[0].opcode, c[0].param, c[0].source), (C_PROBE_ACK, REPORT_NTON, 3));
    assert_eq!((t.c.stats.probes, t.c.stats.probes_while_acquiring), (1, 1));
    t.grant_data(CAP_TOB, a[0].source, 0, 0, &init_line(0));
    t.run(20);
    assert_eq!(t.c.perm(0), Perm::B);
}

/// One Acquire at a time (an operation completes with its Grant) with source 0; at most eight Releases are outstanding (sources 8..16): an eviction that
/// finds no free source does nothing, and a ReleaseAck frees its source again.
#[test]
fn acquire_uses_source_zero_and_releases_use_the_sources_eight_to_fifteen() {
    let mut t = Tb::new(0, 10, |c| c.n_ops = 80);
    for _ in 0..4000 {
        t.step();
        for a in t.take_a() {
            assert_eq!((a.source, a.opcode, a.param), (0, A_ACQUIRE_BLOCK, GROW_NTOB));
            let line = ((a.address - BASE) / 64) as usize;
            t.grant_data(CAP_TOB, 0, 1, line, &init_line(line));
        }
        t.take_e();
        if t.c.done() {
            break;
        }
    }
    assert!(t.c.done());
    let held: Vec<usize> = (0..10).filter(|&l| t.c.perm(l) == Perm::B).collect();
    assert!(held.len() >= 9, "{held:?}");
    t.c.cfg.n_ops = 80 + 40;
    t.c.cfg.evict_pct = 100;
    t.run(200);
    let c = t.take_c();
    let mut src: Vec<u32> = c.iter().map(|b| b.source).collect();
    src.sort_unstable();
    let n_rel = held.len().min(8);
    assert_eq!(src, (8..8 + n_rel as u32).collect::<Vec<u32>>(), "one Release per source 8..16, no more than eight");
    assert_eq!(t.c.stats.releases, n_rel as u64);
    if held.len() > 8 {
        assert_eq!((0..10).filter(|&l| t.c.perm(l) == Perm::B).count(), held.len() - 8, "the evictions that found no free source did nothing");
        // a ReleaseAck frees its source: the next eviction uses it
        t.c.cfg.n_ops += 20;
        t.release_ack(8, ((c[0].address - BASE) / 64) as usize);
        t.run(60);
        let c2 = t.take_c();
        assert_eq!(c2.iter().map(|b| b.source).collect::<Vec<_>>(), vec![8]);
    }
}

/// TL 8.4: an access forwarded on channel B to a copy held in Trunk is performed on the copy (the golden follows) and answered on channel C; a Get reads
/// the byte lanes of its address, a PutFull / PutPartial writes the masked lanes, atomics return the old value and store the new one; a 64-byte Put arrives
/// as four B beats and is answered once; Intent is answered with HintAck.
#[test]
fn forwarded_accesses_are_performed_on_a_trunk_copy_and_answered_on_channel_c() {
    let mut t = Tb::new(1, 1, |c| {
        c.store_pct = 100;
        c.n_ops = 1;
    });
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOT, 0, 1, 0, &init_line(0));
    t.run(30);
    t.take_e();
    let before = t.c.line_data(0);
    let bytes = line_bytes(&before);
    // Get of 8 bytes at offset 24
    t.qb.push_back(Beat { opcode: A_GET, size: 3, source: 5, address: BASE + 24, mask: 0xff00, data: vec![0; 16], ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].opcode, c[0].size, c[0].source, c[0].address, c[0].corrupt), (C_ACCESS_ACK_DATA, 3, 5, BASE + 24, false));
    assert_eq!(&c[0].data[8..16], &bytes[24..32], "the read data is in the lanes of its address");
    assert_eq!(&c[0].data[..8], &[0u8; 8]);
    assert_eq!(t.c.stats.updates, 1);
    // PutPartial: only the masked lanes (offset 32: lanes 0 and 2) change
    let mut d = vec![0u8; 16];
    d[0] = 0xa1;
    d[2] = 0xa3;
    t.qb.push_back(Beat { opcode: A_PUT_PARTIAL, size: 2, source: 6, address: BASE + 32, mask: 0b0101, data: d, ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!((c.len(), c[0].opcode, c[0].source, c[0].size), (1, C_ACCESS_ACK, 6, 2));
    let now = line_bytes(&t.c.line_data(0));
    assert_eq!((now[32], now[33], now[34], now[35]), (0xa1, bytes[33], 0xa3, bytes[35]));
    assert_eq!(&line_bytes(&t.golden.line(0))[32..36], &now[32..36], "the golden follows the access");
    assert!(t.c.dirty(0));
    // atomic add of 8 bytes at offset 8 (lanes 8..16): returns the old value
    let old = u64::from_le_bytes(now[8..16].try_into().unwrap());
    let mut d = vec![0u8; 16];
    d[8..].copy_from_slice(&5u64.to_le_bytes());
    t.qb.push_back(Beat { opcode: A_ARITH, param: ARITH_ADD, size: 3, source: 7, address: BASE + 8, mask: 0xff00, data: d, ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!((c[0].opcode, c[0].source), (C_ACCESS_ACK_DATA, 7));
    assert_eq!(&c[0].data[8..], &old.to_le_bytes());
    assert_eq!(u64::from_le_bytes(line_bytes(&t.c.line_data(0))[8..16].try_into().unwrap()), old.wrapping_add(5));
    // logical XOR of 4 bytes at offset 4
    let old4 = u32::from_le_bytes(line_bytes(&t.c.line_data(0))[4..8].try_into().unwrap());
    let mut d = vec![0u8; 16];
    d[4..8].copy_from_slice(&0xf0f0_f0f0u32.to_le_bytes());
    t.qb.push_back(Beat { opcode: A_LOGIC, param: LOGIC_XOR, size: 2, source: 1, address: BASE + 4, mask: 0x00f0, data: d, ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!(&c[0].data[4..8], &old4.to_le_bytes());
    assert_eq!(u32::from_le_bytes(line_bytes(&t.c.line_data(0))[4..8].try_into().unwrap()), old4 ^ 0xf0f0_f0f0);
    // a 64-byte PutFull arrives as four beats of channel B and is answered once, after the last
    for i in 0..4usize {
        t.qb.push_back(Beat { opcode: A_PUT_FULL, size: 6, source: 2, address: BASE, mask: 0xffff, data: vec![0x30 + i as u8; 16], ..Default::default() });
    }
    t.run(3);
    assert!(t.take_c().is_empty(), "not answered before the last beat");
    t.run(12);
    let c = t.take_c();
    assert_eq!((c.len(), c[0].opcode, c[0].size), (1, C_ACCESS_ACK, 6));
    let now = line_bytes(&t.c.line_data(0));
    for i in 0..4usize {
        assert!(now[16 * i..16 * i + 16].iter().all(|&b| b == 0x30 + i as u8), "beat {i}");
    }
    assert_eq!(line_bytes(&t.golden.line(0)), now);
    // Intent: HintAck, no effect
    t.qb.push_back(Beat { opcode: A_INTENT, size: 3, source: 3, address: BASE, mask: 0xff, data: vec![0; 16], ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!((c[0].opcode, c[0].source), (C_HINT_ACK, 3));
    assert_eq!(t.c.stats.updates, 5, "the Intent is not counted: it changes nothing");
    assert_eq!(t.c.stats.updates_not_performed, 0);
}

/// A forwarded access that finds the copy released (not in Trunk) is answered without effect: AccessAckData with every beat corrupt, AccessAck, HintAck.
#[test]
fn a_forwarded_access_to_a_block_not_held_is_answered_as_not_performed() {
    let mut t = Tb::new(1, 1, |_| {});
    t.qb.push_back(Beat { opcode: A_GET, size: 6, source: 5, address: BASE, mask: 0xffff, data: vec![0; 16], ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!(c.len(), 4, "a 64-byte read: four beats");
    for b in &c {
        assert_eq!((b.opcode, b.size, b.source, b.corrupt), (C_ACCESS_ACK_DATA, 6, 5, true));
    }
    let mut d = vec![0u8; 16];
    d[0] = 1;
    t.qb.push_back(Beat { opcode: A_PUT_FULL, size: 0, source: 6, address: BASE + 1, mask: 0b10, data: d, ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!((c.len(), c[0].opcode, c[0].corrupt), (1, C_ACCESS_ACK, false));
    t.qb.push_back(Beat { opcode: A_INTENT, size: 3, source: 7, address: BASE, mask: 0xff, data: vec![0; 16], ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!((c[0].opcode, c[0].source), (C_HINT_ACK, 7));
    assert_eq!(t.c.stats.updates, 0);
    assert_eq!(t.c.stats.updates_not_performed, 2, "the Get and the Put; the Intent is not counted");
    assert_eq!(t.golden.line(0), init_line(0), "nothing was written");
}

/// A forwarded access to a Branch copy is not performed either (only Trunk is the authoritative copy).
#[test]
fn a_forwarded_access_to_a_branch_copy_is_not_performed() {
    let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOB, 0, 0, 0, &init_line(0));
    t.run(20);
    t.take_e();
    t.qb.push_back(Beat { opcode: A_GET, size: 3, source: 5, address: BASE, mask: 0xff, data: vec![0; 16], ..Default::default() });
    t.run(8);
    let c = t.take_c();
    assert_eq!((c.len(), c[0].corrupt), (1, true));
    assert_eq!(t.c.stats.updates_not_performed, 1);
}

#[test]
fn a_fresh_cache_holds_nothing_and_a_reset_clears_its_drive() {
    let t = Tb::new(0, 3, |_| {});
    for l in 0..3 {
        assert_eq!((t.c.perm(l), t.c.line_data(l), t.c.dirty(l)), (Perm::N, [0; WORDS], false));
    }
    assert!(t.c.done());
    let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
    t.a_ready = false;
    t.run(4);
    assert!(t.c.out.a.valid, "the Acquire is offered");
    t.c.clock(true, &SOut::default());
    assert_eq!(t.c.out, MOut::default(), "a reset clears everything the cache drives");
}

/// A ProbeAck echoes the size of the Probe (TL 8.3.3: the same size field), with data or without.
#[test]
fn a_probe_ack_echoes_the_size_of_the_probe() {
    let mut t = Tb::new(1, 1, |c| {
        c.store_pct = 100;
        c.n_ops = 1;
    });
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOT, 0, 1, 0, &init_line(0));
    t.run(30);
    t.take_e();
    t.qb.push_back(Beat { opcode: B_PROBE_BLOCK, param: CAP_TOB, size: 5, source: 4, address: BASE, mask: 0xffff, data: vec![0; 16], ..Default::default() });
    t.run(12);
    let c = t.take_c();
    assert_eq!((c.len(), c[0].opcode, c[0].size), (4, C_PROBE_ACK_DATA, 5));
    assert!(c.iter().all(|b| b.size == 5));
    t.qb.push_back(Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 5, source: 4, address: BASE, mask: 0xffff, data: vec![0; 16], ..Default::default() });
    t.run(12);
    let c = t.take_c();
    assert_eq!((c.len(), c[0].opcode, c[0].size), (1, C_PROBE_ACK, 5));
}

/// A forwarded read of a Trunk copy whose data disagrees with the golden is a scoreboard error of the client.
#[test]
fn a_forwarded_read_of_a_stale_copy_is_reported() {
    let mut t = Tb::new(1, 1, |c| {
        c.store_pct = 100;
        c.n_ops = 1;
    });
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOT, 0, 1, 0, &init_line(0));
    t.run(30);
    t.take_e();
    // the golden changes behind the cache's back at the word of byte 40
    t.golden.store(0, 5, 0x1111);
    t.qb.push_back(Beat { opcode: A_GET, size: 3, source: 5, address: BASE + 40, mask: 0xff00, data: vec![0; 16], ..Default::default() });
    for _ in 0..8 {
        t.step();
    }
    assert!(t.c.errors.iter().any(|e| e.contains("forwarded access at 0x80000028: the copy has byte") && e.contains("(stale data)")), "{:?}", t.c.errors);
    assert_eq!(t.c.errors.len(), 1, "one report per access");
}

/// A Grant of Branch to a whole-line store's AcquirePerm stores nothing: the operation asks again (BtoT).
#[test]
fn a_whole_line_store_granted_only_branch_does_not_store() {
    let mut t = Tb::new(0, 1, |c| {
        c.storeline_pct = 100;
        c.n_ops = 1;
    });
    t.run(6);
    let a = t.take_a();
    assert_eq!((a[0].opcode, a[0].param), (A_ACQUIRE_PERM, GROW_NTOT));
    t.grant(CAP_TOB, a[0].source, 2, 0);
    for _ in 0..20 {
        t.step(); // the copy has no data: its own scoreboard reports it, which is not what is asserted here
    }
    assert_eq!(t.c.stats.store_lines, 0);
    assert!(!t.c.dirty(0));
    assert_eq!(t.c.perm(0), Perm::B);
    let a = t.take_a();
    assert_eq!((a.len(), a[0].opcode, a[0].param), (1, A_ACQUIRE_PERM, GROW_BTOT), "asks again from Branch");
    assert_eq!(t.c.stats.acquire_perm, 2);
}

/// `done()` is true only when every operation was issued and completed and nothing is outstanding or queued.
#[test]
fn done_needs_every_part_of_the_client_to_be_quiet() {
    let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
    assert!(!t.c.done(), "an operation is still to be issued");
    t.run(2);
    assert!(!t.c.done(), "the operation is running");
    t.a_ready = false;
    let a_before = t.a.len();
    t.run(6);
    assert!(!t.c.done(), "the Acquire waits for a_ready");
    t.a_ready = true;
    t.run(3);
    let a = t.take_a();
    assert!(a.len() + a_before >= 1);
    assert!(!t.c.done(), "the Grant is outstanding");
    t.grant_data(CAP_TOB, 0, 4, 0, &init_line(0));
    t.run(2);
    assert!(!t.c.done() || t.e.is_empty());
    t.run(20);
    assert!(t.c.done());
    // a Release outstanding keeps it busy until the ReleaseAck
    t.c.cfg.n_ops = 2;
    t.c.cfg.evict_pct = 100;
    t.run(8);
    assert!(t.c.stats.releases == 1 && !t.c.done(), "the Release is unacknowledged");
    t.release_ack(8, 0);
    t.run(8);
    assert!(t.c.done());
    // a Grant not yet acknowledged on E keeps it busy
    let mut t = Tb::new(0, 1, |c| c.n_ops = 1);
    t.run(6);
    t.take_a();
    t.grant_data(CAP_TOB, 0, 4, 0, &init_line(0));
    for _ in 0..8 {
        t.step();
        if t.c.out.e.valid {
            break;
        }
    }
    assert!(t.c.out.e.valid && !t.c.done(), "the GrantAck is on its way");
}
