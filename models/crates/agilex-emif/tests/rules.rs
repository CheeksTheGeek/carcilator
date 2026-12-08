// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative, one at-limit and one picosecond-exact test per rule and family, on hand-made pin sequences (the monitor sees only the pins).
//! `neg`: the sequence breaks exactly the rule (and no other); `limit`: the closest legal sequence gives no violation; `ps`: with a 3333 ps clock the violation is
//! reported at exactly `cycle * 3333` ps, the clock of the offending event (one clock early or late fails).
#![allow(clippy::too_many_arguments, dead_code)]
use agilex_emif::chk::{Monitor, Snap};
use agilex_emif::{AxiIn, AxiOut, BEAT, Cfg, Family, Rule};

struct P {
    mon: Monitor,
    n: u64,
    period: u64,
}

fn d(seed: u8) -> [u8; BEAT] {
    let mut x = [0u8; BEAT];
    for (l, b) in x.iter_mut().enumerate() {
        *b = seed.wrapping_mul(37).wrapping_add((l as u8).wrapping_mul(11)).wrapping_add(1);
    }
    x
}

fn ok() -> AxiOut {
    AxiOut { cal: true, awready: true, wready: true, arready: true, ..AxiOut::default() }
}

impl P {
    fn new(cfg: Cfg, period: u64) -> P {
        P { mon: Monitor::new(cfg), n: 0, period }
    }
    fn cyc(&mut self, i: AxiIn, o: AxiOut) -> u64 {
        let at = self.n;
        self.mon.step(&Snap { t_ps: at * self.period, i, o });
        self.n += 1;
        at
    }
    fn idle(&mut self, k: u64) {
        for _ in 0..k {
            self.cyc(AxiIn::default(), ok());
        }
    }
    /// A write burst of `len + 1` beats: AW with W beat 0, the other beats, then the response with `bresp` (None: no response cycle). Returns the cycle of the response.
    fn wr(&mut self, id: u32, addr: u64, len: u8, burst: u8, lock: u8, data: &dyn Fn(usize) -> ([u8; BEAT], u32), bresp: Option<(u32, u8)>) -> u64 {
        for k in 0..=len as usize {
            let (wd, ws) = data(k);
            let mut i = AxiIn { wvalid: true, wdata: wd, wstrb: ws, wlast: k == len as usize, ..AxiIn::default() };
            if k == 0 {
                i = AxiIn { awvalid: true, awid: id, awaddr: addr, awlen: len, awburst: burst, awlock: lock, ..i };
            }
            self.cyc(i, ok());
        }
        match bresp {
            Some((bid, r)) => self.cyc(AxiIn { bready: true, ..AxiIn::default() }, AxiOut { bvalid: true, bid, bresp: r, ..ok() }),
            None => self.n,
        }
    }
    fn wfull(&mut self, id: u32, addr: u64, len: u8, seed: u8) {
        self.wr(id, addr, len, 1, 0, &|k| (d(seed + k as u8), u32::MAX), Some((id, 0)));
    }
    /// A read burst: AR, then the beats (data, rresp, rlast per beat); returns the cycle of beat `at`.
    fn rd(&mut self, id: u32, addr: u64, len: u8, burst: u8, lock: u8, beats: &[([u8; BEAT], u8, bool)], rid: u32) -> Vec<u64> {
        self.cyc(AxiIn { arvalid: true, arid: id, araddr: addr, arlen: len, arburst: burst, arlock: lock, ..AxiIn::default() }, ok());
        beats.iter().map(|&(data, resp, last)| self.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid, rdata: data, rresp: resp, rlast: last, ..ok() })).collect()
    }
    /// A one-beat full-width (size 5) read: the transfer spans all 32 lanes.
    fn rd32(&mut self, id: u32, addr: u64, data: [u8; BEAT]) {
        self.cyc(AxiIn { arvalid: true, arid: id, araddr: addr, arsize: 5, arburst: 1, ..AxiIn::default() }, ok());
        self.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid: id, rdata: data, rlast: true, ..ok() });
    }
    fn plain(&mut self, id: u32, addr: u64, len: u8, burst: u8, seeds: &[u8]) -> Vec<u64> {
        let n = len as usize + 1;
        let beats: Vec<_> = (0..n).map(|k| (d(seeds[k]), 0u8, k + 1 == n)).collect();
        self.rd(id, addr, len, burst, 0, &beats, id)
    }
}

type Seq = fn(&mut P, Family) -> u64;

struct Case {
    rule: Rule,
    fams: &'static [Family],
    /// Breaks the rule; returns the clock of the offending event.
    neg: Seq,
    /// The closest legal sequence.
    lim: fn(&mut P, Family),
    allow: &'static [Rule],
    narrow: bool,
}

const A5: &[Family] = &[Family::Agx5];
const M7: &[Family] = &[Family::Agx7M];
const BOTH: &[Family] = &[Family::Agx5, Family::Agx7M];

fn resv(f: Family) -> u8 {
    if f == Family::Agx5 { 3 } else { 0 }
}

/// A one-beat write of ID 1 (AW and its W beat in one clock).
fn aw1(p: &mut P) {
    p.cyc(AxiIn { awvalid: true, awid: 1, awaddr: 0x1000, wvalid: true, wlast: true, wstrb: u32::MAX, ..AxiIn::default() }, ok());
}

/// A full-strobe one-beat write of `d(seed)` at `addr` (every lane known).
fn base(p: &mut P, addr: u64, seed: u8) {
    p.wr(1, addr, 0, 1, 0, &|_| (d(seed), u32::MAX), Some((1, 0)));
}

fn fill(p: &mut P) {
    p.wfull(1, 0x1000, 7, 10);
}

fn cases() -> Vec<Case> {
    vec![
        Case { rule: Rule::Cal, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { p.cyc(AxiIn::default(), AxiOut::default()); p.cyc(AxiIn::default(), AxiOut::default()); p.cyc(AxiIn::default(), AxiOut::default()); p.cyc(AxiIn::default(), AxiOut { awready: true, ..AxiOut::default() }) },
            lim: |p, _| { p.cyc(AxiIn::default(), AxiOut::default()); p.cyc(AxiIn::default(), AxiOut::default()); p.cyc(AxiIn::default(), ok()); } },
        Case { rule: Rule::Burst, fams: BOTH, allow: &[Rule::Btype], narrow: true,
            neg: |p, f| p.wr(2, 0x1000, 1, resv(f), 0, &|k| (d(k as u8), u32::MAX), Some((2, 0))),
            lim: |p, f| { p.wr(2, 0x1000, 1, resv(f), 0, &|k| (d(k as u8), u32::MAX), Some((2, 2))); } },
        Case { rule: Rule::Fixed, fams: A5, allow: &[], narrow: true,
            neg: |p, _| { fill(p); p.rd(2, 0x1020, 1, 0, 0, &[(d(11), 0, false), (d(12), 0, true)], 2)[1] },
            lim: |p, _| { fill(p); p.rd(2, 0x1020, 1, 0, 0, &[(d(11), 0, false), (d(11), 0, true)], 2); } },
        Case { rule: Rule::Wrap, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { fill(p); p.rd(2, 0x1020, 3, 2, 0, &[(d(11), 0, false), (d(12), 0, false), (d(13), 0, false), (d(14), 0, true)], 2)[3] },
            lim: |p, _| { fill(p); p.rd(2, 0x1020, 3, 2, 0, &[(d(11), 0, false), (d(12), 0, false), (d(13), 0, false), (d(10), 0, true)], 2); } },
        Case { rule: Rule::Id, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| p.wr(2, 0x1000, 0, 1, 0, &|k| (d(k as u8), u32::MAX), Some((2 ^ 0x40, 0))),
            lim: |p, _| { p.wr(2, 0x1000, 0, 1, 0, &|k| (d(k as u8), u32::MAX), Some((2, 0))); } },
        Case { rule: Rule::Last, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { fill(p); p.rd(2, 0x1000, 1, 1, 0, &[(d(10), 0, true), (d(11), 0, false)], 2)[0] },
            lim: |p, _| { fill(p); p.rd(2, 0x1000, 1, 1, 0, &[(d(10), 0, false), (d(11), 0, true)], 2); } },
        Case { rule: Rule::Wresp, fams: BOTH, allow: &[], narrow: true,
            // bvalid in the clock of the last W handshake
            neg: |p, _| p.cyc(AxiIn { awvalid: true, awid: 1, awaddr: 0x1000, wvalid: true, wlast: true, wstrb: u32::MAX, bready: true, ..AxiIn::default() }, AxiOut { bvalid: true, bid: 1, ..ok() }),
            // ... the clock after is the limit
            lim: |p, _| { p.cyc(AxiIn { awvalid: true, awid: 1, awaddr: 0x1000, wvalid: true, wlast: true, wstrb: u32::MAX, ..AxiIn::default() }, ok()); p.cyc(AxiIn { bready: true, ..AxiIn::default() }, AxiOut { bvalid: true, bid: 1, ..ok() }); } },
        Case { rule: Rule::Ord, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| {
                fill(p);
                p.cyc(AxiIn { arvalid: true, arid: 0, araddr: 0x1000, arlen: 1, ..AxiIn::default() }, ok());
                p.cyc(AxiIn { arvalid: true, arid: 0, araddr: 0x1080, arlen: 1, ..AxiIn::default() }, ok());
                let mut at = 0;
                for (k, (s, last)) in [(14, false), (15, true), (10, false), (11, true)].into_iter().enumerate() {
                    let c = p.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid: 0, rdata: d(s), rlast: last, ..ok() });
                    if k == 0 { at = c; }
                }
                at
            },
            lim: |p, _| {
                fill(p);
                p.cyc(AxiIn { arvalid: true, arid: 0, araddr: 0x1000, arlen: 1, ..AxiIn::default() }, ok());
                p.cyc(AxiIn { arvalid: true, arid: 0, araddr: 0x1080, arlen: 1, ..AxiIn::default() }, ok());
                for (s, last) in [(10, false), (11, true), (14, false), (15, true)] {
                    p.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid: 0, rdata: d(s), rlast: last, ..ok() });
                }
            } },
        Case { rule: Rule::Hold, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { aw1(p); p.cyc(AxiIn::default(), AxiOut { bvalid: true, bid: 1, ..ok() }); p.cyc(AxiIn::default(), ok()) },
            lim: |p, _| { aw1(p); p.cyc(AxiIn::default(), AxiOut { bvalid: true, bid: 1, ..ok() }); p.cyc(AxiIn { bready: true, ..AxiIn::default() }, AxiOut { bvalid: true, bid: 1, ..ok() }); } },
        // two masked lanes: a single corrupted lane cannot be a strobe violation (see `single_lane_coincidence_is_not_a_strobe_violation`)
        Case { rule: Rule::Strb, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| {
                base(p, 0x1000, 10);
                p.wr(1, 0x1000, 0, 1, 0, &|_| (d(99), !3u32), Some((1, 0)));
                let x = d(99);
                { p.rd32(2, 0x1000, x); p.n - 1 }
            },
            lim: |p, _| {
                base(p, 0x1000, 10);
                p.wr(1, 0x1000, 0, 1, 0, &|_| (d(99), !3u32), Some((1, 0)));
                let mut x = d(99);
                x[0] = d(10)[0];
                x[1] = d(10)[1];
                p.rd32(2, 0x1000, x);
            } },
        Case { rule: Rule::Data, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { fill(p); let mut x = d(10); x[31] ^= 0x80; p.rd(2, 0x1000, 0, 1, 0, &[(x, 0, true)], 2)[0] },
            lim: |p, _| { fill(p); p.rd(2, 0x1000, 0, 1, 0, &[(d(10), 0, true)], 2); } },
        Case { rule: Rule::Resp, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { fill(p); p.rd(2, 0x1000, 0, 1, 0, &[(d(10), 2, true)], 2)[0] },
            lim: |p, _| { fill(p); p.rd(2, 0x1000, 0, 1, 0, &[(d(10), 0, true)], 2); } },
        Case { rule: Rule::Excl1, fams: M7, allow: &[], narrow: true,
            neg: |p, _| { fill(p); p.rd(2, 0x1000, 0, 1, 1, &[(d(10), 0, true)], 2)[0] },
            lim: |p, _| { fill(p); p.rd(2, 0x1000, 0, 1, 1, &[(d(10), 1, true)], 2); p.wr(2, 0x1000, 0, 1, 1, &|_| (d(50), u32::MAX), Some((2, 1))); } },
        Case { rule: Rule::Excl2, fams: M7, allow: &[], narrow: true,
            neg: |p, _| {
                fill(p);
                p.rd(2, 0x1000, 0, 1, 1, &[(d(10), 1, true)], 2);
                p.wfull(3, 0x1000, 0, 60);
                p.wr(2, 0x1000, 0, 1, 1, &|_| (d(50), u32::MAX), Some((2, 0)));
                p.rd(2, 0x1000, 0, 1, 0, &[(d(50), 0, true)], 2)[0]
            },
            lim: |p, _| {
                fill(p);
                p.rd(2, 0x1000, 0, 1, 1, &[(d(10), 1, true)], 2);
                p.wfull(3, 0x1000, 0, 60);
                p.wr(2, 0x1000, 0, 1, 1, &|_| (d(50), u32::MAX), Some((2, 0)));
                p.rd(2, 0x1000, 0, 1, 0, &[(d(60), 0, true)], 2);
            } },
        Case { rule: Rule::Align, fams: A5, allow: &[], narrow: true,
            neg: |p, _| p.cyc(AxiIn { arvalid: true, araddr: 0x1004, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0x1020, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Narrow, fams: A5, allow: &[], narrow: false,
            neg: |p, _| p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arsize: 3, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arsize: 5, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Btype, fams: BOTH, allow: &[], narrow: true,
            neg: |p, f| p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arburst: resv(f), ..AxiIn::default() }, ok()),
            // 'b11 is reserved on both; FIXED ('b00) is legal on Agilex 5 only
            lim: |p, f| { p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arburst: if f == Family::Agx5 { 0 } else { 1 }, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Wlast, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| p.cyc(AxiIn { awvalid: true, awlen: 1, wvalid: true, wlast: true, wstrb: u32::MAX, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { awvalid: true, awlen: 1, wvalid: true, wlast: false, wstrb: u32::MAX, ..AxiIn::default() }, ok()); p.cyc(AxiIn { wvalid: true, wlast: true, wstrb: u32::MAX, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Cross4k, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| p.cyc(AxiIn { arvalid: true, araddr: 0xfe0, arlen: 1, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0xfc0, arlen: 1, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Wraplen, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arlen: 2, arburst: 2, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arlen: 3, arburst: 2, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Size, fams: BOTH, allow: &[], narrow: true,
            neg: |p, f| p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arsize: if f == Family::Agx5 { 6 } else { 4 }, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arsize: 5, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Qos, fams: M7, allow: &[], narrow: true,
            neg: |p, _| p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arqos: 4, ..AxiIn::default() }, ok()),
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0x1000, arqos: 3, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::User, fams: M7, allow: &[], narrow: true,
            neg: |p, _| p.cyc(AxiIn { arvalid: true, araddr: 0x1000, aruser: 2, ..AxiIn::default() }, ok()),
            // aruser[0] (auto-precharge) is a defined bit
            lim: |p, _| { p.cyc(AxiIn { arvalid: true, araddr: 0x1000, aruser: 1, ..AxiIn::default() }, ok()); } },
        Case { rule: Rule::Hsk, fams: BOTH, allow: &[], narrow: true,
            neg: |p, _| { p.cyc(AxiIn { awvalid: true, awaddr: 0x1000, ..AxiIn::default() }, AxiOut { cal: true, ..AxiOut::default() }); p.cyc(AxiIn::default(), ok()) },
            lim: |p, _| { p.cyc(AxiIn { awvalid: true, awaddr: 0x1000, ..AxiIn::default() }, AxiOut { cal: true, ..AxiOut::default() }); p.cyc(AxiIn { awvalid: true, awaddr: 0x1000, ..AxiIn::default() }, ok()); } },
    ]
}

fn cfg(f: Family, c: &Case) -> Cfg {
    let mut x = Cfg::new(f);
    x.narrow_read = c.narrow;
    x
}

fn mon(f: Family, c: &Case, period: u64) -> P {
    let mut p = P::new(cfg(f, c), period);
    p.mon.allow = c.allow.to_vec();
    p
}

#[test]
fn every_rule_has_a_case() {
    for f in [Family::Agx5, Family::Agx7M] {
        let have: Vec<Rule> = cases().iter().filter(|c| c.fams.contains(&f)).map(|c| c.rule).collect();
        for r in Rule::of(f) {
            assert!(have.contains(&r), "{} has no case", r.id(f));
        }
        for c in cases().iter().filter(|c| c.fams.contains(&f)) {
            assert!(c.rule.applies(f), "{:?} listed for {f:?}", c.rule);
        }
    }
}

#[test]
fn negative() {
    let mut n = 0;
    for c in cases() {
        for &f in c.fams {
            let mut p = mon(f, &c, 4000);
            (c.neg)(&mut p, f);
            assert_eq!(p.mon.rules_hit(), vec![c.rule], "{}: {:?}", c.rule.id(f), p.mon.violations.iter().take(3).collect::<Vec<_>>());
            n += 1;
        }
    }
    assert_eq!(n, Rule::of(Family::Agx5).len() + Rule::of(Family::Agx7M).len());
}

#[test]
fn at_limit() {
    for c in cases() {
        for &f in c.fams {
            let mut p = mon(f, &c, 4000);
            (c.lim)(&mut p, f);
            assert!(p.mon.violations.is_empty(), "{}: {:?}", c.rule.id(f), p.mon.violations.iter().take(3).collect::<Vec<_>>());
        }
    }
}

#[test]
fn picosecond_exact() {
    for c in cases() {
        for &f in c.fams {
            let mut p = mon(f, &c, 3333);
            let at = (c.neg)(&mut p, f);
            let first = p.mon.violations.iter().find(|v| v.rule == c.rule).unwrap_or_else(|| panic!("{}: no violation", c.rule.id(f)));
            assert_eq!(first.t_ps, at * 3333, "{}: reported at {} ps, the offending clock is {} ps", c.rule.id(f), first.t_ps, at * 3333);
        }
    }
}

#[test]
fn ids_carry_the_family_prefix() {
    assert_eq!(Rule::Cal.id(Family::Agx5), "AGX5-CAL-1");
    assert_eq!(Rule::Excl1.id(Family::Agx7M), "AGX7M-EXCL-1");
    assert!(!Rule::Excl1.applies(Family::Agx5) && !Rule::Fixed.applies(Family::Agx7M) && !Rule::Align.applies(Family::Agx7M));
}

/// The regression of the DataFlip / STRB-1 collision: a read whose one wrong lane happens to hold the value a masked write would have stored is a data error until the
/// strobe rule is proven elsewhere (a read whose mismatch spans at least two masked lanes); then the earlier ambiguous mismatch is re-attributed.
#[test]
fn single_lane_coincidence_is_not_a_strobe_violation() {
    for f in [Family::Agx5, Family::Agx7M] {
        let one_lane_read = |p: &mut P, addr: u64| {
            p.rd32(2, addr, d(99));
        };
        let mut p = P::new(Cfg::new(f), 4000);
        for (k, a) in [0x1000, 0x1020, 0x1040].into_iter().enumerate() {
            base(&mut p, a, 10 + k as u8);
        }
        p.wr(1, 0x1000, 0, 1, 0, &|_| (d(99), !1u32), Some((1, 0)));
        one_lane_read(&mut p, 0x1000);
        assert_eq!(p.mon.rules_hit(), vec![Rule::Data], "{f:?}");
        // proof: a second masked write whose two masked lanes both show the written data
        p.wr(1, 0x1020, 0, 1, 0, &|_| (d(98), !3u32), Some((1, 0)));
        p.rd32(2, 0x1020, d(98));
        assert_eq!(p.mon.rules_hit(), vec![Rule::Strb], "{f:?}: the earlier ambiguous report is re-attributed once the rule is proven");
        // after the proof a single lane is attributed at once
        p.wr(1, 0x1040, 0, 1, 0, &|_| (d(97), !1u32), Some((1, 0)));
        p.rd32(2, 0x1040, d(97));
        assert_eq!(p.mon.rules_hit(), vec![Rule::Strb], "{f:?}");
    }
}

/// The same for the reorder and the FIXED / WRAP hypotheses: a read beat that equals another same-ID burst's beat but differs from the expected one in a single lane
/// is a data error until reordering is proven elsewhere.
#[test]
fn single_lane_coincidence_with_a_reorder_is_not_ord() {
    for f in [Family::Agx5, Family::Agx7M] {
        let mut p = P::new(Cfg::new(f), 4000);
        base(&mut p, 0x1000, 10);
        // 0x1020 holds d(10) with lane 0 changed by one
        let mut b = d(10);
        b[0] ^= 1;
        p.wr(1, 0x1020, 0, 1, 0, &|_| (b, u32::MAX), Some((1, 0)));
        let ar = |addr| AxiIn { arvalid: true, arid: 2, araddr: addr, arsize: 5, arburst: 1, ..AxiIn::default() };
        p.cyc(ar(0x1000), ok());
        p.cyc(ar(0x1020), ok());
        // the first read returns the second burst's data: one lane differs from the expected beat, the other 31 are equal in both bursts
        p.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid: 2, rdata: b, rlast: true, ..ok() });
        assert_eq!(p.mon.rules_hit(), vec![Rule::Data], "{f:?}");
        // the second burst is answered correctly
        p.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid: 2, rdata: b, rlast: true, ..ok() });
        // two lanes differing between the bursts: the reorder is the only explanation, firm
        let mut c = d(11);
        c[0] ^= 1;
        c[1] ^= 1;
        base(&mut p, 0x1040, 11);
        p.wr(1, 0x1060, 0, 1, 0, &|_| (c, u32::MAX), Some((1, 0)));
        p.cyc(ar(0x1040), ok());
        p.cyc(ar(0x1060), ok());
        p.cyc(AxiIn { rready: true, ..AxiIn::default() }, AxiOut { rvalid: true, rid: 2, rdata: c, rlast: true, ..ok() });
        assert_eq!(p.mon.rules_hit(), vec![Rule::Ord], "{f:?}: the earlier ambiguous report is re-attributed once the reorder is proven");
    }
}
