// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Negative, clean-twin, at-limit and picosecond-exact tests of every FRL rule (`hdmi::frl::rules::Rule`). `scenario` is an exhaustive `match` over the rules: adding a rule
//! without a scenario does not compile. Each scenario builds the same stimulus with (`defect`) and without the one defect; the defect run must report EXACTLY that rule and the
//! clean twin nothing.

use hdmi::frl::c16b18b::{Enc, Sym};
use hdmi::frl::check::{CheckCfg, Checker};
use hdmi::frl::ced::Counters;
use hdmi::frl::lanes::{self, Lanes};
use hdmi::frl::packet::{self, map, ty};
use hdmi::frl::rules::Rule;
use hdmi::frl::stream::LaneTx;
use hdmi::frl::superblock;
use hdmi::frl::train::{Access, Bench, SinkCfg, SourceCfg, SrcBug, TxAct, Who, ltp, st};
use hdmi::scdc::{off, upd};
use hdmi::{MS, Ps};

const CP: Ps = 1500;

fn rd(t: Ps, off: u8, val: u8) -> Access {
    Access { t, who: Who::Source, write: false, off, val }
}
fn wr(t: Ps, off: u8, val: u8) -> Access {
    Access { t, who: Who::Source, write: true, off, val }
}
fn sk(t: Ps, off: u8, val: u8) -> Access {
    Access { t, who: Who::Sink, write: true, off, val }
}

/// A checker in the data phase plus a transmitter that feeds it Super Blocks.
struct D {
    chk: Checker,
    tx: LaneTx,
    lanes: Lanes,
    t: Ps,
    k: u64,
    /// Every period fed, `rec[period][lane]`.
    rec: Vec<Vec<Enc>>,
    /// Set the locked bits of the three lanes as soon as they lock (a compliant sink).
    auto_bits: bool,
}

fn gap() -> u16 {
    map(ty::GAP, 1)
}
fn pad(mut v: Vec<u16>) -> Vec<u16> {
    assert!(v.len() <= 2008, "{}", v.len());
    while v.len() < 2008 {
        v.push(gap());
    }
    v
}
fn pkt(t: u8, data: &[u16]) -> Vec<u16> {
    let mut v = vec![map(t, data.len() + 1)];
    v.extend_from_slice(data);
    v
}
fn cat(parts: &[Vec<u16>]) -> Vec<u16> {
    parts.concat()
}
/// A valid control blanking character (RC 0, no sync, CTL 0).
fn ctl(rc: u8) -> u16 {
    packet::blank_word(&packet::Blank::Ctl { hs: false, vs: false, ctl: 0, rc })
}

impl D {
    fn new(lanes: Lanes) -> D {
        let mut cfg = CheckCfg::new(lanes);
        cfg.char_ps = CP;
        D { chk: Checker::new(cfg), tx: LaneTx::new(lanes, [1, -1, 3, -3]), lanes, t: 0, k: 0, rec: Vec::new(), auto_bits: false }
    }
    fn hc(lanes: Lanes, h: usize) -> D {
        let mut d = D::new(lanes);
        d.chk.cfg.hc_bytes = Some(h);
        d
    }
    fn feed(&mut self, ps: Vec<Vec<Enc>>) {
        for p in ps {
            self.chk.chars(self.t, &p);
            self.rec.push(p);
            self.t += CP;
        }
    }
    /// A Super Block with the scheduled marker.
    fn sb(&mut self, payload: &[u16]) {
        let m = lanes::marker(self.k);
        self.sb_marker(m, payload);
    }
    fn sb_marker(&mut self, m: Sym, payload: &[u16]) {
        let chars = superblock::build(self.lanes, payload);
        let ps = self.tx.super_block(m, &chars);
        self.feed(ps);
        self.k += 1;
        if self.auto_bits && self.k == 3 {
            let t = self.t - CP;
            self.chk.access(sk(t, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2]));
        }
    }
    /// A Super Block whose lane symbols are edited before encoding.
    fn sb_lanes(&mut self, payload: &[u16], edit: impl FnOnce(&mut Vec<Vec<Sym>>)) {
        let chars = superblock::build(self.lanes, payload);
        let mut ls = lanes::to_lanes(self.lanes, lanes::marker(self.k), &chars);
        edit(&mut ls);
        let ps: Vec<Vec<Enc>> = (0..ls[0].len()).map(|p| self.tx.period(&ls.iter().map(|l| l[p]).collect::<Vec<Sym>>())).collect();
        self.feed(ps);
        self.k += 1;
    }
    /// A Super Block whose encoded characters are edited after encoding.
    fn sb_enc(&mut self, payload: &[u16], edit: impl FnOnce(&mut Vec<Vec<Enc>>)) {
        let chars = superblock::build(self.lanes, payload);
        let mut ps = self.tx.super_block(lanes::marker(self.k), &chars);
        edit(&mut ps);
        self.feed(ps);
        self.k += 1;
    }
    fn rules(mut self) -> Vec<&'static str> {
        self.chk.finish(self.t);
        self.chk.rules()
    }
}

/// An active line of `h` data bytes with its guard band and padding, as an Active Video packet.
fn line(h: usize) -> Vec<u16> {
    pkt(ty::ACTIVE, &packet::active_chars(&vec![0x40u8; h]))
}

/// Chars of a Super Block with 3 errors in one RS block, found by search so that the block is really uncorrectable (RS(255,251) miscorrects about half of such patterns).
fn uncorrectable(lanes: Lanes, payload: &[u16]) -> Vec<u16> {
    let good = superblock::build(lanes, payload);
    for y in 1u16..=0xFF {
        let mut c = good.clone();
        let ks: Vec<usize> = (0..40).filter(|&k| superblock::rs_block(lanes, k, false) == 0).take(3).collect();
        for (i, &k) in ks.iter().enumerate() {
            c[k] ^= y.wrapping_mul(i as u16 + 1) & 0xFF;
        }
        if superblock::extract(lanes, &c).uncorrectable {
            return c;
        }
    }
    panic!("no uncorrectable pattern found");
}

/// A Bench run replayed into a checker. `src` and `snk` are the configurations (the defect is a knob of one of them).
fn bench_rules(src: SourceCfg, snk: SinkCfg, end: Ps) -> Vec<&'static str> {
    let mut b = Bench::new(src, snk);
    b.run(end);
    let mut c = Checker::new({
        let mut cfg = CheckCfg::new(Lanes::L4);
        cfg.data = false;
        cfg
    });
    // merge accesses and announcements by time, accesses first at equal times
    let mut ai = 0;
    let mut ti = 0;
    while ai < b.scdc.log.len() || ti < b.acts.len() {
        let take_access = match (b.scdc.log.get(ai), b.acts.get(ti)) {
            (Some(a), Some((t, _))) => a.t <= *t,
            (Some(_), None) => true,
            _ => false,
        };
        if take_access {
            c.access(b.scdc.log[ai]);
            ai += 1;
        } else {
            let (t, a) = b.acts[ti];
            c.tx(t, a);
            ti += 1;
        }
    }
    c.finish(end);
    c.rules()
}

fn src_cfg() -> SourceCfg {
    SourceCfg::new(6)
}

/// Run the scenario of `r`; `defect` injects its one defect.
fn scenario(r: Rule, defect: bool) -> Vec<&'static str> {
    match r {
        Rule::MarkerLanes => {
            let mut d = D::new(Lanes::L4);
            d.sb(&pad(vec![]));
            d.sb_lanes(&pad(vec![]), |ls| {
                if defect {
                    ls[3][0] = Sym::Data(0);
                }
            });
            d.rules()
        }
        Rule::MarkerSpacing => {
            let mut d = D::new(Lanes::L3);
            d.sb(&pad(vec![]));
            d.sb_lanes(&pad(vec![]), |ls| {
                if defect {
                    ls[1][100] = Sym::Ssb;
                }
            });
            d.rules()
        }
        Rule::MarkerSchedule => {
            let mut d = D::new(Lanes::L3);
            d.sb_marker(Sym::Sr, &pad(vec![]));
            d.sb_marker(if defect { Sym::Sr } else { Sym::Ssb }, &pad(vec![]));
            d.rules()
        }
        Rule::MapType => {
            let mut d = D::new(Lanes::L4);
            let p = if defect { pkt(5, &[1, 2, 3]) } else { pkt(ty::BLANK, &[ctl(2)]) };
            d.sb(&pad(p));
            d.rules()
        }
        Rule::GapLength => {
            let mut d = D::new(Lanes::L4);
            let p = if defect { vec![map(ty::GAP, 2), 0x1234] } else { vec![map(ty::GAP, 1), map(ty::GAP, 1)] };
            d.sb(&pad(p));
            d.rules()
        }
        Rule::PacketLength => {
            let mut d = D::new(Lanes::L4);
            let p = if defect { vec![map(ty::ACTIVE, 1)] } else { cat(&[pkt(ty::BLANK, &[ctl(0)])]) };
            d.sb(&pad(p));
            d.rules()
        }
        Rule::SuperBlockSum => {
            let mut d = D::new(Lanes::L3);
            let mut v = vec![gap(); 2004];
            if defect {
                v.extend(pkt(ty::BLANK, &[ctl(0), ctl(0), ctl(0), ctl(0), ctl(0), ctl(0), ctl(0), ctl(0)])[..4].to_vec());
            } else {
                v.extend(pkt(ty::BLANK, &[ctl(2)]));
                v.push(gap());
                v.push(gap());
            }
            d.sb(&v);
            d.rules()
        }
        Rule::GuardBand => {
            let mut d = D::new(Lanes::L4);
            let mut l = line(30);
            if defect {
                l[1] = 0xAB55; // the first guard characters swapped
            }
            d.sb(&pad(cat(&[l, pkt(ty::BLANK, &[ctl(0)])])));
            d.rules()
        }
        Rule::BlankingEarly => {
            let mut d = D::hc(Lanes::L4, 30);
            let h = if defect { 20 } else { 30 };
            d.sb(&pad(cat(&[line(h), pkt(ty::BLANK, &[ctl(0)])])));
            d.rules()
        }
        Rule::ZeroPadding => {
            let mut d = D::hc(Lanes::L4, 21); // case 4: one zero byte in the final character
            let mut l = line(21);
            if defect {
                *l.last_mut().unwrap() |= 0x5500;
            }
            d.sb(&pad(cat(&[l, pkt(ty::BLANK, &[ctl(0)])])));
            d.rules()
        }
        Rule::BlankingChar => {
            let mut d = D::new(Lanes::L4);
            let bad = if defect { ctl(0) | 0x0080 } else { ctl(0) };
            d.sb(&pad(pkt(ty::BLANK, &[bad])));
            d.rules()
        }
        Rule::RepeatCount => {
            let mut d = D::new(Lanes::L4);
            // 9 identical control periods are RC = 7 then RC = 0; "RC = 0, RC = 0" for two periods is not maximal
            let (a, b) = if defect { (ctl(0), ctl(0)) } else { (ctl(7), ctl(0)) };
            d.sb(&pad(pkt(ty::BLANK, &[a, b])));
            d.rules()
        }
        Rule::RsUncorrectable => {
            let mut d = D::new(Lanes::L4);
            d.sb(&pad(vec![]));
            let payload = pad(vec![]);
            let chars = if defect { uncorrectable(Lanes::L4, &payload) } else { superblock::build(Lanes::L4, &payload) };
            let ps = d.tx.super_block(lanes::marker(1), &chars);
            d.feed(ps);
            d.rules()
        }
        Rule::RsccCount => {
            let mut d = D::new(Lanes::L3);
            d.sb(&pad(vec![]));
            d.sb_enc(&pad(vec![]), |ps| {
                // one replaced character: two symbols in two RS blocks, both corrected
                ps[10][0] = 0x3FF << 8 | 0xFF;
            });
            let t = d.t + 10;
            d.chk.access(rd(t, 0x59, if defect { 3 } else { 2 }));
            d.chk.access(rd(t, 0x5A, 0x80));
            d.rules()
        }
        Rule::RsccValid => {
            let mut d = D::new(Lanes::L3);
            d.sb(&pad(vec![]));
            let t = d.t + 10;
            d.chk.access(rd(t, 0x59, 0));
            d.chk.access(rd(t, 0x5A, if defect { 0x00 } else { 0x80 }));
            d.rules()
        }
        Rule::LockEarly => {
            let mut d = D::new(Lanes::L3);
            for _ in 0..if defect { 2 } else { 3 } {
                d.sb(&pad(vec![]));
            }
            let t = d.t;
            d.chk.access(sk(t, off::STATUS_0, st::LOCKED[0]));
            d.rules()
        }
        Rule::LockLate => {
            let mut d = D::new(Lanes::L3);
            for _ in 0..3 {
                d.sb(&pad(vec![]));
            }
            let t = d.t;
            if !defect {
                d.chk.access(sk(t, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2]));
            }
            d.t = t + 2 * 681 * CP;
            d.rules()
        }
        Rule::LockStuck => {
            let mut d = D::new(Lanes::L3);
            for _ in 0..3 {
                d.sb(&pad(vec![]));
            }
            let t = d.t;
            d.chk.access(sk(t, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2]));
            d.chk.tx(t + 100, TxAct::Tmds);
            if !defect {
                d.chk.access(sk(t + 200, off::STATUS_0, 0));
            }
            d.t = t + 4 * 681 * CP;
            d.rules()
        }
        Rule::CedCount => {
            let mut d = D::new(Lanes::L3);
            d.auto_bits = true;
            for _ in 0..3 {
                d.sb(&pad(vec![]));
            }
            d.sb_enc(&pad(vec![]), |ps| {
                ps[100][1] = 0x3FF << 8 | 0xFF; // a character whose 10 bit word is all ones: the disparity overruns on lane 1
            });
            // the counters a sink has now: lanes 0 .. 2 valid; the errors a reference running disparity checker finds on each lane from the period the lane locked
            let mut c = Counters::new();
            let lock_idx = 3 * 681 - 1;
            for l in 0..3 {
                c.start_lane(l);
                let mut ced = hdmi::frl::ced::LaneCed::new();
                for p in &d.rec[lock_idx..] {
                    if ced.step(p[l]) {
                        c.error(l);
                    }
                }
            }
            assert!(c.ced[1] >= 1, "the injected character is an error on lane 1");
            let mut regs = c.registers(false);
            if defect {
                regs[2] = regs[2].wrapping_add(1); // lane 1 reads one error too many
                regs[6] = regs[6].wrapping_sub(1);
            }
            let t = d.t + 10;
            for (i, v) in regs[..7].iter().enumerate() {
                d.chk.access(rd(t, 0x50 + i as u8, *v));
            }
            d.rules()
        }
        Rule::ReadyFirst => {
            let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
            if !defect {
                c.access(rd(500_000, off::STATUS_0, st::FLT_READY));
            }
            c.access(wr(MS, off::CONFIG_1, 0x36));
            c.access(sk(2 * MS, off::UPDATE_0, upd::FLT_UPDATE));
            c.finish(3 * MS);
            c.rules()
        }
        Rule::RateValue => {
            let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
            c.access(rd(500_000, off::STATUS_0, st::FLT_READY));
            c.access(wr(MS, off::CONFIG_1, if defect { 0x37 } else { 0x36 }));
            c.access(sk(2 * MS, off::UPDATE_0, upd::FLT_UPDATE));
            c.finish(3 * MS);
            c.rules()
        }
        Rule::FltTimer => {
            let mut s = src_cfg();
            s.t_flt_ps = 200 * MS + u64::from(defect);
            let mut k = SinkCfg::new();
            k.endless = true;
            bench_rules(s, k, 300 * MS)
        }
        Rule::FltPoll => {
            let mut s = src_cfg();
            s.poll_ps = 2 * MS + u64::from(defect);
            bench_rules(s, SinkCfg::new(), 50 * MS)
        }
        Rule::FltClear => {
            let mut s = src_cfg();
            s.clear_ps = 10 * MS + u64::from(defect);
            bench_rules(s, SinkCfg::new(), 120 * MS)
        }
        Rule::SinkResponse => {
            let mut k = SinkCfg::new();
            k.respond_ps = 10 * MS + u64::from(defect);
            bench_rules(src_cfg(), k, 120 * MS)
        }
        Rule::SinkStart => {
            let mut k = SinkCfg::new();
            k.start_ps = 200 * MS - 300 * hdmi::US + u64::from(defect);
            bench_rules(src_cfg(), k, 400 * MS)
        }
        Rule::RateFallback => {
            let mut s = src_cfg();
            if defect {
                s.bug = SrcBug::SameRate;
            }
            let mut k = SinkCfg::new();
            k.passes = [false, true, true, true, true, true, false];
            bench_rules(s, k, 60 * MS)
        }
        Rule::FfeStep => {
            let mut s = src_cfg();
            if defect {
                s.bug = SrcBug::FfeJump;
            }
            let mut k = SinkCfg::new();
            k.ffe_needed[6] = 2;
            bench_rules(s, k, 100 * MS)
        }
        Rule::LtpIgnored => {
            let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
            c.access(rd(500_000, off::STATUS_0, st::FLT_READY));
            c.access(wr(MS, off::CONFIG_1, 0x36));
            c.access(sk(2 * MS, off::STATUS_1, 0x33));
            c.access(sk(2 * MS, off::STATUS_2, 0x33));
            c.access(sk(2 * MS, off::UPDATE_0, upd::FLT_UPDATE));
            c.access(rd(3 * MS, off::UPDATE_0, upd::FLT_UPDATE));
            c.access(rd(3 * MS, off::STATUS_1, 0x33));
            c.access(rd(3 * MS, off::STATUS_2, 0x33));
            if defect {
                for l in 0..4 {
                    c.tx(3 * MS, TxAct::Ltp { lane: l, pat: ltp::NYQUIST });
                }
            }
            c.access(wr(4 * MS, off::UPDATE_0, upd::FLT_UPDATE));
            c.finish(5 * MS);
            c.rules()
        }
        Rule::LtpRequest => {
            let mut s = src_cfg();
            if defect {
                s.bug = SrcBug::IgnoreRequest;
            }
            bench_rules(s, SinkCfg::new(), 60 * MS)
        }
        Rule::LtpContent => {
            let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
            let mut enc = hdmi::frl::c16b18b::Encoder::new(1);
            let mut g = hdmi::frl::train::LtpGen::new(5);
            c.tx(0, TxAct::Ltp { lane: 0, pat: 5 });
            for i in 0..5000u64 {
                let mut e = g.next(&mut enc);
                if defect && i == 2000 {
                    e ^= 0x4;
                }
                c.chars(i * CP, &[e, 0, 0, 0]);
            }
            c.finish(5000 * CP);
            c.rules()
        }
        Rule::FrlStartOrder => {
            let mut d = D::new(Lanes::L4);
            d.chk.tx(0, TxAct::FrlGaps { rate: 6 });
            d.sb(&pad(vec![]));
            if !defect {
                d.chk.access(rd(d.t, off::UPDATE_0, upd::FRL_START));
            }
            d.sb(&pad(pkt(ty::BLANK, &[ctl(0)])));
            d.rules()
        }
    }
}

#[test]
fn every_rule_has_a_negative_caught_by_exactly_that_rule_and_a_clean_twin() {
    for &r in Rule::ALL {
        assert_eq!(scenario(r, true), vec![r.id()], "negative of {:?} ({})", r, r.id());
        assert_eq!(scenario(r, false), Vec::<&str>::new(), "clean twin of {:?} ({})", r, r.id());
    }
    println!("frl_neg: {} rules", Rule::ALL.len());
}

#[test]
fn rule_ids_are_unique_and_cited() {
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
    for r in Rule::ALL {
        assert!(r.id().starts_with("HDMI21-") && !r.cite().is_empty() && !r.text().is_empty());
    }
}

// ---- at-limit tests -----------------------------------------------------------------------------------------------------------------------------------------------------

fn packet_rules(p: Vec<u16>) -> Vec<&'static str> {
    let mut d = D::new(Lanes::L4);
    d.sb(&pad(p));
    d.rules()
}

#[test]
fn packet_length_limits_2_and_1023_pass_and_0_and_1_fail() {
    let blank = |n: usize| pkt(ty::BLANK, &vec![ctl(7); n]);
    assert!(packet_rules(blank(1)).is_empty(), "Map Length 2");
    assert!(packet_rules(blank(1022)).is_empty(), "Map Length 1023");
    assert_eq!(packet_rules(vec![map(ty::BLANK, 1)]), vec!["HDMI21-F6"], "Map Length 1 is for the Gap Character only");
    assert_eq!(packet_rules(vec![map(ty::ACTIVE, 0)]), vec!["HDMI21-F6"], "Map Length 0");
    // 1024 cannot be written: the Map Length field is 10 bits (the +1 mutant of V21.max_len is equivalent, docs/ref/hdmi/mutation2-frl.md)
}

#[test]
fn gap_length_one_passes_two_fails() {
    assert!(packet_rules(vec![map(ty::GAP, 1)]).is_empty());
    assert_eq!(packet_rules(vec![map(ty::GAP, 2), 0]), vec!["HDMI21-F5"]);
    assert_eq!(packet_rules(vec![map(ty::GAP, 0)]), vec!["HDMI21-F5"]);
}

#[test]
fn reserved_map_types_all_fail() {
    for t in (4u8..=63).chain([0]) {
        assert_eq!(packet_rules(pkt(t, &[1, 2])), vec!["HDMI21-F4"], "Map Type {t}");
    }
}

#[test]
fn repeat_count_8_in_a_row_is_maximal_and_6_followed_by_the_same_character_is_not() {
    assert!(packet_rules(pkt(ty::BLANK, &[ctl(7), ctl(7), ctl(3)])).is_empty());
    assert_eq!(packet_rules(pkt(ty::BLANK, &[ctl(6), ctl(0)])), vec!["HDMI21-F12"]);
    // a different control character after an RC < 7 character is fine
    let other = packet::blank_word(&packet::Blank::Ctl { hs: true, vs: false, ctl: 0, rc: 0 });
    assert!(packet_rules(pkt(ty::BLANK, &[ctl(6), other])).is_empty());
}

#[test]
fn ssb_run_32_passes_33_fails() {
    for (n, bad) in [(32, false), (33, true)] {
        let mut d = D::new(Lanes::L3);
        d.auto_bits = true;
        d.sb_marker(Sym::Sr, &pad(vec![]));
        for _ in 0..n {
            d.sb_marker(Sym::Ssb, &pad(vec![]));
        }
        if !bad {
            d.sb_marker(Sym::Sr, &pad(vec![]));
        }
        assert_eq!(d.rules(), if bad { vec!["HDMI21-F3"] } else { vec![] }, "{n} SSB");
    }
    // an SR after 31 SSB is early
    let mut d = D::new(Lanes::L3);
    d.auto_bits = true;
    d.sb_marker(Sym::Sr, &pad(vec![]));
    for _ in 0..31 {
        d.sb_marker(Sym::Ssb, &pad(vec![]));
    }
    d.sb_marker(Sym::Sr, &pad(vec![]));
    assert_eq!(d.rules(), vec!["HDMI21-F3"]);
}

#[test]
fn rate_and_ffe_levels_limits() {
    let rules = |v: u8| {
        let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
        c.access(rd(100, off::STATUS_0, st::FLT_READY));
        c.access(wr(MS, off::CONFIG_1, v));
        c.access(sk(2 * MS, off::UPDATE_0, upd::FLT_UPDATE));
        c.finish(3 * MS);
        c.rules()
    };
    for v in [0x31u8, 0x36, 0x00, 0x16] {
        assert!(rules(v).is_empty(), "{v:#x}");
    }
    for v in [0x37u8, 0x3F, 0x46, 0xF6] {
        assert_eq!(rules(v), vec!["HDMI21-T2"], "{v:#x}");
    }
}

#[test]
fn ffe_ceiling_is_ffe_levels_and_steps_are_one() {
    let run = |ffe_levels: u8, steps: &[(u8, bool)]| {
        let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
        c.access(rd(100, off::STATUS_0, st::FLT_READY));
        c.access(wr(MS, off::CONFIG_1, ffe_levels << 4 | 6));
        c.access(sk(2 * MS, off::UPDATE_0, upd::FLT_UPDATE));
        let mut t = 3 * MS;
        for &(level, request) in steps {
            c.access(rd(t, off::UPDATE_0, upd::FLT_UPDATE));
            c.access(rd(t, off::STATUS_1, if request { 0xEE } else { 0xDD }));
            c.access(rd(t, off::STATUS_2, if request { 0xEE } else { 0xDD }));
            if level != 99 {
                for l in 0..4 {
                    c.tx(t, TxAct::Ffe { lane: l, level });
                }
            }
            c.access(wr(t + 100, off::UPDATE_0, upd::FLT_UPDATE));
            c.access(sk(t + 200, off::UPDATE_0, upd::FLT_UPDATE));
            t += MS;
        }
        c.finish(t);
        c.rules()
    };
    // FFE_Levels 2: levels 1 and 2 are reachable, a third request changes nothing, a level 3 does not exist
    assert!(run(2, &[(1, true), (2, true), (99, true)]).is_empty());
    assert_eq!(run(2, &[(1, true), (2, true), (3, true)]), vec!["HDMI21-T9"], "above FFE_Levels");
    assert_eq!(run(2, &[(2, true)]), vec!["HDMI21-T9"], "a step of two");
    assert_eq!(run(2, &[(1, false)]), vec!["HDMI21-T9"], "a TxFFE change without a request");
    assert_eq!(run(2, &[(99, true)]), vec!["HDMI21-T9"], "a request that is not carried out");
}

// ---- picosecond exact ----------------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn every_time_limit_is_exact_to_the_picosecond() {
    // (rule, scenario where the limit is exactly met, one ps over): the scenario function adds one ps to the limit when `defect`
    for r in [Rule::FltTimer, Rule::FltPoll, Rule::FltClear, Rule::SinkResponse, Rule::SinkStart] {
        assert!(scenario(r, false).is_empty(), "{:?} exactly at the limit", r);
        assert_eq!(scenario(r, true), vec![r.id()], "{:?} one ps over", r);
    }
}

#[test]
fn rs_valid_is_exact_to_the_ps_at_the_end_of_the_first_super_block() {
    // the RS decoder has extracted its first Character Blocks at the last period of the first Super Block
    let run = |dt: i64, valid: bool| {
        let mut d = D::new(Lanes::L3);
        d.sb(&pad(vec![]));
        let t_end = d.t - CP; // the time of the last period fed
        let t = (t_end as i64 + dt) as Ps;
        d.chk.access(rd(t, 0x59, 0));
        d.chk.access(rd(t, 0x5A, if valid { 0x80 } else { 0 }));
        d.rules()
    };
    assert!(run(0, false).is_empty(), "not yet required at the instant the first Super Block is extracted");
    assert!(run(0, true).is_empty());
    assert_eq!(run(1, false), vec!["HDMI21-R3"], "required one ps later");
    assert!(run(1, true).is_empty());
    assert_eq!(run(-1, true), vec!["HDMI21-R3"], "must not be set earlier");
}

#[test]
fn lock_latency_is_exact_to_the_ps() {
    let lat = 681 * CP;
    let run = |late_by: i64, stuck: bool| {
        let mut d = D::new(Lanes::L3);
        for _ in 0..3 {
            d.sb(&pad(vec![]));
        }
        let t_lock = d.t - CP;
        let set_at = (t_lock as i64 + lat as i64 + late_by) as Ps;
        if stuck {
            d.chk.access(sk(t_lock, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2]));
            d.chk.tx(t_lock + 10, TxAct::Tmds);
            let dead = t_lock + 10 + 2 * lat + lat;
            d.chk.access(sk((dead as i64 + late_by) as Ps, off::STATUS_0, 0));
        } else {
            d.chk.access(sk(set_at, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2]));
        }
        d.t = (set_at + 10 * lat) as Ps;
        d.rules()
    };
    assert!(run(0, false).is_empty() && run(0, true).is_empty());
    assert_eq!(run(1, false), vec!["HDMI21-N2"]);
    assert_eq!(run(1, true), vec!["HDMI21-N3"]);
}

#[test]
fn frl_start_order_is_exact_to_the_ps() {
    let run = |read_dt: i64| {
        let mut d = D::new(Lanes::L4);
        d.chk.tx(0, TxAct::FrlGaps { rate: 6 });
        d.sb(&pad(vec![]));
        let t_next_sb = d.t;
        d.chk.access(rd((t_next_sb as i64 + read_dt) as Ps, off::UPDATE_0, upd::FRL_START));
        d.sb(&pad(pkt(ty::BLANK, &[ctl(0)])));
        d.rules()
    };
    assert!(run(0).is_empty() && run(-5).is_empty(), "FRL_start read at or before the Super Block that carries video");
    assert_eq!(run(1), vec!["HDMI21-T13"]);
}

// ---- more fault isolation: uncorrectable errors, RS counting, CED --------------------------------------------------------------------------------------------------------

#[test]
fn correctable_errors_are_counted_not_reported_and_rs_failure_hides_the_packet_rules() {
    for lanes in [Lanes::L3, Lanes::L4] {
        let mut d = D::new(lanes);
        d.sb(&pad(vec![]));
        d.sb_enc(&pad(vec![]), |ps| ps[50][1] = 0x3FF << 8 | 0xFF);
        let t = d.t + 5;
        d.chk.access(rd(t, 0x59, 2));
        d.chk.access(rd(t, 0x5A, 0x80));
        assert!(d.rules().is_empty(), "{lanes:?}: one bad character = 2 corrected symbols, no violation");
        // an uncorrectable block together with a broken packet structure: only R1 (the payload is not trusted)
        let mut d = D::new(lanes);
        d.sb(&pad(vec![]));
        let mut payload = pad(vec![]);
        payload[0] = map(5, 9);
        let chars = uncorrectable(lanes, &payload);
        let ps = d.tx.super_block(lanes::marker(1), &chars);
        d.feed(ps);
        assert_eq!(d.rules(), vec!["HDMI21-R1"], "{lanes:?}");
    }
}

#[test]
fn a_second_read_of_the_counters_sees_them_cleared() {
    let mut d = D::new(Lanes::L3);
    d.sb(&pad(vec![]));
    d.sb_enc(&pad(vec![]), |ps| ps[50][1] = 0x3FF << 8 | 0xFF);
    let t = d.t + 5;
    d.chk.access(rd(t, 0x59, 2));
    d.chk.access(rd(t, 0x5A, 0x80));
    d.chk.access(rd(t + 20 * MS, 0x59, 0));
    d.chk.access(rd(t + 20 * MS, 0x5A, 0x80));
    assert!(d.rules().is_empty());
    let mut d = D::new(Lanes::L3);
    d.sb(&pad(vec![]));
    d.sb_enc(&pad(vec![]), |ps| ps[50][1] = 0x3FF << 8 | 0xFF);
    let t = d.t + 5;
    d.chk.access(rd(t, 0x59, 2));
    d.chk.access(rd(t, 0x5A, 0x80));
    d.chk.access(rd(t + 20 * MS, 0x59, 2)); // not cleared by the first read
    d.chk.access(rd(t + 20 * MS, 0x5A, 0x80));
    assert_eq!(d.rules(), vec!["HDMI21-R2"]);
}

#[test]
fn every_link_training_pattern_is_checked_on_every_lane() {
    for pat in 1u8..=8 {
        for lane in 0..4usize {
            let run = |defect: bool| {
                let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
                let mut enc = hdmi::frl::c16b18b::Encoder::new(-3);
                let mut g = hdmi::frl::train::LtpGen::new(pat);
                c.tx(0, TxAct::Ltp { lane, pat });
                for i in 0..9000u64 {
                    let mut e = [0u32; 4];
                    e[lane] = g.next(&mut enc);
                    if defect && i == 4500 {
                        e[lane] ^= 0x1_0000;
                    }
                    c.chars(i * CP, &e);
                }
                c.rules()
            };
            let _ = &run;
            // LTP1 / LTP2 / LTP3 have the requested-pattern rule off without FLT_no_timeout; the pattern content rule alone is what the characters test
            let want_bad = if pat == 3 { vec!["HDMI21-T10", "HDMI21-T12"] } else { vec!["HDMI21-T12"] };
            let want_ok = if pat == 3 { vec!["HDMI21-T10"] } else { vec![] };
            assert_eq!(run(false), want_ok, "LTP{pat} lane {lane}");
            assert_eq!(run(true), want_bad, "LTP{pat} lane {lane} with a bad character");
        }
    }
}

#[test]
fn the_map_length_field_cannot_exceed_1023() {
    // the equivalence argument for the +1 mutant of V21.max_len (docs/ref/hdmi/mutation2-frl.md): a 10 bit field has no value above 1023
    for w in [0u16, 0x03FF, 0xFFFF, 0x8000] {
        assert!(packet::map_parts(w).1 <= 1023);
    }
    assert_eq!(packet::map_parts(0xFFFF).1, 1023);
}

#[test]
fn a_lost_super_block_in_the_middle_of_a_line_or_a_control_run_is_only_rule_r1() {
    // an active line split over three Super Blocks, the middle one uncorrectable: the next Super Block's rest of the line (no guard band) and its blanking packet must not fire F8 / F9 / F10
    let mut d = D::hc(Lanes::L3, 30);
    d.auto_bits = true;
    let l = packet::active_chars(&[0x40u8; 30]);
    d.sb(&pad(vec![]));
    d.sb(&pad(pkt(ty::ACTIVE, &l[..10])));
    let lost = uncorrectable(Lanes::L3, &pad(vec![]));
    let ps = d.tx.super_block(lanes::marker(d.k), &lost);
    d.feed(ps);
    d.k += 1;
    let t = d.t;
    d.chk.access(sk(t, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2])); // the lanes locked at the end of the third Super Block
    d.sb(&pad(cat(&[pkt(ty::ACTIVE, &l[10..]), pkt(ty::BLANK, &[ctl(2)])])));
    assert_eq!(d.rules(), vec!["HDMI21-R1"]);
    // a control run (RC = 2) before the lost Super Block and the same control character after it: not a non-maximal repeat count
    let mut d = D::new(Lanes::L3);
    d.auto_bits = true;
    d.sb(&pad(pkt(ty::BLANK, &[ctl(2)])));
    d.sb(&pad(vec![]));
    let lost = uncorrectable(Lanes::L3, &pad(vec![]));
    let ps = d.tx.super_block(lanes::marker(d.k), &lost);
    d.feed(ps);
    d.k += 1;
    let t = d.t;
    d.chk.access(sk(t, off::STATUS_0, st::LOCKED[0] | st::LOCKED[1] | st::LOCKED[2]));
    d.sb(&pad(pkt(ty::BLANK, &[ctl(5)])));
    assert_eq!(d.rules(), vec!["HDMI21-R1"]);
}

/// Replay a bench run (SCDC log and transmitter announcements, accesses first at equal times) into a checker.
fn replay(b: &Bench, end: Ps) -> Vec<&'static str> {
    let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
    let (mut ai, mut ti) = (0, 0);
    while ai < b.scdc.log.len() || ti < b.acts.len() {
        let take_access = match (b.scdc.log.get(ai), b.acts.get(ti)) {
            (Some(a), Some((t, _))) => a.t <= *t,
            (Some(_), None) => true,
            _ => false,
        };
        if take_access {
            c.access(b.scdc.log[ai]);
            ai += 1;
        } else {
            let (t, a) = b.acts[ti];
            c.tx(t, a);
            ti += 1;
        }
    }
    c.finish(end);
    for v in &c.violations {
        println!("replay: {v}");
        for a in b.scdc.log.iter().filter(|a| a.t + 3 * MS >= v.t && a.t <= v.t) {
            println!("   {a:?}");
        }
    }
    c.rules()
}

#[test]
fn retraining_from_lts_p_goes_back_through_lts_3_and_returns_to_lts_p_without_a_violation() {
    let mut b = Bench::new(src_cfg(), SinkCfg::new());
    b.run(60 * MS);
    assert_eq!(b.src.state, hdmi::frl::train::SrcState::Passed);
    let before = b.acts.len();
    // the sink asks for retraining at the current rate
    let t = b.t;
    b.snk.request_retrain(t, &mut b.scdc);
    b.resume(t + 200 * MS);
    assert_eq!(b.src.state, hdmi::frl::train::SrcState::Passed, "back in LTS:P");
    assert!(b.acts[before..].iter().any(|(_, a)| matches!(a, TxAct::FrlGaps { .. })), "FRL transmission restarted");
    assert!(b.acts[before..].iter().any(|(_, a)| matches!(a, TxAct::Ltp { .. })), "the patterns were trained again");
    assert!(b.acts[before..].iter().any(|(_, a)| *a == TxAct::Video), "FRL_start again: video again");
    assert_eq!(replay(&b, t + 200 * MS), Vec::<&str>::new());
}

#[test]
fn tri_byte_streams_of_other_pixel_encodings_cross_the_frl_layer_bit_exactly() {
    use hdmi::frl::stream::{FrlSink, FrlSource, SrcCfg};
    use hdmi::source::{Raster, Source, SourceCfg, default_pixel_422};
    // YCbCr 4:2:2 packing (the video layer's), and an odd Tri-Byte count per line like 4:2:0 at half the Tri-Byte rate: the FRL layer only moves Tri-Bytes
    for hact in [32u32, 17] {
        let mut r = Raster::tiny();
        r.hactive = hact;
        let mut cfg = SourceCfg::new(r);
        cfg.audio = None;
        cfg.pixel = default_pixel_422;
        let mut s = Source::new(cfg);
        let tmds = s.next_frame();
        let tb = packet::tmds_to_tb(&tmds).unwrap();
        let mut src = FrlSource::new(SrcCfg::new(Lanes::L4));
        src.push_tb(&tb);
        let mut sink = FrlSink::new(Lanes::L4);
        let mut t = 0;
        while src.pending_items() > 0 || src.stats.super_blocks < 3 {
            sink.step(t, &src.next_period());
            t += CP;
        }
        for _ in 0..1100 {
            sink.step(t, &src.next_period());
            t += CP;
        }
        let n = sink.tb.len().min(tb.len());
        assert_eq!(sink.tb[..n], tb[..n], "hact {hact}");
        assert!(n + 200 >= tb.len(), "the frame arrives (hact {hact}): {} of {}", sink.tb.len(), tb.len());
    }
}

#[test]
fn every_ced_register_byte_is_checked_on_its_own_and_the_fourth_lane_only_with_four_lanes() {
    // 6.5.4.3 / 10.4.1.8: a Source's read of 0x50 .. 0x56 (and 0x57 / 0x58 with four lanes) must match the counters the link has; one wrong byte is one CedCount report, and
    // a wrong lane 3 byte is no report on a three lane link (those registers are not defined there)
    for lanes in [Lanes::L3, Lanes::L4] {
        let four = lanes == Lanes::L4;
        for target in std::iter::once(None).chain((0..9usize).map(Some)) {
            let mut d = D::new(lanes);
            d.auto_bits = true;
            for _ in 0..3 {
                d.sb(&pad(vec![]));
            }
            let mut c = Counters::new();
            for l in 0..lanes.n() {
                c.start_lane(l);
            }
            let mut regs = c.registers(four);
            if let Some(i) = target {
                regs[i] = regs[i].wrapping_add(1);
            }
            let t = d.t + 10;
            for (i, v) in regs[..9].iter().enumerate() {
                d.chk.access(rd(t, 0x50 + i as u8, *v));
            }
            d.chk.finish(t + 1);
            let want = match target {
                None => 0,
                Some(i) if i <= 6 || four => 1,
                Some(_) => 0,
            };
            let got: Vec<_> = d.chk.violations.iter().map(|v| v.rule.id()).collect();
            assert_eq!(got.len(), want, "{lanes:?}, wrong byte {target:?}: {got:?}");
            assert!(got.iter().all(|id| *id == Rule::CedCount.id()), "{got:?}");
        }
    }
}

#[test]
fn both_rscc_bytes_are_checked_bit_for_bit_below_the_valid_flag() {
    // 6.5.4.3: RSCC is a 15 bit counter in 0x59 (low) and 0x5A bits 6:0 (high); bit 7 of 0x5A is RS_C_Valid (its own rule, RsccValid). One bit wrong in either byte is RsccCount alone.
    for (name, byte, xor) in [("clean", 0usize, 0u8), ("low bit 0", 9, 1), ("low bit 7", 9, 0x80), ("high bit 0", 10, 1), ("high bit 1", 10, 2), ("high bit 6", 10, 0x40)] {
        let mut d = D::new(Lanes::L3);
        d.auto_bits = true;
        for _ in 0..3 {
            d.sb(&pad(vec![]));
        }
        let mut c = Counters::new();
        for l in 0..3 {
            c.start_lane(l);
        }
        c.start_rs();
        let mut regs = c.registers(false);
        if byte != 0 {
            regs[byte] ^= xor;
        }
        let t = d.t + 10;
        for (i, v) in regs.iter().enumerate() {
            d.chk.access(rd(t, 0x50 + i as u8, *v));
        }
        d.chk.finish(t + 1);
        let got: Vec<_> = d.chk.violations.iter().map(|v| v.rule.id()).collect();
        let want: Vec<&str> = if byte == 0 { vec![] } else { vec![Rule::RsccCount.id()] };
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn a_clean_read_of_an_rscc_of_256_is_not_a_violation() {
    // 6.5.4.3: 128 Super Blocks with one replaced character each = 256 corrected symbols: 0x59 reads 0x00 and 0x5A reads RS_C_Valid | 1 (bit 8 of the count); a checker that
    // masked the high byte wrongly would flag the correct read
    let mut d = D::new(Lanes::L3);
    d.auto_bits = true;
    for _ in 0..3 {
        d.sb(&pad(vec![]));
    }
    for _ in 0..128 {
        d.sb_enc(&pad(vec![]), |ps| {
            ps[10][0] = 0x3FF << 8 | 0xFF;
        });
    }
    let t = d.t + 10;
    d.chk.access(rd(t, 0x59, 0x00));
    d.chk.access(rd(t, 0x5A, 0x81));
    let r = d.rules();
    assert!(r.is_empty(), "{r:?}");
    let mut d2 = D::new(Lanes::L3);
    d2.auto_bits = true;
    for _ in 0..3 {
        d2.sb(&pad(vec![]));
    }
    for _ in 0..128 {
        d2.sb_enc(&pad(vec![]), |ps| {
            ps[10][0] = 0x3FF << 8 | 0xFF;
        });
    }
    let t = d2.t + 10;
    d2.chk.access(rd(t, 0x59, 0x00));
    d2.chk.access(rd(t, 0x5A, 0x80));
    assert_eq!(d2.rules(), vec![Rule::RsccCount.id()], "the high byte must be 1");
}

#[test]
fn the_guard_band_of_a_line_is_judged_once_and_as_soon_as_its_6_bytes_are_there() {
    // 6.5.1.4: every active line starts with the guard band (AB 55 AB AB 55 AB). One bad line is one report, whether the line comes in one packet or word by word, and a
    // line that is nothing but its 6 guard bytes is judged too.
    let bad_words = |w: &mut Vec<u16>| w[0] = 0xAB55;
    for (name, split) in [("one packet", false), ("word by word", true)] {
        for body in [0usize, 24] {
            let mut w = packet::active_chars(&vec![0x40u8; body]);
            if body == 0 {
                w.truncate(3);
            }
            let clean = w.clone();
            bad_words(&mut w);
            for (bad, words) in [(false, clean), (true, w)] {
                let mut d = D::new(Lanes::L4);
                let mut p = Vec::new();
                if split {
                    for x in &words {
                        p.extend(pkt(ty::ACTIVE, &[*x]));
                    }
                } else {
                    p.extend(pkt(ty::ACTIVE, &words));
                }
                p.extend(pkt(ty::BLANK, &[ctl(0)]));
                d.sb(&pad(p));
                d.chk.finish(d.t);
                let n = d.chk.violations.iter().filter(|v| v.rule == Rule::GuardBand).count();
                assert_eq!(n, usize::from(bad), "{name}, {body} data bytes, bad {bad}: {:?}", d.chk.violations.iter().map(|v| v.rule.id()).collect::<Vec<_>>());
            }
        }
    }
}

#[test]
fn writing_a_rate_before_flt_ready_is_flagged_for_every_rate_but_0() {
    // 6.4.2.3: FRL_Rate may be written non-zero only after FLT_ready was read as 1; writing 0 (back to TMDS) is not a training start
    let run = |rate: u8, ready: bool| {
        let mut c = Checker::new(CheckCfg { data: false, ..CheckCfg::new(Lanes::L4) });
        if ready {
            c.access(rd(500_000, off::STATUS_0, st::FLT_READY));
        }
        c.access(wr(MS, off::CONFIG_1, rate));
        c.rules().contains(&Rule::ReadyFirst.id())
    };
    for rate in 1..=6u8 {
        assert!(run(rate, false), "rate {rate} before FLT_ready");
        assert!(!run(rate, true), "rate {rate} after FLT_ready");
    }
    assert!(!run(0, false), "rate 0 is not a link training start");
}

#[test]
fn a_super_block_with_no_marker_on_any_lane_is_marker_spacing_alone() {
    // 6.5.1.1 / 6.5.2: a Super Block starts with an SSB / SR character on every lane. All lanes without one is the "no marker" branch of the spacing rule (the existing negative of
    // MarkerSpacing is the other branch: a marker in the middle of a Super Block); one lane without is MarkerLanes, not this rule.
    for l in [Lanes::L3, Lanes::L4] {
        let mut d = D::new(l);
        d.sb(&pad(vec![]));
        d.sb_lanes(&pad(vec![]), |ls| {
            for lane in ls.iter_mut() {
                lane[0] = Sym::Data(0);
            }
        });
        assert_eq!(d.rules(), vec![Rule::MarkerSpacing.id()], "{l:?}");
    }
}
