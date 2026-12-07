// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per TileLink checker rule. Each scenario is a legal trace (`mutate = false`: zero violations) plus exactly one
//! mutation (`mutate = true`: must trigger the named rule). The catalogue gate compares `docs/ref/tilelink/rules.md` with the `Rule` enum
//! in both directions and prints its match counts.

#![allow(clippy::type_complexity, clippy::field_reassign_with_default)]

mod common;

use tilelink::check::*;
use tilelink::*;

struct Tb {
    ck: Checker,
    cfg: TlCfg,
    x: TlXf,
}

fn cfg(level: Level, w: usize) -> TlCfg {
    let mut c = TlCfg::new(level, w);
    c.source_bits = 4;
    c
}

impl Tb {
    /// 100 reset cycles, then one idle cycle.
    fn new(cfg: TlCfg) -> Tb {
        let mut t = Tb { ck: Checker::new(cfg.clone()), cfg, x: TlXf::default() };
        for _ in 0..100 {
            t.ck.sample(true, &Link::default(), &TlXf::default());
        }
        t.idle();
        t
    }
    fn idle(&mut self) {
        self.ck.sample(false, &Link::default(), &self.x);
    }
    /// One beat on one channel (valid, with `ready`), everything else idle.
    fn send(&mut self, c: Chan, b: Beat, ready: bool) {
        let mut l = Link::default();
        let ch = Ch { valid: true, ready, beat: b };
        match c {
            Chan::A => l.a = ch,
            Chan::B => l.b = ch,
            Chan::C => l.c = ch,
            Chan::D => l.d = ch,
            Chan::E => l.e = ch,
        }
        self.ck.sample(false, &l, &self.x);
    }
    fn a(&mut self, b: Beat) {
        self.send(Chan::A, b, true);
    }
    fn d(&mut self, b: Beat) {
        self.send(Chan::D, b, true);
    }
    fn full(&self) -> u128 {
        self.cfg.mask_all()
    }
    /// A single-beat request of the bus width.
    fn req(&self, opcode: u8, source: u32, address: u64) -> Beat {
        let w = self.cfg.data_bytes;
        Beat { opcode, source, address, size: self.cfg.log2w(), mask: self.full(), data: vec![0; w], ..Default::default() }
    }
    fn resp(&self, opcode: u8, source: u32) -> Beat {
        Beat { opcode, source, size: self.cfg.log2w(), data: vec![0; self.cfg.data_bytes], ..Default::default() }
    }
}

fn blk() -> TlCfg {
    // a 64-byte bus: a block is one beat
    cfg(Level::C, 64)
}

type Scenario = fn(bool) -> Checker;

/// Acquire + GrantData + GrantAck: the master ends up with `cap` on the block at `addr`.
fn acquire(t: &mut Tb, source: u32, sink: u32, grow: u8, cap: u8, addr: u64) {
    let mut q = t.req(A_ACQUIRE_BLOCK, source, addr);
    q.param = grow;
    t.a(q);
    let mut g = t.resp(D_GRANT_DATA, source);
    g.param = cap;
    g.sink = sink;
    t.d(g);
    t.send(Chan::E, Beat { sink, ..Default::default() }, true);
}

fn scenarios() -> Vec<(Rule, Scenario)> {
    use Rule::*;
    let mut v: Vec<(Rule, Scenario)> = Vec::new();
    v.push((ValidInReset, |m| {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        ck.sample(true, &Link::default(), &TlXf::default());
        let mut l = Link::default();
        l.a.valid = m;
        ck.sample(true, &l, &TlXf::default());
        ck
    }));
    v.push((ResetTooShort, |m| {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        for _ in 0..(if m { 5 } else { 100 }) {
            ck.sample(true, &Link::default(), &TlXf::default());
        }
        ck.sample(false, &Link::default(), &TlXf::default());
        ck
    }));
    v.push((BurstControlChange, |m| {
        let mut t = Tb::new(cfg(Level::Uh, 4));
        let mut b = t.req(A_PUT_FULL, 1, 0x10);
        b.size = 3; // two beats on a 4-byte bus
        t.a(b.clone());
        if m {
            b.address = 0x14;
        }
        t.a(b);
        t.ck
    }));
    v.push((ChannelNotInLevel, |m| {
        let mut t = Tb::new(cfg(Level::Uh, 4));
        if m {
            t.send(Chan::B, Beat { opcode: B_PROBE_BLOCK, size: 2, ..Default::default() }, true);
        } else {
            t.idle();
        }
        t.ck
    }));
    v.push((AOpcode, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let b = t.req(if m { A_ARITH } else { A_GET }, 1, 0);
        t.a(b);
        t.ck
    }));
    v.push((AParam, |m| {
        let mut t = Tb::new(cfg(Level::Uh, 4));
        let mut b = t.req(A_GET, 1, 0);
        b.param = u8::from(m);
        t.a(b);
        t.ck
    }));
    v.push((AAlign, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let mut b = t.req(A_GET, 1, if m { 2 } else { 4 });
        b.mask = 0xf;
        t.a(b);
        t.ck
    }));
    v.push((ASizeRange, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let mut b = t.req(A_GET, 1, 0);
        b.size = if m { 3 } else { 2 };
        t.a(b);
        t.ck
    }));
    v.push((AMaskInactive, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let mut b = t.req(A_GET, 1, 1);
        b.size = 0;
        b.mask = if m { 0b0110 } else { 0b0010 };
        t.a(b);
        t.ck
    }));
    v.push((AMaskActive, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let mut b = t.req(A_PUT_FULL, 1, 0);
        b.mask = if m { 0b0111 } else { 0b1111 };
        t.a(b);
        t.ck
    }));
    v.push((ACorruptReserved, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let mut b = t.req(A_GET, 1, 0);
        b.corrupt = m;
        t.a(b);
        t.ck
    }));
    v.push((ASourceInflight, |m| {
        let mut t = Tb::new(cfg(Level::Ul, 4));
        let b = t.req(A_GET, 1, 0);
        t.a(b.clone());
        if !m {
            let r = t.resp(D_ACCESS_ACK_DATA, 1);
            t.d(r);
        }
        t.a(b);
        t.ck
    }));
    v.push((BSizeRange, |m| {
        let mut t = Tb::new(blk());
        let mut b = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: if m { 7 } else { 6 }, address: 0, mask: u128::MAX >> 64, data: vec![0; 64], ..Default::default() };
        b.mask = t.full();
        t.send(Chan::B, b, true);
        t.ck
    }));
    v.push((BParam, |m| {
        let mut t = Tb::new(blk());
        let b = Beat { opcode: B_PROBE_BLOCK, param: if m { 3 } else { CAP_TON }, size: 6, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, b, true);
        t.ck
    }));
    v.push((BAlign, |m| {
        let mut t = Tb::new(blk());
        let b = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, address: if m { 0x20 } else { 0x40 }, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, b, true);
        t.ck
    }));
    v.push((BMask, |m| {
        let mut t = Tb::new(blk());
        let b = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: if m { t.full() >> 1 } else { t.full() }, data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, b, true);
        t.ck
    }));
    v.push((BProbeInflight, |m| {
        let mut t = Tb::new(blk());
        let b = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, address: 0x40, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, b.clone(), true);
        if m {
            t.send(Chan::B, b, true);
        }
        t.ck
    }));
    v.push((BCorruptReserved, |m| {
        let mut t = Tb::new(blk());
        let b = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: t.full(), data: vec![0; 64], corrupt: m, ..Default::default() };
        t.send(Chan::B, b, true);
        t.ck
    }));
    v.push((COpcode, |m| {
        let mut t = Tb::new(blk());
        // a probe so that the ProbeAck has something to answer
        let p = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, p, true);
        let a = Beat { opcode: if m { 3 } else { C_PROBE_ACK }, param: REPORT_NTON, size: 6, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((CParam, |m| {
        let mut t = Tb::new(blk());
        let p = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, p, true);
        let a = Beat { opcode: C_PROBE_ACK, param: if m { 6 } else { REPORT_NTON }, size: 6, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((CAlign, |m| {
        let mut t = Tb::new(blk());
        let p = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, address: if m { 0x20 } else { 0x40 }, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, p.clone(), true);
        let a = Beat { opcode: C_PROBE_ACK, param: REPORT_NTON, size: 6, address: p.address, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((ProbeAckMatch, |m| {
        let mut t = Tb::new(blk());
        if !m {
            let p = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: t.full(), data: vec![0; 64], ..Default::default() };
            t.send(Chan::B, p, true);
        }
        let a = Beat { opcode: C_PROBE_ACK, param: REPORT_NTON, size: 6, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((PermTransition, |m| {
        let mut t = Tb::new(blk());
        acquire(&mut t, 1, 0, GROW_NTOB, CAP_TOB, 0);
        let p = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, p, true);
        // the master holds Branch: BtoN is the true transition, TtoN a lie
        let a = Beat { opcode: C_PROBE_ACK, param: if m { PRUNE_TTON } else { PRUNE_BTON }, size: 6, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((ReleaseInflight, |m| {
        let mut t = Tb::new(blk());
        acquire(&mut t, 1, 0, GROW_NTOB, CAP_TOB, 0);
        acquire(&mut t, 2, 1, GROW_NTOB, CAP_TOB, 0x40);
        let r = Beat { opcode: C_RELEASE, param: PRUNE_BTON, size: 6, source: 9, address: 0, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, r, true);
        let r2 = Beat { opcode: C_RELEASE, param: PRUNE_BTON, size: 6, source: if m { 9 } else { 10 }, address: 0x40, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, r2, true);
        t.ck
    }));
    v.push((CCorruptReserved, |m| {
        let mut t = Tb::new(blk());
        let p = Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, mask: t.full(), data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, p, true);
        let a = Beat { opcode: C_PROBE_ACK, param: REPORT_NTON, size: 6, data: vec![0; 64], corrupt: m, ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((DOpcode, |m| {
        let mut t = Tb::new(blk());
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        let r = t.resp(if m { 3 } else { D_ACCESS_ACK_DATA }, 1);
        t.d(r);
        t.ck
    }));
    v.push((DParam, |m| {
        let mut t = Tb::new(blk());
        let b = t.req(A_PUT_FULL, 1, 0);
        t.a(b);
        let mut r = t.resp(D_ACCESS_ACK, 1);
        r.param = u8::from(m);
        t.d(r);
        t.ck
    }));
    v.push((ResponseNoRequest, |m| {
        let mut t = Tb::new(blk());
        if !m {
            let b = t.req(A_PUT_FULL, 1, 0);
            t.a(b);
        }
        let r = t.resp(D_ACCESS_ACK, 1);
        t.d(r);
        t.ck
    }));
    v.push((ResponseMismatch, |m| {
        let mut t = Tb::new(blk());
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        let r = t.resp(if m { D_ACCESS_ACK } else { D_ACCESS_ACK_DATA }, 1);
        t.d(r);
        t.ck
    }));
    v.push((DCorruptReserved, |m| {
        let mut t = Tb::new(blk());
        let b = t.req(A_PUT_FULL, 1, 0);
        t.a(b);
        let mut r = t.resp(D_ACCESS_ACK, 1);
        r.corrupt = m;
        t.d(r);
        t.ck
    }));
    v.push((DeniedNeedsCorrupt, |m| {
        let mut t = Tb::new(blk());
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        let mut r = t.resp(D_ACCESS_ACK_DATA, 1);
        r.denied = true;
        r.corrupt = !m;
        t.d(r);
        t.ck
    }));
    v.push((SinkInflight, |m| {
        let mut t = Tb::new(blk());
        for (s, addr) in [(1u32, 0u64), (2, 0x40)] {
            let mut q = t.req(A_ACQUIRE_BLOCK, s, addr);
            q.param = GROW_NTOB;
            t.a(q);
        }
        for (s, addr_sink) in [(1u32, 5u32), (2, if m { 5 } else { 6 })] {
            let mut g = t.resp(D_GRANT_DATA, s);
            g.param = CAP_TOB;
            g.sink = addr_sink;
            t.d(g);
        }
        t.ck
    }));
    v.push((GrantInsufficient, |m| {
        let mut t = Tb::new(blk());
        let mut q = t.req(A_ACQUIRE_BLOCK, 1, 0);
        q.param = GROW_NTOT;
        t.a(q);
        let mut g = t.resp(D_GRANT_DATA, 1);
        g.param = if m { CAP_TOB } else { CAP_TOT };
        t.d(g);
        t.ck
    }));
    v.push((AcquireFromState, |m| {
        let mut t = Tb::new(blk());
        let mut q = t.req(A_ACQUIRE_BLOCK, 1, 0);
        q.param = if m { GROW_BTOT } else { GROW_NTOT };
        t.a(q);
        t.ck
    }));
    v.push((GrantAckMismatch, |m| {
        let mut t = Tb::new(blk());
        let mut q = t.req(A_ACQUIRE_BLOCK, 1, 0);
        q.param = GROW_NTOB;
        t.a(q);
        let mut g = t.resp(D_GRANT_DATA, 1);
        g.param = CAP_TOB;
        g.sink = 2;
        t.d(g);
        t.send(Chan::E, Beat { sink: if m { 3 } else { 2 }, ..Default::default() }, true);
        t.ck
    }));
    v.push((UpdateRespOpcode, |m| {
        // a Get forwarded on B (TL 8.4.1) is answered with AccessAckData; AccessAck is the answer to a Put
        let mut t = Tb::new(blk());
        let g = Beat { opcode: A_GET, size: 3, address: 0x40, mask: 0xff, data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, g, true);
        let a = Beat { opcode: if m { C_ACCESS_ACK } else { C_ACCESS_ACK_DATA }, size: 3, address: 0x40, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((UpdateRespSize, |m| {
        // a PutFullData forwarded on B (TL 8.4.2) is answered with AccessAck of the same size
        let mut t = Tb::new(blk());
        let p = Beat { opcode: A_PUT_FULL, size: 3, address: 0x40, mask: 0xff, data: vec![0; 64], ..Default::default() };
        t.send(Chan::B, p, true);
        let a = Beat { opcode: C_ACCESS_ACK, size: if m { 2 } else { 3 }, address: 0x40, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, a, true);
        t.ck
    }));
    v.push((XValid, |m| {
        let mut t = Tb::new(blk());
        t.x.ch[0].valid = m;
        t.idle();
        t.ck
    }));
    v.push((XPayload, |m| {
        let mut t = Tb::new(blk());
        t.x.ch[0].payload = m;
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        t.ck
    }));
    v.push((XReady, |m| {
        let mut t = Tb::new(blk());
        t.x.ch[3].ready = m;
        t.idle();
        t.ck
    }));
    v.push((Timeout, |m| {
        let mut c = blk();
        c.timeout = 10;
        let mut t = Tb::new(c);
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        for _ in 0..(if m { 12 } else { 5 }) {
            t.idle();
        }
        let r = t.resp(D_ACCESS_ACK_DATA, 1);
        t.d(r);
        t.ck
    }));
    v.push((OutstandingAtEnd, |m| {
        let mut t = Tb::new(blk());
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        if !m {
            let r = t.resp(D_ACCESS_ACK_DATA, 1);
            t.d(r);
        }
        t.ck.finish();
        t.ck
    }));
    v
}

#[test]
fn every_rule_has_a_clean_trace_and_a_triggering_mutation() {
    let sc = scenarios();
    for (rule, f) in &sc {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" | "));
        let dirty = f(true);
        assert!(dirty.fired(*rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
}

#[test]
fn scenario_table_covers_every_rule_exactly_once() {
    let sc = scenarios();
    let mut seen = std::collections::HashSet::new();
    for (r, _) in &sc {
        assert!(seen.insert(*r), "{r:?} has two scenarios");
    }
    for r in Rule::all() {
        assert!(seen.contains(&r), "{r:?} has no negative scenario");
    }
    assert_eq!(seen.len(), Rule::all().count());
}

#[test]
fn rule_ids_are_unique_and_cited() {
    let mut ids = std::collections::HashSet::new();
    for r in Rule::all() {
        assert!(ids.insert(r.id()), "duplicate id {}", r.id());
        assert!(!r.cite().is_empty() && r.id() != "?");
    }
}

#[test]
fn catalogue_matches_checker() {
    let (rows, nc) = common::parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/tilelink/rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = Rule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/tilelink/rules.md and the check::Rule enum disagree (id, name)");
    assert!(!rows.is_empty() && nc.len() >= 8);
    for (id, len) in &nc {
        assert!(*len >= 8, "{id}: a not-checkable row needs its statement and the reason");
    }
    eprintln!("tilelink catalogue: {} checked rules matched against {} Rule variants, {} not-checkable rows", rows.len(), Rule::all().count(), nc.len());
}

#[test]
fn burst_message_is_legal_and_a_message_with_a_pause_too() {
    // a 4-beat PutFullData with `valid` dropped between beats (allowed after the first beat is accepted)
    let mut t = Tb::new(cfg(Level::Uh, 8));
    let mut b = t.req(A_PUT_FULL, 3, 0x40);
    b.size = 5;
    t.a(b.clone());
    t.idle();
    t.a(b.clone());
    t.send(Chan::A, b.clone(), false); // not accepted: the beat is repeated
    t.a(b.clone());
    t.a(b);
    let r = Beat { opcode: D_ACCESS_ACK, source: 3, size: 5, data: vec![0; 8], ..Default::default() };
    t.d(r);
    t.ck.finish();
    assert!(t.ck.violations.is_empty(), "{:?}", t.ck.violations);
    assert_eq!(t.ck.stats.bursts[0], 1);
}

// ---- report sites that the one-per-rule scenario table reaches only together with another site (tools/mutate/run.sh: the sibling site hid
// them, or they were never reached; docs/ref/tilelink/mutation-report.md). Each test isolates ONE site and has a clean twin.

#[test]
fn a_size_range_link_maximum_and_tl_ul_single_beat_are_separate_checks() {
    // (1) TL-UH: a size above the link maximum (the single-beat clause does not apply)
    for (size, bad) in [(6u8, false), (7, true)] {
        let mut t = Tb::new(cfg(Level::Uh, 4));
        let mut b = t.req(A_GET, 1, 0);
        b.size = size;
        t.a(b);
        assert_eq!(t.ck.fired(Rule::ASizeRange), bad, "TL-UH size {size}: {:?}", t.ck.violations);
    }
    // (2) TL-UL on a link whose maximum is above the bus width: a multi-beat size is still illegal
    for (size, bad) in [(2u8, false), (3, true)] {
        let mut c = cfg(Level::Ul, 4);
        c.max_size = 4;
        let mut t = Tb::new(c);
        let mut b = t.req(A_GET, 1, 0);
        b.size = size;
        t.a(b);
        assert_eq!(t.ck.fired(Rule::ASizeRange), bad, "TL-UL size {size}: {:?}", t.ck.violations);
    }
}

// ---- limits (`lit:` mutants of tools/mutate/run.sh: each limit is offset by one and a test must notice)

#[test]
fn timeout_is_reported_on_the_cycle_after_the_limit() {
    // SYS-1: more than `timeout` idle cycles with an operation outstanding
    for n in [3u32, 10] {
        for idles in [n - 1, n, n + 1, n + 2] {
            let mut c = blk();
            c.timeout = n;
            let mut t = Tb::new(c);
            let b = t.req(A_GET, 1, 0);
            t.a(b);
            for _ in 0..idles {
                t.idle();
            }
            assert_eq!(t.ck.fired(Rule::Timeout), idles > n, "timeout {n}, {idles} idle cycles: {:?}", t.ck.violations);
        }
    }
}

#[test]
fn reset_must_last_at_least_100_cycles() {
    for (cycles, bad) in [(99u32, true), (100, false), (101, false)] {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        for _ in 0..cycles {
            ck.sample(true, &Link::default(), &TlXf::default());
        }
        ck.sample(false, &Link::default(), &TlXf::default());
        assert_eq!(ck.fired(Rule::ResetTooShort), bad, "{cycles} reset cycles: {:?}", ck.violations);
    }
}

#[test]
fn grant_param_ranges_up_to_cap_ton_and_every_other_response_has_param_zero() {
    // D param: Grant / GrantData carry a cap (toT 0, toB 1, toN 2); anything above is out of range; the other D messages carry 0
    for (param, bad) in [(CAP_TOT, false), (CAP_TOB, false), (CAP_TON, false), (3u8, true)] {
        let mut t = Tb::new(blk());
        let mut q = t.req(A_ACQUIRE_BLOCK, 1, 0);
        q.param = GROW_NTOT;
        t.a(q);
        let mut g = t.resp(D_GRANT_DATA, 1);
        g.param = param;
        g.sink = 1;
        t.d(g);
        assert_eq!(t.ck.fired(Rule::DParam), bad, "GrantData param {param}: {:?}", t.ck.violations);
    }
    for (param, bad) in [(0u8, false), (1, true)] {
        let mut t = Tb::new(blk());
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        let mut r = t.resp(D_ACCESS_ACK_DATA, 1);
        r.param = param;
        t.d(r);
        assert_eq!(t.ck.fired(Rule::DParam), bad, "AccessAckData param {param}: {:?}", t.ck.violations);
    }
}

#[test]
fn valid_in_the_first_reset_sample_is_the_drive_of_the_cycle_before() {
    // A-1: the first sample with reset asserted still shows the registers of the cycle before the reset edge; from the second one valid is LOW
    for (in_first, in_second, bad) in [(true, false, false), (false, true, true), (true, true, true)] {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        let mut busy = Link::default();
        busy.a.valid = true;
        let idle = Link::default();
        ck.sample(true, if in_first { &busy } else { &idle }, &TlXf::default());
        ck.sample(true, if in_second { &busy } else { &idle }, &TlXf::default());
        assert_eq!(ck.fired(Rule::ValidInReset), bad, "first {in_first} second {in_second}: {:?}", ck.violations);
    }
}

#[test]
fn reset_released_with_valid_asserted_at_the_first_edge() {
    for mutate in [false, true] {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        for _ in 0..100 {
            ck.sample(true, &Link::default(), &TlXf::default());
        }
        let mut l = Link::default();
        l.a.valid = mutate;
        ck.sample(false, &l, &TlXf::default());
        assert_eq!(ck.fired(Rule::ValidInReset), mutate, "{:?}", ck.violations);
    }
}

#[test]
fn release_ack_needs_a_release_of_the_same_size() {
    // D ReleaseAck without a Release
    let mut t = Tb::new(blk());
    let r = t.resp(D_RELEASE_ACK, 9);
    t.d(r);
    assert!(t.ck.fired(Rule::ResponseNoRequest), "{:?}", t.ck.violations);
    // with a Release in flight: the right size is clean, another size is a mismatch
    for (size, bad) in [(6u8, false), (5, true)] {
        let mut t = Tb::new(blk());
        let rel = Beat { opcode: C_RELEASE, param: PRUNE_BTON, size: 6, source: 9, address: 0, data: vec![0; 64], ..Default::default() };
        t.send(Chan::C, rel, true);
        let mut r = t.resp(D_RELEASE_ACK, 9);
        r.size = size;
        t.d(r);
        assert_eq!(t.ck.fired(Rule::ResponseMismatch), bad, "ReleaseAck size {size}: {:?}", t.ck.violations);
        assert!(!t.ck.fired(Rule::ResponseNoRequest), "{:?}", t.ck.violations);
    }
}

#[test]
fn response_size_must_match_the_request_size() {
    // the opcode is right (AccessAckData answers Get); only the size differs
    for (size, bad) in [(6u8, false), (5, true)] {
        let mut t = Tb::new(blk());
        let b = t.req(A_GET, 1, 0);
        t.a(b);
        let mut r = t.resp(D_ACCESS_ACK_DATA, 1);
        r.size = size;
        t.d(r);
        assert_eq!(t.ck.fired(Rule::ResponseMismatch), bad, "AccessAckData size {size}: {:?}", t.ck.violations);
    }
}
