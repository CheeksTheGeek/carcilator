// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Directed tests of the TileLink monitor (`tilelink::check`): the legality tables of each channel value by value, the mask rules, burst tracking, the response
//! lookup, the permission bookkeeping, the in-flight accounting, the statistics, the reset handling and the watchdog. Oracle: `docs/ref/tilelink/rules.md`
//! and the TileLink 1.8 tables it cites (restated in the comments).

#![allow(clippy::field_reassign_with_default, clippy::type_complexity)]

use tilelink::check::*;
use tilelink::*;

fn cfg(level: Level, w: usize) -> TlCfg {
    let mut c = TlCfg::new(level, w);
    c.source_bits = 4;
    c
}

struct T {
    ck: Checker,
    cfg: TlCfg,
}

impl T {
    /// 100 reset samples, then one idle sample.
    fn new(cfg: TlCfg) -> T {
        let mut t = T { ck: Checker::new(cfg.clone()), cfg };
        for _ in 0..100 {
            t.ck.sample(true, &Link::default(), &TlXf::default());
        }
        t.idle();
        t
    }
    fn idle(&mut self) {
        self.ck.sample(false, &Link::default(), &TlXf::default());
    }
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
        self.ck.sample(false, &l, &TlXf::default());
    }
    fn a(&mut self, b: Beat) {
        self.send(Chan::A, b, true);
    }
    fn b(&mut self, b: Beat) {
        self.send(Chan::B, b, true);
    }
    fn c(&mut self, b: Beat) {
        self.send(Chan::C, b, true);
    }
    fn d(&mut self, b: Beat) {
        self.send(Chan::D, b, true);
    }
    fn e(&mut self, sink: u32) {
        self.send(Chan::E, Beat { sink, ..Default::default() }, true);
    }
    /// A single-beat message of the bus width.
    fn m(&self, opcode: u8, source: u32, address: u64) -> Beat {
        let w = self.cfg.data_bytes;
        Beat { opcode, source, address, size: self.cfg.log2w(), mask: self.cfg.mask_all(), data: vec![0; w], ..Default::default() }
    }
    fn count(&self, r: Rule) -> usize {
        self.ck.violations.iter().filter(|v| v.rule == r).count()
    }
}

fn names(ck: &Checker) -> Vec<String> {
    ck.violations.iter().map(|v| v.to_string()).collect()
}

#[test]
fn catalogue_ids_names_and_citations_are_those_of_the_document() {
    let doc = include_str!("../../../docs/ref/tilelink/rules.md");
    let mut bad = Vec::new();
    for r in Rule::all() {
        let row = doc.lines().filter(|l| l.starts_with("| ")).map(|l| l.split('|').map(str::trim).collect::<Vec<_>>()).find(|c| c.len() > 5 && c[1] == r.id());
        match row {
            None => bad.push(format!("{r:?} {} is not a row", r.id())),
            Some(row) => {
                if row[2] != format!("{r:?}") {
                    bad.push(format!("{}: name {:?} vs {:?}", r.id(), row[2], r));
                }
                if !r.cite().starts_with(row[4]) {
                    bad.push(format!("{}: document {:?}, model {:?}", r.id(), row[4], r.cite()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn a_fresh_monitor_numbers_its_samples_from_one_and_holds_nothing() {
    let mut ck = Checker::new(cfg(Level::Uh, 4));
    assert_eq!(ck.inflight(), 0);
    let mut l = Link::default();
    l.b.valid = true;
    ck.sample(false, &l, &TlXf::default());
    assert_eq!(ck.violations.first().map(|v| v.cycle), Some(1), "{:?}", names(&ck));
    ck.finish();
    assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::OutstandingAtEnd).count(), 0);
}

#[test]
fn reset_rules() {
    // H-1: valid in reset, except in the first reset sample
    for (n, want) in [(1usize, 0usize), (2, 1)] {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        let mut l = Link::default();
        l.a.valid = true;
        for _ in 0..n {
            ck.sample(true, &l, &TlXf::default());
        }
        assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::ValidInReset).count(), want, "{n} reset samples");
    }
    // each channel counts
    for c in Chan::ALL {
        let mut ck = Checker::new(cfg(Level::C, 4));
        ck.sample(true, &Link::default(), &TlXf::default());
        let mut l = Link::default();
        match c {
            Chan::A => l.a.valid = true,
            Chan::B => l.b.valid = true,
            Chan::C => l.c.valid = true,
            Chan::D => l.d.valid = true,
            Chan::E => l.e.valid = true,
        }
        ck.sample(true, &l, &TlXf::default());
        assert_eq!(ck.violations.len(), 1, "{c:?}");
    }
    // the first edge after reset
    for n in [99usize, 100, 101] {
        let mut ck = Checker::new(cfg(Level::Ul, 4));
        for _ in 0..n {
            ck.sample(true, &Link::default(), &TlXf::default());
        }
        let mut l = Link::default();
        l.a.valid = true;
        ck.sample(false, &l, &TlXf::default());
        assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::ResetTooShort).count(), usize::from(n < 100), "{n} samples");
        assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::ValidInReset).count(), 1);
        // a second edge: valid may rise
        ck.sample(false, &l, &TlXf::default());
        assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::ValidInReset).count(), 1);
    }
    // the reset counter restarts with every reset
    let mut ck = Checker::new(cfg(Level::Ul, 4));
    for _ in 0..100 {
        ck.sample(true, &Link::default(), &TlXf::default());
    }
    ck.sample(false, &Link::default(), &TlXf::default());
    for _ in 0..5 {
        ck.sample(true, &Link::default(), &TlXf::default());
    }
    ck.sample(false, &Link::default(), &TlXf::default());
    assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::ResetTooShort).count(), 1);
    // a link never reset has no reset to be too short
    let mut ck = Checker::new(cfg(Level::Ul, 4));
    ck.sample(false, &Link::default(), &TlXf::default());
    assert!(ck.violations.is_empty());
}

#[test]
fn x_flags_and_levels() {
    let mut t = T::new(cfg(Level::C, 4));
    let mut x = TlXf::default();
    x.ch[Chan::C.idx()].valid = true;
    x.ch[Chan::D.idx()].ready = true;
    t.ck.sample(false, &Link::default(), &x);
    assert_eq!((t.count(Rule::XValid), t.count(Rule::XReady)), (1, 1));
    // payload X only while valid
    let mut x = TlXf::default();
    x.ch[Chan::A.idx()].payload = true;
    t.ck.sample(false, &Link::default(), &x);
    assert_eq!(t.count(Rule::XPayload), 0);
    let mut l = Link::default();
    l.a = Ch { valid: true, ready: true, beat: t.m(A_GET, 1, 0) };
    t.ck.sample(false, &l, &x);
    assert_eq!(t.count(Rule::XPayload), 1);
    // TL-UL / TL-UH carry nothing on B, C, E; TL-C carries all
    for (level, chan, want) in [(Level::Ul, Chan::B, 1), (Level::Uh, Chan::C, 1), (Level::Uh, Chan::E, 1), (Level::C, Chan::B, 0), (Level::C, Chan::C, 0), (Level::C, Chan::E, 0), (Level::Ul, Chan::A, 0), (Level::Ul, Chan::D, 0)] {
        let mut t = T::new(cfg(level, 4));
        t.send(chan, Beat { size: 2, data: vec![0; 4], mask: 0xf, opcode: if chan == Chan::A || chan == Chan::D { 0 } else { 7 }, ..Default::default() }, false);
        assert_eq!(t.count(Rule::ChannelNotInLevel), want, "{level:?} {chan:?}");
    }
}

/// Which rule a first beat of `opcode` / `param` / `size` / `address` raises on channel A of a link of `level` (only the one named).
fn a_fires(level: Level, f: impl Fn(&mut Beat, &mut TlCfg), r: Rule) -> usize {
    let mut c = cfg(level, 8);
    let mut b = Beat { opcode: A_GET, size: 3, mask: 0xff, data: vec![0; 8], ..Default::default() };
    f(&mut b, &mut c);
    let mut t = T::new(c);
    t.send(Chan::A, b, false);
    t.count(r)
}

#[test]
fn channel_a_opcode_parameter_alignment_and_size_tables() {
    // A-1: legal opcodes per level
    for op in 0u8..8 {
        for (level, ok) in [(Level::Ul, matches!(op, 0 | 1 | 4)), (Level::Uh, op <= 5), (Level::C, true)] {
            assert_eq!(a_fires(level, |b, _| b.opcode = op, Rule::AOpcode), usize::from(!ok), "{level:?} opcode {op}");
        }
    }
    // A-2: the largest legal parameter of each opcode: Arithmetic 4, Logical 3, Intent 1, Acquire 2, the others 0
    for op in 0u8..8 {
        let pmax = match op {
            2 => 4,
            3 => 3,
            5 => 1,
            6 | 7 => 2,
            _ => 0,
        };
        for p in 0u8..8 {
            assert_eq!(a_fires(Level::C, |b, _| (b.opcode, b.param) = (op, p), Rule::AParam), usize::from(p > pmax), "opcode {op} param {p}");
        }
    }
    // alignment: the address is a multiple of 2^size
    for size in 0u8..=3 {
        for addr in 0u64..16 {
            let want = usize::from(addr & ((1 << size) - 1) != 0);
            assert_eq!(a_fires(Level::C, |b, c| {
                b.size = size;
                b.address = addr;
                b.opcode = A_GET;
                c.max_size = 6;
            }, Rule::AAlign), want, "size {size} address {addr}");
        }
    }
    // size: at most the link maximum
    for max in [2u8, 4, 6] {
        for size in 0u8..8 {
            assert_eq!(a_fires(Level::C, |b, c| {
                c.max_size = max;
                b.size = size;
            }, Rule::ASizeRange), usize::from(size > max), "max {max} size {size}");
        }
    }
    // TL-UL messages are single beat: the size is at most log2(width) even if the link maximum is larger
    for size in 0u8..6 {
        assert_eq!(a_fires(Level::Ul, |b, c| {
            c.max_size = 5;
            b.size = size;
            b.opcode = A_GET;
        }, Rule::ASizeRange), usize::from(size > 3), "TL-UL size {size}");
        assert_eq!(a_fires(Level::Uh, |b, c| {
            c.max_size = 5;
            b.size = size;
            b.opcode = A_GET;
        }, Rule::ASizeRange), 0, "TL-UH size {size} is within its maximum");
    }
    // corrupt: only on messages with data
    for op in 0u8..8 {
        let has = matches!(op, 0..=3);
        assert_eq!(a_fires(Level::C, |b, _| (b.opcode, b.corrupt) = (op, true), Rule::ACorruptReserved), usize::from(!has), "opcode {op}");
        assert_eq!(a_fires(Level::C, |b, _| (b.opcode, b.corrupt) = (op, false), Rule::ACorruptReserved), 0);
    }
}

#[test]
fn channel_b_follows_the_same_tables() {
    let b_fires = |f: &dyn Fn(&mut Beat, &mut TlCfg), r: Rule| {
        let mut c = cfg(Level::C, 8);
        let mut b = Beat { opcode: B_PROBE_BLOCK, size: 3, mask: 0xff, data: vec![0; 8], ..Default::default() };
        f(&mut b, &mut c);
        let mut t = T::new(c);
        t.send(Chan::B, b, false);
        t.count(r)
    };
    for op in 0u8..8 {
        let pmax = match op {
            2 => 4,
            3 => 3,
            5 => 1,
            6 | 7 => 2,
            _ => 0,
        };
        for p in 0u8..8 {
            assert_eq!(b_fires(&|b, _| (b.opcode, b.param) = (op, p), Rule::BParam), usize::from(p > pmax), "opcode {op} param {p}");
        }
        assert_eq!(b_fires(&|b, _| (b.opcode, b.corrupt) = (op, true), Rule::BCorruptReserved), usize::from(!matches!(op, 0..=3)), "opcode {op}");
    }
    for size in 0u8..3 {
        for addr in 0u64..8 {
            assert_eq!(b_fires(&|b, _| (b.size, b.address, b.opcode) = (size, addr, B_PROBE_PERM), Rule::BAlign), usize::from(addr & ((1 << size) - 1) != 0), "size {size} address {addr}");
        }
    }
    for max in [3u8, 5] {
        for size in 0u8..8 {
            assert_eq!(b_fires(&|b, c| {
                c.max_size = max;
                b.size = size;
            }, Rule::BSizeRange), usize::from(size > max), "max {max} size {size}");
            assert_eq!(b_fires(&|b, c| {
                c.max_size = max;
                b.size = size;
            }, Rule::ASizeRange), 0, "a size error on B is not an A rule");
        }
    }
}

#[test]
fn channels_c_and_d_tables() {
    let c_fires = |f: &dyn Fn(&mut Beat), r: Rule| {
        let mut t = T::new(cfg(Level::C, 8));
        let mut b = Beat { opcode: C_ACCESS_ACK, size: 3, data: vec![0; 8], ..Default::default() };
        f(&mut b);
        t.send(Chan::C, b, false);
        t.count(r)
    };
    for op in 0u8..10 {
        let ok = matches!(op, 0 | 1 | 2 | 4 | 5 | 6 | 7);
        assert_eq!(c_fires(&|b| b.opcode = op, Rule::COpcode), usize::from(!ok), "C opcode {op}");
        let pmax = if matches!(op, 4..=7) { 5 } else { 0 };
        for p in 0u8..8 {
            assert_eq!(c_fires(&|b| (b.opcode, b.param) = (op, p), Rule::CParam), usize::from(p > pmax), "C opcode {op} param {p}");
        }
        assert_eq!(c_fires(&|b| (b.opcode, b.corrupt) = (op, true), Rule::CCorruptReserved), usize::from(!matches!(op, 1 | 5 | 7)), "C opcode {op} corrupt");
    }
    for size in 0u8..3 {
        for addr in 0u64..8 {
            assert_eq!(c_fires(&|b| (b.size, b.address) = (size, addr), Rule::CAlign), usize::from(addr & ((1 << size) - 1) != 0));
        }
    }
    let d_fires = |level: Level, f: &dyn Fn(&mut Beat), r: Rule| {
        let mut t = T::new(cfg(level, 8));
        let mut b = Beat { opcode: D_ACCESS_ACK, size: 3, data: vec![0; 8], ..Default::default() };
        f(&mut b);
        t.send(Chan::D, b, false);
        t.count(r)
    };
    for op in 0u8..8 {
        for (level, ok) in [(Level::Ul, matches!(op, 0 | 1)), (Level::Uh, matches!(op, 0..=2)), (Level::C, matches!(op, 0..=2 | 4..=6))] {
            assert_eq!(d_fires(level, &|b| b.opcode = op, Rule::DOpcode), usize::from(!ok), "{level:?} D opcode {op}");
        }
        let pmax = if matches!(op, 4 | 5) { 2 } else { 0 };
        for p in 0u8..5 {
            assert_eq!(d_fires(Level::C, &|b| (b.opcode, b.param) = (op, p), Rule::DParam), usize::from(p > pmax), "D opcode {op} param {p}");
        }
        assert_eq!(d_fires(Level::C, &|b| (b.opcode, b.corrupt) = (op, true), Rule::DCorruptReserved), usize::from(!matches!(op, 1 | 5)), "D opcode {op} corrupt");
        // a denied response with data must mark the beats corrupt
        assert_eq!(d_fires(Level::C, &|b| (b.opcode, b.denied, b.corrupt) = (op, true, false), Rule::DeniedNeedsCorrupt), usize::from(matches!(op, 1 | 5)), "D opcode {op} denied");
        assert_eq!(d_fires(Level::C, &|b| (b.opcode, b.denied, b.corrupt) = (op, true, true), Rule::DeniedNeedsCorrupt), 0);
        assert_eq!(d_fires(Level::C, &|b| (b.opcode, b.denied, b.corrupt) = (op, false, false), Rule::DeniedNeedsCorrupt), 0);
    }
}

#[test]
fn mask_rules() {
    // 8-byte bus: a 2-byte access at address 2 uses lanes 2 and 3
    let run = |op: u8, chan: Chan, mask: u128| {
        let mut t = T::new(cfg(Level::C, 8));
        let b = Beat { opcode: op, size: 1, address: 2, mask, data: vec![0; 8], ..Default::default() };
        t.send(chan, b, false);
        t
    };
    for (mask, outside, uncovered) in [(0b1100u128, 0, 0), (0b0100, 0, 1), (0b1000, 0, 1), (0b11100, 1, 0), (0b1101, 1, 0), (0b0, 0, 1), (0b1_0000, 1, 1)] {
        let t = run(A_GET, Chan::A, mask);
        assert_eq!((t.count(Rule::AMaskInactive), t.count(Rule::AMaskActive)), (outside, uncovered), "A Get mask {mask:#b}");
        let t = run(A_PUT_FULL, Chan::A, mask);
        assert_eq!((t.count(Rule::AMaskInactive), t.count(Rule::AMaskActive)), (outside, uncovered), "A PutFull mask {mask:#b}");
        // a partial put may leave active lanes out, never set inactive ones
        let t = run(A_PUT_PARTIAL, Chan::A, mask);
        assert_eq!((t.count(Rule::AMaskInactive), t.count(Rule::AMaskActive)), (outside, 0), "A PutPartial mask {mask:#b}");
        // channel B has one rule for both
        let t = run(B_PROBE_BLOCK, Chan::B, mask);
        assert_eq!(t.count(Rule::BMask), outside + uncovered, "B mask {mask:#b}");
    }
    // a message that spans the bus uses every lane
    let mut t = T::new(cfg(Level::C, 8));
    t.send(Chan::A, Beat { opcode: A_GET, size: 3, address: 0, mask: 0xff, data: vec![0; 8], ..Default::default() }, false);
    assert!(t.ck.violations.is_empty(), "{:?}", names(&t.ck));
    let mut t = T::new(cfg(Level::C, 8));
    t.send(Chan::A, Beat { opcode: A_GET, size: 3, address: 0, mask: 0x7f, data: vec![0; 8], ..Default::default() }, false);
    assert_eq!(t.count(Rule::AMaskActive), 1);
}

#[test]
fn bursts_are_tracked_beat_by_beat() {
    // a 4-beat PutFull on an 8-byte bus (size 5)
    let put = |t: &T| Beat { opcode: A_PUT_FULL, size: 5, source: 2, address: 0x20, mask: 0xff, data: vec![0; 8], param: 0, sink: 0, ..t.m(A_PUT_FULL, 2, 0x20) };
    let mut t = T::new(cfg(Level::Uh, 8));
    let b = put(&t);
    t.a(b.clone());
    assert_eq!((t.ck.stats.bursts[0], t.ck.stats.messages[0], t.ck.inflight()), (1, 0, 1), "in progress after the first beat");
    t.a(b.clone());
    t.a(b.clone());
    assert_eq!(t.ck.stats.messages[0], 0);
    t.a(b.clone());
    assert_eq!((t.ck.stats.messages[0], t.ck.stats.bursts[0]), (1, 1));
    assert!(t.ck.violations.is_empty(), "{:?}", names(&t.ck));
    // a beat that is valid but not accepted does not advance the burst
    let mut t = T::new(cfg(Level::Uh, 8));
    t.a(b.clone());
    t.send(Chan::A, b.clone(), false);
    t.send(Chan::A, b.clone(), false);
    t.a(b.clone());
    t.a(b.clone());
    assert_eq!(t.ck.stats.messages[0], 0);
    assert_eq!(t.ck.stats.stall_cycles[0], 2);
    t.a(b.clone());
    assert_eq!(t.ck.stats.messages[0], 1);
    // each control field alone, on the second beat
    let ch: Vec<(&str, Box<dyn Fn(&mut Beat)>)> = vec![
        ("opcode", Box::new(|b| b.opcode = A_PUT_PARTIAL)),
        ("param", Box::new(|b| b.param = 1)),
        ("size", Box::new(|b| b.size = 4)),
        ("source", Box::new(|b| b.source = 3)),
        ("address", Box::new(|b| b.address = 0x28)),
        ("sink", Box::new(|b| b.sink = 1)),
        ("denied", Box::new(|b| b.denied = true)),
    ];
    for (what, f) in ch {
        let mut t = T::new(cfg(Level::Uh, 8));
        let b0 = put(&t);
        t.a(b0.clone());
        let mut b1 = b0.clone();
        f(&mut b1);
        t.a(b1);
        assert_eq!(t.count(Rule::BurstControlChange), 1, "{what}: {:?}", names(&t.ck));
    }
    // data and mask are free to change
    let mut t = T::new(cfg(Level::Uh, 8));
    t.a(put(&t));
    t.a(Beat { data: vec![9; 8], mask: 0x0f, ..put(&t) });
    assert_eq!(t.count(Rule::BurstControlChange), 0);
    // a message without data is one beat whatever its size; a response with data on D is a burst
    let mut t = T::new(cfg(Level::Uh, 8));
    t.a(Beat { opcode: A_GET, size: 5, ..put(&t) });
    assert_eq!((t.ck.stats.messages[0], t.ck.stats.bursts[0]), (1, 0));
    // the burst of one channel does not disturb another
    let mut t = T::new(cfg(Level::Uh, 8));
    t.a(put(&t));
    t.a(Beat { source: 3, address: 0x40, ..t.m(A_GET, 3, 0x40) });
    assert_eq!(t.count(Rule::BurstControlChange), 1, "the second beat of the burst is whatever arrives next on the channel");
    // an unfinished burst at the end
    let mut t = T::new(cfg(Level::Uh, 8));
    t.a(put(&t));
    t.ck.finish();
    assert_eq!(t.count(Rule::OutstandingAtEnd), 1);
}

#[test]
fn responses_are_matched_to_their_requests() {
    // every request opcode and the response opcodes that answer it
    let cases: [(u8, &[u8]); 7] = [
        (A_PUT_FULL, &[D_ACCESS_ACK]),
        (A_PUT_PARTIAL, &[D_ACCESS_ACK]),
        (A_ARITH, &[D_ACCESS_ACK_DATA]),
        (A_LOGIC, &[D_ACCESS_ACK_DATA]),
        (A_GET, &[D_ACCESS_ACK_DATA]),
        (A_INTENT, &[D_HINT_ACK]),
        (A_ACQUIRE_BLOCK, &[D_GRANT, D_GRANT_DATA]),
    ];
    for (rq, ok) in cases {
        for rsp in [D_ACCESS_ACK, D_ACCESS_ACK_DATA, D_HINT_ACK, D_GRANT, D_GRANT_DATA] {
            let mut t = T::new(cfg(Level::C, 8));
            let mut q = t.m(rq, 1, 0);
            if rq == A_ACQUIRE_BLOCK {
                q.size = 3;
            }
            t.a(q);
            let r = Beat { opcode: rsp, source: 1, size: 3, sink: 1, data: vec![0; 8], param: CAP_TOT, ..Default::default() };
            t.send(Chan::D, r, false);
            assert_eq!(t.count(Rule::ResponseMismatch), usize::from(!ok.contains(&rsp)), "request {rq} response {rsp}: {:?}", names(&t.ck));
        }
    }
    // Acquire Perm is answered by a Grant (no data)
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_ACQUIRE_PERM, 1, 0));
    t.send(Chan::D, Beat { opcode: D_GRANT_DATA, source: 1, size: 3, sink: 1, data: vec![0; 8], ..Default::default() }, false);
    assert_eq!(t.count(Rule::ResponseMismatch), 1);
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_ACQUIRE_PERM, 1, 0));
    t.send(Chan::D, Beat { opcode: D_GRANT, source: 1, size: 3, sink: 1, ..Default::default() }, false);
    assert_eq!(t.count(Rule::ResponseMismatch), 0);
    // the size must match
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 1, 0));
    t.send(Chan::D, Beat { opcode: D_ACCESS_ACK_DATA, source: 1, size: 2, data: vec![0; 8], ..Default::default() }, false);
    assert_eq!(t.count(Rule::ResponseMismatch), 1);
    // no request, wrong source
    let mut t = T::new(cfg(Level::C, 8));
    t.send(Chan::D, Beat { opcode: D_ACCESS_ACK, source: 1, size: 3, ..Default::default() }, false);
    assert_eq!(t.count(Rule::ResponseNoRequest), 1);
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 1, 0));
    t.send(Chan::D, Beat { opcode: D_ACCESS_ACK_DATA, source: 2, size: 3, data: vec![0; 8], ..Default::default() }, false);
    assert_eq!(t.count(Rule::ResponseNoRequest), 1);
    // ReleaseAck: needs a Release of that source, of the same size
    for (rel_size, ack_size, none, want_mismatch) in [(3u8, 3u8, false, 0usize), (3, 2, false, 1), (3, 3, true, 0)] {
        let mut t = T::new(cfg(Level::C, 8));
        if !none {
            t.c(Beat { opcode: C_RELEASE, param: REPORT_NTON, size: rel_size, source: 1, address: 0, ..Default::default() });
        }
        t.send(Chan::D, Beat { opcode: D_RELEASE_ACK, source: 1, size: ack_size, ..Default::default() }, false);
        assert_eq!((t.count(Rule::ResponseNoRequest), t.count(Rule::ResponseMismatch)), (usize::from(none), want_mismatch), "release {rel_size} ack {ack_size} none {none}");
    }
}

#[test]
fn grants_must_carry_the_permission_asked_for() {
    // NtoB asks for Branch at least; NtoT and BtoT ask for Trunk; denied grants are not judged
    for (grow, need_t) in [(GROW_NTOB, false), (GROW_NTOT, true), (GROW_BTOT, true)] {
        for cap in [CAP_TOT, CAP_TOB, CAP_TON] {
            for denied in [false, true] {
                let mut t = T::new(cfg(Level::C, 8));
                if grow == GROW_BTOT {
                    acquire(&mut t, 5, 5, GROW_NTOB, CAP_TOB, 0x40);
                }
                let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0x40);
                q.size = 3;
                q.param = grow;
                t.a(q);
                let r = Beat { opcode: D_GRANT_DATA, source: 1, size: 3, sink: 1, param: cap, denied, corrupt: denied, data: vec![0; 8], ..Default::default() };
                t.send(Chan::D, r, false);
                let insufficient = !denied && (cap == CAP_TON || (need_t && cap == CAP_TOB));
                assert_eq!(t.count(Rule::GrantInsufficient), usize::from(insufficient), "grow {grow} cap {cap} denied {denied}: {:?}", names(&t.ck));
            }
        }
    }
}

/// Acquire + GrantData + GrantAck for source / sink.
fn acquire(t: &mut T, source: u32, sink: u32, grow: u8, cap: u8, addr: u64) {
    let mut q = t.m(A_ACQUIRE_BLOCK, source, addr);
    q.size = t.cfg.log2w().max(3);
    q.param = grow;
    t.a(q);
    let g = Beat { opcode: D_GRANT_DATA, source, size: t.cfg.log2w().max(3), sink, param: cap, data: vec![0; t.cfg.data_bytes], ..Default::default() };
    t.d(g);
    t.e(sink);
}

fn release(t: &mut T, source: u32, param: u8, addr: u64) {
    t.c(Beat { opcode: C_RELEASE, param, size: t.cfg.log2w(), source, address: addr, ..Default::default() });
    t.d(Beat { opcode: D_RELEASE_ACK, source, size: t.cfg.log2w(), ..Default::default() });
}

#[test]
fn permissions_are_tracked_per_agent_and_block() {
    let mut t = T::new(cfg(Level::C, 8));
    assert_eq!(t.ck.perm_of(0x40), Perm::N);
    acquire(&mut t, 1, 1, GROW_NTOB, CAP_TOB, 0x40);
    assert_eq!(t.ck.perm_of(0x40), Perm::B);
    // the block is 64 bytes: the whole block, nothing else
    assert_eq!((t.ck.perm_of(0x7f), t.ck.perm_of(0x3f), t.ck.perm_of(0x80)), (Perm::B, Perm::N, Perm::N));
    // an Acquire must start from the state the link has: BtoT from B is fine, NtoT from B is not
    acquire(&mut t, 2, 2, GROW_BTOT, CAP_TOT, 0x40);
    assert_eq!(t.ck.perm_of(0x40), Perm::T);
    assert!(t.ck.violations.is_empty(), "{:?}", names(&t.ck));
    acquire(&mut t, 3, 3, GROW_NTOB, CAP_TOB, 0x40);
    assert_eq!(t.count(Rule::AcquireFromState), 1, "{:?}", names(&t.ck));
    // a Release reports the state it leaves: TtoB from T (the link has B now, so this is wrong)
    release(&mut t, 4, PRUNE_TTON, 0x40);
    assert_eq!(t.count(Rule::PermTransition), 1, "{:?}", names(&t.ck));
    assert_eq!(t.ck.perm_of(0x40), Perm::N, "to N removes the entry");
    // a correct sequence
    let mut t = T::new(cfg(Level::C, 8));
    acquire(&mut t, 1, 1, GROW_NTOT, CAP_TOT, 0x100);
    release(&mut t, 1, PRUNE_TTOB, 0x100);
    assert_eq!(t.ck.perm_of(0x100), Perm::B);
    release(&mut t, 1, PRUNE_BTON, 0x100);
    assert_eq!(t.ck.perm_of(0x100), Perm::N);
    assert!(t.ck.violations.is_empty(), "{:?}", names(&t.ck));
    // a Grant cap of N removes the entry, a denied Grant changes nothing
    let mut t = T::new(cfg(Level::C, 8));
    acquire(&mut t, 1, 1, GROW_NTOB, CAP_TOB, 0x40);
    let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0x40);
    q.size = 3;
    q.param = GROW_BTOT;
    t.a(q);
    t.d(Beat { opcode: D_GRANT_DATA, source: 1, size: 3, sink: 2, param: CAP_TOT, denied: true, corrupt: true, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.ck.perm_of(0x40), Perm::B, "denied");
    t.e(2);
    // agents behind a crossbar: source >> agent_shift names the agent
    let mut c = cfg(Level::C, 8);
    c.agent_shift = 2;
    let mut t = T::new(c);
    acquire(&mut t, 1, 1, GROW_NTOB, CAP_TOB, 0x40);
    acquire(&mut t, 5, 2, GROW_NTOT, CAP_TOT, 0x40);
    assert_eq!((t.ck.perm_of_agent(0, 0x40), t.ck.perm_of_agent(1, 0x40), t.ck.perm_of_agent(2, 0x40)), (Perm::B, Perm::T, Perm::N));
    assert_eq!(t.ck.perm_of(0x40), Perm::B);
    assert!(t.ck.violations.is_empty(), "{:?}", names(&t.ck));
    // a different block size
    let mut c = cfg(Level::C, 8);
    c.block_log2 = 4;
    c.max_size = 4;
    let mut t = T::new(c);
    acquire(&mut t, 1, 1, GROW_NTOB, CAP_TOB, 0x10);
    assert_eq!((t.ck.perm_of(0x1f), t.ck.perm_of(0x0f), t.ck.perm_of(0x20)), (Perm::B, Perm::N, Perm::N));
}

#[test]
fn inflight_work_is_counted_by_kind_and_ended_by_its_answer() {
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 1, 0x00));
    assert_eq!(t.ck.inflight(), 1);
    t.c(Beat { opcode: C_RELEASE, param: REPORT_NTON, size: 3, source: 2, address: 0x80, ..Default::default() });
    assert_eq!(t.ck.inflight(), 2);
    t.b(Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source: 3, address: 0x1000, mask: 0xff, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.ck.inflight(), 3);
    t.ck.finish();
    let v = t.ck.violations.iter().find(|v| v.rule == Rule::OutstandingAtEnd).expect("SYS-2");
    assert!(v.msg.starts_with("1 A, 1 C, 1 B, 0 Grant(s)"), "{}", v.msg);
    // answers end them: AccessAckData (D), ReleaseAck (D), ProbeAck (C)
    t.d(Beat { opcode: D_ACCESS_ACK_DATA, source: 1, size: 3, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.ck.inflight(), 2);
    t.d(Beat { opcode: D_RELEASE_ACK, source: 2, size: 3, ..Default::default() });
    assert_eq!(t.ck.inflight(), 1);
    t.c(Beat { opcode: C_PROBE_ACK, param: REPORT_NTON, size: 6, source: 3, address: 0x1000, ..Default::default() });
    assert_eq!(t.ck.inflight(), 0);
    assert_eq!(t.ck.stats.max_inflight, 3);
    assert!(t.count(Rule::ProbeAckMatch) == 0 && t.count(Rule::UpdateRespOpcode) == 0 && t.count(Rule::UpdateRespSize) == 0, "{:?}", names(&t.ck));
    // a Grant waits for its GrantAck
    let mut t = T::new(cfg(Level::C, 8));
    let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0);
    q.size = 3;
    t.a(q);
    t.d(Beat { opcode: D_GRANT_DATA, source: 1, size: 3, sink: 4, param: CAP_TOB, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.ck.inflight(), 1);
    t.e(4);
    assert_eq!(t.ck.inflight(), 0);
    t.e(4);
    assert_eq!(t.count(Rule::GrantAckMismatch), 1);
    // reset clears everything
    let mut t = T::new(cfg(Level::C, 8));
    acquire(&mut t, 1, 1, GROW_NTOB, CAP_TOB, 0x40);
    t.a(t.m(A_GET, 2, 0));
    t.c(Beat { opcode: C_RELEASE, param: REPORT_BTOB, size: 3, source: 5, address: 0x40, ..Default::default() });
    for _ in 0..100 {
        t.ck.sample(true, &Link::default(), &TlXf::default());
    }
    assert_eq!((t.ck.inflight(), t.ck.perm_of(0x40)), (0, Perm::N));
    t.idle();
    t.ck.finish();
    assert_eq!(t.count(Rule::OutstandingAtEnd), 0);
}

#[test]
fn update_responses_on_c_answer_the_b_request() {
    let probe = |t: &T| Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source: 3, address: 0x1000, mask: 0xff, data: vec![0; 8], ..t.m(B_PROBE_BLOCK, 3, 0x1000) };
    for (rsp, size, want_op, want_size) in [(C_PROBE_ACK, 6u8, 0usize, 0usize), (C_PROBE_ACK_DATA, 6, 0, 0), (C_ACCESS_ACK, 6, 1, 0), (C_PROBE_ACK, 5, 0, 1)] {
        let mut t = T::new(cfg(Level::C, 8));
        let p = probe(&t);
        t.b(p);
        t.c(Beat { opcode: rsp, param: REPORT_NTON, size, source: 3, address: 0x1000, data: vec![0; 8], ..Default::default() });
        assert_eq!((t.count(Rule::UpdateRespOpcode), t.count(Rule::UpdateRespSize)), (want_op, want_size), "{rsp} size {size}");
    }
    // a ProbeAck for a Probe that was never sent, and the same source at another address
    let mut t = T::new(cfg(Level::C, 8));
    t.c(Beat { opcode: C_PROBE_ACK, param: REPORT_NTON, size: 6, source: 3, address: 0x1000, ..Default::default() });
    assert_eq!(t.count(Rule::ProbeAckMatch), 1);
    let mut t = T::new(cfg(Level::C, 8));
    let p = probe(&t);
    t.b(p.clone());
    t.c(Beat { opcode: C_PROBE_ACK, param: REPORT_NTON, size: 6, source: 3, address: 0x1040, ..Default::default() });
    assert_eq!(t.count(Rule::ProbeAckMatch), 1);
    // two Probes of the same source and address
    let mut t = T::new(cfg(Level::C, 8));
    let p = probe(&t);
    t.b(p.clone());
    t.b(p);
    assert_eq!(t.count(Rule::BProbeInflight), 1);
    // an Acquire of a block with a Probe unanswered is judged leniently
    let mut t = T::new(cfg(Level::C, 8));
    acquire(&mut t, 1, 1, GROW_NTOT, CAP_TOT, 0x1000);
    let p = probe(&t);
    t.b(Beat { source: 1, ..p });
    let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0x1000);
    q.size = 3;
    q.param = GROW_NTOB;
    t.a(q);
    assert_eq!(t.count(Rule::AcquireFromState), 0, "{:?}", names(&t.ck));
}

#[test]
fn in_flight_sources_sinks_and_releases_are_unique() {
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 1, 0));
    t.a(t.m(A_GET, 1, 8));
    assert_eq!(t.count(Rule::ASourceInflight), 1);
    t.a(t.m(A_GET, 2, 8));
    assert_eq!(t.count(Rule::ASourceInflight), 1);
    let mut t = T::new(cfg(Level::C, 8));
    let rel = Beat { opcode: C_RELEASE, param: REPORT_NTON, size: 3, source: 1, address: 0, ..Default::default() };
    t.c(rel.clone());
    t.c(rel.clone());
    assert_eq!(t.count(Rule::ReleaseInflight), 1);
    t.c(Beat { source: 2, ..rel });
    assert_eq!(t.count(Rule::ReleaseInflight), 1);
    // two Grants to the same sink
    let mut t = T::new(cfg(Level::C, 8));
    for s in [1u32, 2] {
        let mut q = t.m(A_ACQUIRE_BLOCK, s, 0x40 * u64::from(s));
        q.size = 3;
        t.a(q);
    }
    let g = |s: u32| Beat { opcode: D_GRANT_DATA, source: s, size: 3, sink: 4, param: CAP_TOB, data: vec![0; 8], ..Default::default() };
    t.d(g(1));
    assert_eq!(t.count(Rule::SinkInflight), 0);
    t.d(g(2));
    assert_eq!(t.count(Rule::SinkInflight), 1);
}

#[test]
fn statistics_are_exact() {
    let mut t = T::new(cfg(Level::C, 8));
    assert_eq!(t.ck.stats.samples, 101);
    let mut q = t.m(A_ARITH, 1, 0);
    q.param = ARITH_ADD;
    t.a(q);
    t.a(Beat { opcode: A_INTENT, param: 0, size: 3, source: 2, ..t.m(A_INTENT, 2, 8) });
    t.a(Beat { opcode: A_LOGIC, param: LOGIC_XOR, size: 3, source: 3, ..t.m(A_LOGIC, 3, 16) });
    assert_eq!((t.ck.stats.atomics, t.ck.stats.hints), (2, 1));
    t.d(Beat { opcode: D_ACCESS_ACK_DATA, source: 1, size: 3, data: vec![0; 8], ..Default::default() });
    t.d(Beat { opcode: D_HINT_ACK, source: 2, size: 3, ..Default::default() });
    // a denied response, out of order
    t.d(Beat { opcode: D_ACCESS_ACK_DATA, source: 3, size: 3, denied: true, corrupt: true, data: vec![0; 8], ..Default::default() });
    assert_eq!((t.ck.stats.denied, t.ck.stats.corrupt_beats), (1, 1));
    assert_eq!(t.ck.stats.reordered, 0);
    assert_eq!(t.ck.stats.messages, [3, 0, 0, 3, 0]);
    // responses that overtake: request 5 then 6, answered 6 then 5
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 5, 0));
    t.a(t.m(A_GET, 6, 8));
    let ack = |s: u32| Beat { opcode: D_ACCESS_ACK_DATA, source: s, size: 3, data: vec![0; 8], ..Default::default() };
    t.d(ack(6));
    assert_eq!(t.ck.stats.reordered, 0);
    t.d(ack(5));
    assert_eq!(t.ck.stats.reordered, 1);
    // grants, probes, releases
    let mut t = T::new(cfg(Level::C, 8));
    acquire(&mut t, 1, 1, GROW_NTOB, CAP_TOB, 0x40);
    release(&mut t, 1, PRUNE_BTON, 0x40);
    t.b(Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source: 1, address: 0x80, mask: 0xff, data: vec![0; 8], ..Default::default() });
    assert_eq!((t.ck.stats.grants, t.ck.stats.releases, t.ck.stats.probes), (1, 1, 1));
    assert_eq!(t.ck.stats.messages, [1, 1, 1, 2, 1]);
    // an error-free corrupt data beat counts, one without data does not
    let mut t = T::new(cfg(Level::C, 8));
    t.send(Chan::A, Beat { opcode: A_PUT_FULL, corrupt: true, source: 1, size: 3, mask: 0xff, data: vec![0; 8], ..Default::default() }, true);
    assert_eq!(t.ck.stats.corrupt_beats, 1);
    t.send(Chan::A, Beat { opcode: A_GET, corrupt: true, source: 2, size: 3, mask: 0xff, data: vec![0; 8], ..Default::default() }, true);
    assert_eq!(t.ck.stats.corrupt_beats, 1);
}

#[test]
fn watchdog_counts_idle_samples_with_work_in_flight() {
    for timeout in [1u32, 4, 9] {
        let mut c = cfg(Level::C, 8);
        c.timeout = timeout;
        let mut t = T::new(c);
        t.a(t.m(A_GET, 1, 0));
        let mut first = None;
        for i in 0..30u32 {
            t.idle();
            if first.is_none() && t.count(Rule::Timeout) > 0 {
                first = Some(i + 1);
            }
        }
        assert_eq!(first, Some(timeout + 1), "timeout {timeout}");
        assert_eq!(t.count(Rule::Timeout), 1);
    }
    // a beat that is valid but not accepted is not progress; an accepted beat is
    let mut c = cfg(Level::C, 8);
    c.timeout = 3;
    let mut t = T::new(c.clone());
    t.a(t.m(A_GET, 1, 0));
    for _ in 0..3 {
        t.idle();
    }
    t.a(t.m(A_GET, 2, 8));
    for _ in 0..3 {
        t.idle();
    }
    assert_eq!(t.count(Rule::Timeout), 0, "{:?}", names(&t.ck));
    t.idle();
    assert_eq!(t.count(Rule::Timeout), 1);
    let mut t = T::new(c.clone());
    t.a(t.m(A_GET, 1, 0));
    for _ in 0..3 {
        t.idle();
    }
    t.send(Chan::A, t.m(A_GET, 2, 8), false);
    t.idle();
    assert_eq!(t.count(Rule::Timeout), 1, "a stalled beat is not progress");
    // nothing in flight: no watchdog; timeout 0: off
    let mut t = T::new(c);
    for _ in 0..20 {
        t.idle();
    }
    assert_eq!(t.count(Rule::Timeout), 0);
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 1, 0));
    for _ in 0..50 {
        t.idle();
    }
    assert_eq!(t.count(Rule::Timeout), 0);
    // a reset restarts the count
    let mut c = cfg(Level::C, 8);
    c.timeout = 2;
    let mut t = T::new(c);
    t.a(t.m(A_GET, 1, 0));
    t.idle();
    t.idle();
    for _ in 0..100 {
        t.ck.sample(true, &Link::default(), &TlXf::default());
    }
    t.idle();
    t.a(t.m(A_GET, 1, 0));
    t.idle();
    t.idle();
    assert_eq!(t.count(Rule::Timeout), 0, "{:?}", names(&t.ck));
}

#[test]
fn a_monitor_that_was_never_reset_has_counted_no_stall() {
    // SYS-1 comes at the (timeout + 1)-th idle sample after the request was accepted
    for timeout in [1u32, 3] {
        let mut c = cfg(Level::C, 8);
        c.timeout = timeout;
        let mut ck = Checker::new(c.clone());
        let t = T { ck: Checker::new(c.clone()), cfg: c };
        let q = t.m(A_GET, 1, 0);
        let mut l = Link::default();
        l.a = Ch { valid: true, ready: true, beat: q };
        ck.sample(false, &l, &TlXf::default());
        let mut first = None;
        for i in 1..=20u32 {
            ck.sample(false, &Link::default(), &TlXf::default());
            if first.is_none() && ck.violations.iter().any(|v| v.rule == Rule::Timeout) {
                first = Some(i);
            }
        }
        assert_eq!(first, Some(timeout + 1), "timeout {timeout}");
    }
}

#[test]
fn reset_forgets_bursts_probes_grants_and_the_length_of_the_previous_reset() {
    let reset = |t: &mut T, n: usize| {
        for _ in 0..n {
            t.ck.sample(true, &Link::default(), &TlXf::default());
        }
    };
    // half a burst
    let mut t = T::new(cfg(Level::Uh, 8));
    let mut put = t.m(A_PUT_FULL, 2, 0x20);
    put.size = 5;
    t.a(put);
    reset(&mut t, 100);
    t.idle();
    let g = t.m(A_GET, 3, 0x40);
    t.a(g);
    assert_eq!(t.count(Rule::BurstControlChange), 0, "{:?}", names(&t.ck));
    // a pending Probe and an unacknowledged Grant
    let mut t = T::new(cfg(Level::C, 8));
    t.b(Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source: 3, address: 0x1000, mask: 0xff, data: vec![0; 8], ..Default::default() });
    let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0x40);
    q.size = 3;
    t.a(q);
    t.d(Beat { opcode: D_GRANT_DATA, source: 1, size: 3, sink: 4, param: CAP_TOB, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.ck.inflight(), 2);
    reset(&mut t, 100);
    t.idle();
    assert_eq!(t.ck.inflight(), 0);
    t.ck.finish();
    assert_eq!(t.count(Rule::OutstandingAtEnd), 0);
    t.b(Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source: 3, address: 0x1000, mask: 0xff, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.count(Rule::BProbeInflight), 0);
    let mut q = t.m(A_ACQUIRE_BLOCK, 2, 0x80);
    q.size = 3;
    t.a(q);
    t.d(Beat { opcode: D_GRANT_DATA, source: 2, size: 3, sink: 4, param: CAP_TOB, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.count(Rule::SinkInflight), 0);
    // each reset period is measured alone, and has its own exempt first sample
    let mut ck = Checker::new(cfg(Level::Ul, 4));
    let mut l = Link::default();
    l.a.valid = true;
    for _ in 0..100 {
        ck.sample(true, &Link::default(), &TlXf::default());
    }
    ck.sample(false, &Link::default(), &TlXf::default());
    ck.sample(true, &l, &TlXf::default());
    assert!(ck.violations.is_empty(), "the first sample of the second reset: {:?}", names(&ck));
    for _ in 0..98 {
        ck.sample(true, &Link::default(), &TlXf::default());
    }
    ck.sample(false, &Link::default(), &TlXf::default());
    assert_eq!(ck.violations.iter().filter(|v| v.rule == Rule::ResetTooShort).count(), 1, "99 samples");
}

#[test]
fn response_order_statistic_counts_releases_too() {
    let mut t = T::new(cfg(Level::C, 8));
    t.a(t.m(A_GET, 1, 0));
    t.c(Beat { opcode: C_RELEASE, param: REPORT_NTON, size: 3, source: 2, address: 0x80, ..Default::default() });
    t.d(Beat { opcode: D_RELEASE_ACK, source: 2, size: 3, ..Default::default() });
    assert_eq!(t.ck.stats.reordered, 0);
    t.d(Beat { opcode: D_ACCESS_ACK_DATA, source: 1, size: 3, data: vec![0; 8], ..Default::default() });
    assert_eq!(t.ck.stats.reordered, 1, "the Get was requested before the Release, answered after it");
}

#[test]
fn an_acquire_is_excused_only_by_a_probe_of_its_own_agent_and_block() {
    let probe = |t: &mut T, source: u32, addr: u64| {
        t.b(Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source, address: addr, mask: 0xff, data: vec![0; 8], ..Default::default() });
    };
    let setup = || {
        let mut c = cfg(Level::C, 8);
        c.agent_shift = 2;
        let mut t = T::new(c);
        acquire(&mut t, 1, 1, GROW_NTOT, CAP_TOT, 0x40);
        t
    };
    // the agent holds T; an Acquire NtoB claims N: wrong, unless a Probe of that agent and block is unanswered
    let wrong_acquire = |t: &mut T| {
        let mut q = t.m(A_ACQUIRE_BLOCK, 2, 0x40);
        q.size = 3;
        q.param = GROW_NTOB;
        t.a(q);
    };
    let mut t = setup();
    wrong_acquire(&mut t);
    assert_eq!(t.count(Rule::AcquireFromState), 1, "no probe");
    let mut t = setup();
    probe(&mut t, 1, 0x40);
    wrong_acquire(&mut t);
    assert_eq!(t.count(Rule::AcquireFromState), 0, "a Probe of this agent and block is unanswered: {:?}", names(&t.ck));
    let mut t = setup();
    probe(&mut t, 5, 0x40);
    wrong_acquire(&mut t);
    assert_eq!(t.count(Rule::AcquireFromState), 1, "a Probe of another agent");
    let mut t = setup();
    probe(&mut t, 1, 0x1000);
    wrong_acquire(&mut t);
    assert_eq!(t.count(Rule::AcquireFromState), 1, "a Probe of another block");
    // behind a network (agent_shift below 32, even 31) an Acquire may assume less than the link holds... or rather more
    for shift in [31u32, 2] {
        let mut c = cfg(Level::C, 8);
        c.agent_shift = shift;
        let mut t = T::new(c);
        let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0x40);
        q.size = 3;
        q.param = GROW_BTOT;
        t.a(q);
        assert_eq!(t.count(Rule::AcquireFromState), 0, "agent_shift {shift}: the Acquire assumed more than the link has");
    }
    let mut t = T::new(cfg(Level::C, 8));
    let mut q = t.m(A_ACQUIRE_BLOCK, 1, 0x40);
    q.size = 3;
    q.param = GROW_BTOT;
    t.a(q);
    assert_eq!(t.count(Rule::AcquireFromState), 1, "one agent per link: exact");
}
