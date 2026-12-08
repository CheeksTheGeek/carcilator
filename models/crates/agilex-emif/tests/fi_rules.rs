// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Agilex 7 F/I-Series: one negative, one at-limit and one picosecond-exact test per rule (`AGX7FI-*`), on hand-made pin sequences (the monitor sees only the pins).
//! `neg`: the sequence breaks exactly the rule (and no other); `limit`: the closest legal sequence gives no violation; `ps`: with a 3333 ps clock the violation is reported
//! at exactly `cycle * 3333` ps, the clock of the offending event (one clock early or late fails). A few extra tests pin the corners the three do not reach.
#![allow(dead_code)]
use agilex_emif::BEAT;
use agilex_emif::avl_chk::{Monitor, Snap};
use agilex_emif::avl_front::{ALL_LANES, AvlCfg, AvlIn, AvlOut};
use agilex_emif::avl_rules::AvlRule;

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

fn ok() -> AvlOut {
    AvlOut { cal: true, ready: true, early_ready: true, ..AvlOut::default() }
}

fn o3(cal: bool, ready: bool, early: bool) -> AvlOut {
    AvlOut { cal, ready, early_ready: early, ..AvlOut::default() }
}

fn valid(data: [u8; BEAT]) -> AvlOut {
    AvlOut { readdatavalid: true, readdata: data, ..ok() }
}

fn rd(addr: u32, bc: u8) -> AvlIn {
    AvlIn { read: true, address: addr, burstcount: bc, ..AvlIn::default() }
}

fn wr(addr: u32, data: [u8; BEAT], be: u32, bc: u8) -> AvlIn {
    AvlIn { write: true, address: addr, writedata: data, byteenable: be, burstcount: bc, ..AvlIn::default() }
}

impl P {
    fn new(dm: bool, period: u64) -> P {
        P { mon: Monitor::new(AvlCfg { dm, ..AvlCfg::new() }), n: 0, period }
    }
    fn cyc(&mut self, i: AvlIn, o: AvlOut) -> u64 {
        let at = self.n;
        self.mon.step(&Snap { t_ps: at * self.period, i, o });
        self.n += 1;
        at
    }
    fn idle(&mut self) -> u64 {
        self.cyc(AvlIn::default(), ok())
    }
    fn w(&mut self, addr: u32, data: [u8; BEAT], be: u32) -> u64 {
        self.cyc(wr(addr, data, be, 1), ok())
    }
    fn r(&mut self, addr: u32) -> u64 {
        self.cyc(rd(addr, 1), ok())
    }
    fn v(&mut self, data: [u8; BEAT]) -> u64 {
        self.cyc(AvlIn::default(), valid(data))
    }
}

macro_rules! rule_tests {
    ($m:ident, $rule:expr, $dm:expr, $bad:expr, $good:expr) => {
        mod $m {
            use super::*;
            #[test]
            fn neg() {
                let mut p = P::new($dm, 4000);
                ($bad)(&mut p);
                assert_eq!(p.mon.rules_hit(), vec![$rule], "{:?}", p.mon.violations);
            }
            #[test]
            fn limit() {
                let mut p = P::new($dm, 4000);
                ($good)(&mut p);
                assert!(p.mon.violations.is_empty(), "{:?}", p.mon.violations);
            }
            #[test]
            fn ps() {
                let mut p = P::new($dm, 3333);
                let at = ($bad)(&mut p);
                let v = p.mon.violations.first().expect("a violation");
                assert_eq!((v.rule, v.t_ps), ($rule, at * 3333), "{:?}", p.mon.violations);
            }
        }
    };
}

// ---- CAL-1: no ready before calibration
fn cal1_bad(p: &mut P) -> u64 {
    let a = p.cyc(AvlIn::default(), o3(false, true, true));
    p.cyc(AvlIn::default(), o3(false, true, true));
    a
}
fn cal1_good(p: &mut P) {
    p.cyc(AvlIn::default(), o3(false, false, false));
    p.cyc(AvlIn::default(), o3(false, false, true));
    p.cyc(AvlIn::default(), ok());
}
rule_tests!(cal1, AvlRule::Cal, true, cal1_bad, cal1_good);

// ---- CAL-2: success and fail exclusive
fn cal2_bad(p: &mut P) -> u64 {
    p.cyc(AvlIn::default(), AvlOut { cal_fail: true, ..ok() })
}
fn cal2_good(p: &mut P) {
    // a failed calibration alone: no success, no ready
    p.cyc(AvlIn::default(), AvlOut { cal_fail: true, ..o3(false, false, false) });
    p.cyc(AvlIn::default(), AvlOut { cal_fail: true, ..o3(false, false, false) });
}
rule_tests!(cal2, AvlRule::CalExcl, true, cal2_bad, cal2_good);

// ---- EARLY-1: early_ready(t) == ready(t+1)
fn early_bad(p: &mut P) -> u64 {
    p.cyc(AvlIn::default(), o3(true, false, false));
    p.cyc(AvlIn::default(), o3(true, true, true))
}
fn early_good(p: &mut P) {
    p.cyc(AvlIn::default(), o3(true, false, true));
    p.cyc(AvlIn::default(), o3(true, true, false));
    p.cyc(AvlIn::default(), o3(true, false, true));
    p.cyc(AvlIn::default(), o3(true, true, true));
}
rule_tests!(early, AvlRule::Early, true, early_bad, early_good);

#[test]
fn early_ready_high_before_a_low_ready_is_caught() {
    let mut p = P::new(true, 4000);
    p.cyc(AvlIn::default(), o3(true, true, true));
    p.cyc(AvlIn::default(), o3(true, false, true));
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Early]);
}

// ---- RVAL-1: readdatavalid counts and latency
fn rval_bad(p: &mut P) -> u64 {
    // the valid of the very clock the read is accepted in (and nothing pending): latency 0
    p.cyc(rd(5, 1), AvlOut { readdatavalid: true, ..ok() })
}
fn rval_good(p: &mut P) {
    p.cyc(rd(5, 1), ok());
    p.v([0; BEAT]);
    p.cyc(rd(6, 2), ok());
    p.v([0; BEAT]);
    p.v([0; BEAT]);
    p.idle();
}
rule_tests!(rval, AvlRule::Rval, true, rval_bad, rval_good);

#[test]
fn rval_valid_after_the_burst_is_complete() {
    let mut p = P::new(true, 4000);
    p.r(5);
    p.v([0; BEAT]);
    let at = p.v([0; BEAT]);
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Rval]);
    assert_eq!(p.mon.violations[0].t_ps, at * 4000);
}

#[test]
fn rval_missing_beat_is_reported_at_finish() {
    let mut p = P::new(true, 4000);
    p.cyc(rd(5, 3), ok());
    p.v([0; BEAT]);
    p.v([0; BEAT]);
    assert!(p.mon.violations.is_empty());
    assert_eq!(p.mon.outstanding(), 1);
    p.mon.finish(12345);
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Rval]);
    assert_eq!(p.mon.violations[0].t_ps, 12345);
}

#[test]
fn rval_all_beats_returned_finishes_clean() {
    let mut p = P::new(true, 4000);
    p.cyc(rd(5, 2), ok());
    p.v([0; BEAT]);
    p.v([0; BEAT]);
    p.mon.finish(1);
    assert!(p.mon.violations.is_empty());
    assert_eq!(p.mon.outstanding(), 0);
}

// ---- ORD-1: data in command order
fn ord_setup(p: &mut P) {
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x20, d(2), ALL_LANES);
    p.r(0x10);
    p.r(0x20);
}
fn ord_bad(p: &mut P) -> u64 {
    ord_setup(p);
    let at = p.v(d(2));
    p.v(d(1));
    at
}
fn ord_good(p: &mut P) {
    ord_setup(p);
    p.v(d(1));
    p.v(d(2));
}
rule_tests!(ord, AvlRule::Ord, true, ord_bad, ord_good);

#[test]
fn ord_swap_of_two_equal_bursts_of_two_words() {
    let mut p = P::new(true, 4000);
    p.cyc(wr(0x10, d(1), ALL_LANES, 2), ok());
    p.cyc(wr(0, d(2), ALL_LANES, 1), ok());
    p.cyc(wr(0x20, d(3), ALL_LANES, 2), ok());
    p.cyc(wr(0, d(4), ALL_LANES, 1), ok());
    p.cyc(rd(0x10, 2), ok());
    p.cyc(rd(0x20, 2), ok());
    for k in [3, 4, 1, 2] {
        p.v(d(k));
    }
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Ord]);
    assert_eq!(p.mon.violations.len(), 4);
}

// ---- BE-1: byteenable 0 leaves the byte unchanged
fn be_setup(p: &mut P) {
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x10, d(2), 0xffff);
    p.r(0x10);
}
fn be_bad(p: &mut P) -> u64 {
    be_setup(p);
    p.v(d(2))
}
fn be_good(p: &mut P) {
    be_setup(p);
    let mut want = d(1);
    want[..16].copy_from_slice(&d(2)[..16]);
    p.v(want);
    // a write with byteenable 0 changes nothing
    p.w(0x10, d(9), 0);
    p.r(0x10);
    p.v(want);
}
rule_tests!(be, AvlRule::Be, true, be_bad, be_good);

#[test]
fn be_masked_lane_value_that_differs_in_one_lane_is_data_not_be() {
    let mut p = P::new(true, 4000);
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x10, d(2), ALL_LANES & !1);
    p.r(0x10);
    // lane 0 was masked and received the written value (byteenable ignored on that lane only): one lane, no firm explanation
    let mut got = d(1);
    got[1..].copy_from_slice(&d(2)[1..]);
    got[0] = d(2)[0];
    p.v(got);
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Data]);
}

#[test]
fn be_ignored_is_proven_by_a_two_lane_report_and_takes_over_the_single_lane_one() {
    let mut p = P::new(true, 4000);
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x10, d(2), ALL_LANES & !1);
    p.w(0x20, d(3), ALL_LANES);
    p.w(0x20, d(4), 0xffff);
    p.r(0x10);
    p.r(0x20);
    p.v(d(2));
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Data]);
    assert_eq!(p.mon.violations.len(), 1);
    p.v(d(4));
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Be]);
    assert_eq!(p.mon.violations.len(), 2);
}

// ---- DATA-1: read data is what was written
fn data_setup(p: &mut P) {
    p.w(0x10, d(1), ALL_LANES);
    p.r(0x10);
}
fn data_bad(p: &mut P) -> u64 {
    data_setup(p);
    let mut x = d(1);
    x[0] ^= 1;
    p.v(x)
}
fn data_good(p: &mut P) {
    data_setup(p);
    p.v(d(1));
    // a word never written is not checked
    p.r(0x99);
    p.v(d(7));
}
rule_tests!(data, AvlRule::Data, true, data_bad, data_good);

#[test]
fn data_read_sees_the_write_accepted_before_it_not_the_one_after() {
    // the read is accepted, then the word is rewritten; the data of the read is the old value
    let mut p = P::new(true, 4000);
    p.w(0x10, d(1), ALL_LANES);
    p.r(0x10);
    p.w(0x10, d(2), ALL_LANES);
    p.v(d(1));
    assert!(p.mon.violations.is_empty(), "{:?}", p.mon.violations);
}

#[test]
fn data_burst_words_are_consecutive() {
    let mut p = P::new(true, 4000);
    p.cyc(wr(0x10, d(1), ALL_LANES, 3), ok());
    p.cyc(wr(0, d(2), ALL_LANES, 1), ok());
    p.cyc(wr(0, d(3), ALL_LANES, 1), ok());
    p.cyc(rd(0x11, 2), ok());
    p.v(d(2));
    p.v(d(3));
    assert!(p.mon.violations.is_empty(), "{:?}", p.mon.violations);
    assert_eq!(p.mon.writes, 1);
    assert_eq!(p.mon.reads, 1);
}

// ---- HOLD-1: the request is held while ready is low
fn hold_bad(p: &mut P) -> u64 {
    p.cyc(rd(5, 1), o3(true, false, true));
    p.cyc(AvlIn::default(), ok())
}
fn hold_good(p: &mut P) {
    p.cyc(rd(5, 1), o3(true, false, true));
    p.cyc(rd(5, 1), o3(true, true, false));
    p.cyc(wr(6, d(1), ALL_LANES, 1), o3(true, false, true));
    p.cyc(wr(6, d(1), ALL_LANES, 1), ok());
    // not held once accepted
    p.idle();
}
rule_tests!(hold, AvlRule::Hold, true, hold_bad, hold_good);

#[test]
fn hold_every_field_is_checked() {
    let base = wr(6, d(1), 0xff, 4);
    let variants: Vec<AvlIn> = vec![
        AvlIn { address: 7, ..base },
        AvlIn { burstcount: 5, ..base },
        AvlIn { byteenable: 0xfe, ..base },
        AvlIn { writedata: d(2), ..base },
        AvlIn { write: false, read: true, ..base },
    ];
    for (k, v) in variants.into_iter().enumerate() {
        let mut p = P::new(true, 4000);
        p.cyc(base, o3(true, false, true));
        p.cyc(v, ok());
        assert!(p.mon.rules_hit().contains(&AvlRule::Hold), "variant {k}");
    }
    // the read-data lines of a read do not count
    let mut p = P::new(true, 4000);
    p.cyc(rd(5, 1), o3(true, false, true));
    p.cyc(AvlIn { writedata: d(3), ..rd(5, 1) }, ok());
    assert!(p.mon.violations.is_empty());
}

// ---- BCNT-1: burstcount >= 1
fn bcnt_bad(p: &mut P) -> u64 {
    p.cyc(rd(5, 0), ok())
}
fn bcnt_good(p: &mut P) {
    p.cyc(rd(5, 1), ok());
    p.cyc(rd(6, 127), ok());
    // the later beats of a write burst carry a burstcount that is ignored
    p.cyc(wr(0x10, d(1), ALL_LANES, 2), ok());
    p.cyc(wr(0, d(2), ALL_LANES, 0), ok());
}
rule_tests!(bcnt, AvlRule::Bcnt, true, bcnt_bad, bcnt_good);

#[test]
fn bcnt_write_start_with_zero() {
    let mut p = P::new(true, 4000);
    let at = p.cyc(wr(0x10, d(1), ALL_LANES, 0), ok());
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Bcnt]);
    assert_eq!(p.mon.violations[0].t_ps, at * 4000);
}

#[test]
fn bcnt_is_reported_when_accepted_not_while_waiting() {
    let mut p = P::new(true, 4000);
    p.cyc(rd(5, 0), o3(true, false, true));
    assert_eq!(p.mon.violations.len(), 0);
    p.cyc(rd(5, 0), ok());
    assert_eq!(p.mon.violations.len(), 1);
}

// ---- RW-1: not read and write together
fn rw_bad(p: &mut P) -> u64 {
    p.cyc(AvlIn { read: true, ..wr(5, d(1), ALL_LANES, 1) }, ok())
}
fn rw_good(p: &mut P) {
    p.w(5, d(1), ALL_LANES);
    p.r(5);
    // both high while not ready is not a command
    p.cyc(AvlIn::default(), o3(true, true, false));
    p.cyc(AvlIn { read: true, ..wr(5, d(1), ALL_LANES, 1) }, o3(true, false, false));
}
rule_tests!(rw, AvlRule::Rw, true, rw_bad, rw_good);

// ---- WRB-1: no read inside a write burst
fn wrb_bad(p: &mut P) -> u64 {
    p.cyc(wr(0x10, d(1), ALL_LANES, 2), ok());
    p.cyc(rd(0x40, 1), ok())
}
fn wrb_good(p: &mut P) {
    p.cyc(wr(0x10, d(1), ALL_LANES, 2), ok());
    p.cyc(wr(0, d(2), ALL_LANES, 1), ok());
    p.cyc(rd(0x40, 1), ok());
}
rule_tests!(wrb, AvlRule::Wrb, true, wrb_bad, wrb_good);

// ---- ALIGN-1 (data masking disabled): even word addresses
fn align_bad(p: &mut P) -> u64 {
    p.cyc(rd(3, 1), ok())
}
fn align_good(p: &mut P) {
    p.cyc(rd(2, 1), ok());
    p.cyc(rd(0, 1), ok());
    p.cyc(wr(4, d(1), ALL_LANES, 1), ok());
}
rule_tests!(align, AvlRule::Align, false, align_bad, align_good);

#[test]
fn align_odd_write_start_and_dm_enabled() {
    let mut p = P::new(false, 4000);
    p.cyc(wr(3, d(1), ALL_LANES, 1), ok());
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Align]);
    // data masking enabled: wordAddrDivBy is 1
    let mut q = P::new(true, 4000);
    q.cyc(rd(3, 1), ok());
    q.cyc(wr(5, d(1), ALL_LANES, 1), ok());
    assert!(q.mon.violations.is_empty());
}

// ---- DM-1 (data masking disabled): every write lane enabled
fn dm_bad(p: &mut P) -> u64 {
    p.cyc(wr(2, d(1), 0xffff, 1), ok())
}
fn dm_good(p: &mut P) {
    p.cyc(wr(2, d(1), ALL_LANES, 1), ok());
    // a read ignores byteenable
    p.cyc(AvlIn { byteenable: 0x3, ..rd(4, 1) }, ok());
}
rule_tests!(dm, AvlRule::Dm, false, dm_bad, dm_good);

#[test]
fn dm_enabled_allows_partial_and_zero() {
    let mut p = P::new(true, 4000);
    p.cyc(wr(2, d(1), 0xffff, 1), ok());
    p.cyc(wr(3, d(1), 0, 1), ok());
    assert!(p.mon.violations.is_empty());
}

// ---- BEADJ-1: contiguous byteenable
fn beadj_bad(p: &mut P) -> u64 {
    p.cyc(wr(2, d(1), 0x0f0f_0f0f, 1), ok())
}
fn beadj_good(p: &mut P) {
    for be in [0x0000_0ff0, 0x8000_0000, 1, 0x0000_0003, 0xffff_ffff, 0xffff_fffe, 0x7fff_fffe, 0] {
        p.cyc(wr(2, d(1), be, 1), ok());
    }
    // checked on writes only
    p.cyc(AvlIn { byteenable: 0x0f0f_0f0f, ..rd(4, 1) }, ok());
}
rule_tests!(beadj, AvlRule::BeAdj, true, beadj_bad, beadj_good);

#[test]
fn beadj_two_separate_lanes() {
    let mut p = P::new(true, 4000);
    p.cyc(wr(2, d(1), 0b101, 1), ok());
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::BeAdj]);
    let mut q = P::new(true, 4000);
    q.cyc(wr(2, d(1), 0b110, 1), ok());
    assert!(q.mon.violations.is_empty());
}

// ---- BBT-1: beginbursttransfer only in the first clock of a burst
fn bbt_bad(p: &mut P) -> u64 {
    p.cyc(AvlIn { bbt: true, ..rd(5, 1) }, o3(true, false, true));
    p.cyc(AvlIn { bbt: true, ..rd(5, 1) }, ok())
}
fn bbt_good(p: &mut P) {
    p.cyc(AvlIn { bbt: true, ..rd(5, 1) }, o3(true, false, true));
    p.cyc(rd(5, 1), ok());
    // the first clock of the next command, accepted at once
    p.cyc(AvlIn { bbt: true, ..wr(7, d(1), ALL_LANES, 2) }, ok());
    p.cyc(wr(0, d(2), ALL_LANES, 1), ok());
    p.cyc(AvlIn { bbt: true, ..wr(8, d(3), ALL_LANES, 1) }, ok());
    // optional: a burst without bbt at all
    p.cyc(rd(9, 1), ok());
}
rule_tests!(bbt, AvlRule::Bbt, true, bbt_bad, bbt_good);

#[test]
fn bbt_without_a_command_and_on_a_later_write_beat() {
    let mut p = P::new(true, 4000);
    p.cyc(AvlIn { bbt: true, ..AvlIn::default() }, ok());
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Bbt]);
    let mut q = P::new(true, 4000);
    q.cyc(AvlIn { bbt: true, ..wr(0x10, d(1), ALL_LANES, 2) }, ok());
    assert!(q.mon.violations.is_empty());
    q.cyc(AvlIn { bbt: true, ..wr(0, d(2), ALL_LANES, 1) }, ok());
    assert_eq!(q.mon.rules_hit(), vec![AvlRule::Bbt]);
}

// ---- monitor bookkeeping (found by the mutation round: counters, cap, shadow, attribution corners)
#[test]
fn counters_count_commands_and_read_beats() {
    let mut p = P::new(true, 4000);
    p.w(1, d(1), ALL_LANES);
    p.cyc(wr(2, d(2), ALL_LANES, 2), ok());
    p.cyc(wr(0, d(3), ALL_LANES, 1), ok());
    p.r(1);
    p.cyc(rd(2, 2), ok());
    p.v(d(1));
    p.v(d(2));
    p.v(d(3));
    assert!(p.mon.violations.is_empty(), "{:?}", p.mon.violations);
    assert_eq!((p.mon.writes, p.mon.reads, p.mon.beats_checked, p.mon.allowed), (2, 2, 3, 0));
}

#[test]
fn an_allowed_rule_is_counted_not_recorded() {
    let mut p = P::new(true, 4000);
    p.mon.allow.push(AvlRule::Bcnt);
    p.cyc(rd(5, 0), ok());
    p.cyc(rd(6, 0), ok());
    assert!(p.mon.violations.is_empty());
    assert_eq!(p.mon.allowed, 2);
}

#[test]
fn at_most_2000_violations_are_recorded() {
    let mut p = P::new(true, 4000);
    for _ in 0..1999 {
        p.cyc(AvlIn::default(), o3(false, true, true));
    }
    assert_eq!(p.mon.violations.len(), 1999);
    p.cyc(AvlIn::default(), o3(false, true, true));
    assert_eq!(p.mon.violations.len(), 2000);
    p.cyc(AvlIn::default(), o3(false, true, true));
    assert_eq!(p.mon.violations.len(), 2000);
}

#[test]
fn shadow_knows_exactly_the_lanes_written() {
    let mut p = P::new(true, 4000);
    p.w(0x10, d(1), 0x0000_00f0);
    for lane in 0..BEAT {
        let want = (4..8).contains(&lane).then_some(d(1)[lane]);
        assert_eq!(p.mon.shadow(0x10, lane), want, "lane {lane}");
    }
    assert_eq!(p.mon.shadow(0x11, 4), None);
}

/// A firm BE-1 report (a half-word write whose strobe the shell ignored) at word 0x20: afterwards BE-1 is proven for the run.
fn prove_be(p: &mut P) {
    p.w(0x20, d(3), ALL_LANES);
    p.w(0x20, d(4), 0xffff);
    p.r(0x20);
    p.v(d(4));
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Be]);
}

#[test]
fn a_clean_read_clears_what_a_masked_lane_would_have_held() {
    let mut p = P::new(true, 4000);
    prove_be(&mut p);
    p.w(0x10, d(5), ALL_LANES);
    p.w(0x10, d(6), ALL_LANES & !1);
    let mut merged = d(6);
    merged[0] = d(5)[0];
    p.r(0x10);
    p.v(merged);
    // the lane was read back clean: a later single-lane mismatch equal to the masked write's value is plain data, not BE-1 (which is proven)
    p.r(0x10);
    p.v(d(6));
    assert_eq!(p.mon.violations.last().unwrap().rule, AvlRule::Data, "{:?}", p.mon.violations);
    // without the clean read in between the same single-lane mismatch is taken for BE-1, which is proven
    let mut q = P::new(true, 4000);
    prove_be(&mut q);
    q.w(0x10, d(5), ALL_LANES);
    q.w(0x10, d(6), ALL_LANES & !1);
    q.r(0x10);
    q.v(d(6));
    assert_eq!(q.mon.violations.last().unwrap().rule, AvlRule::Be, "{:?}", q.mon.violations);
}

#[test]
fn be_explaining_exactly_two_lanes_is_firm() {
    let mut p = P::new(true, 4000);
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x10, d(2), ALL_LANES & !3);
    p.r(0x10);
    p.v(d(2));
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Be]);
}

fn swapped_word(seed: u8, lanes: usize) -> [u8; BEAT] {
    let mut x = d(seed);
    for b in x.iter_mut().take(lanes) {
        *b ^= 0x5a;
    }
    x
}

#[test]
fn ord_difference_of_exactly_two_lanes_is_firm_of_one_is_not() {
    for (lanes, want) in [(2, AvlRule::Ord), (1, AvlRule::Data)] {
        let mut p = P::new(true, 4000);
        p.w(0x10, d(1), ALL_LANES);
        p.w(0x20, swapped_word(1, lanes), ALL_LANES);
        p.r(0x10);
        p.r(0x20);
        p.v(swapped_word(1, lanes));
        assert_eq!(p.mon.rules_hit(), vec![want], "{lanes} lanes");
    }
}

#[test]
fn ord_needs_the_whole_word_to_match_the_other_burst() {
    let mut p = P::new(true, 4000);
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x20, d(2), ALL_LANES);
    p.r(0x10);
    p.r(0x20);
    let mut x = d(2);
    x[0] ^= 1;
    p.v(x);
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Data]);
}

#[test]
fn ord_difference_is_counted_over_known_lanes_only() {
    // the expected word has one known lane: whatever else differs from the other burst's word is not evidence
    let mut p = P::new(true, 4000);
    p.cyc(wr(0x10, d(1), 0x1, 1), ok());
    p.w(0x20, d(2), ALL_LANES);
    p.r(0x10);
    p.r(0x20);
    p.v(d(2));
    assert_eq!(p.mon.rules_hit(), vec![AvlRule::Data]);
}

#[test]
fn the_report_names_the_beat() {
    let mut p = P::new(true, 4000);
    p.cyc(wr(0x10, d(1), ALL_LANES, 2), ok());
    p.cyc(wr(0, d(2), ALL_LANES, 1), ok());
    p.cyc(rd(0x10, 2), ok());
    p.v(d(1));
    let mut x = d(2);
    x[5] ^= 1;
    p.v(x);
    assert!(p.mon.violations[0].what.contains("lane 5 of beat 2 is"), "{}", p.mon.violations[0].what);
}

#[test]
fn an_allowed_ambiguous_report_is_not_reattributed_later() {
    let mut p = P::new(true, 4000);
    p.mon.allow.push(AvlRule::Data);
    p.w(0x10, d(1), ALL_LANES);
    p.w(0x10, d(2), ALL_LANES & !1);
    p.r(0x10);
    p.v(d(2));
    assert!(p.mon.violations.is_empty());
    assert_eq!(p.mon.allowed, 1);
    // another rule is recorded, then BE-1 is proven: the recorded violation keeps its rule
    p.cyc(AvlIn::default(), o3(false, true, true));
    p.cyc(AvlIn::default(), ok());
    p.w(0x20, d(3), ALL_LANES);
    p.w(0x20, d(4), 0xffff);
    p.r(0x20);
    p.v(d(4));
    assert_eq!(p.mon.violations.iter().map(|v| v.rule).collect::<Vec<_>>(), vec![AvlRule::Cal, AvlRule::Be]);
}

// ---- the rule table itself
#[test]
fn every_rule_has_a_test_module_above() {
    use agilex_emif::avl_rules::{AvlFault, AvlMFault};
    assert_eq!(AvlRule::ALL.len(), 15);
    for r in AvlRule::ALL {
        let faulted = AvlFault::ALL.iter().any(|f| f.rule() == Some(*r)) || AvlMFault::ALL.iter().any(|f| f.rule() == Some(*r));
        assert!(faulted, "{r:?} has no fault");
    }
}
