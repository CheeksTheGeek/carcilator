// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 low power (U4L-H1, U4L-H2) and Link Recovery (U4L-R1 .. U4L-R3) at their limits: synthetic Gen 4 Links built with the codecs, one or two lanes, sideband waves.
use std::collections::BTreeSet;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::gen4::{self, Ctl, TsKind};
use usb4_ll::lane::LaneTx4;
use usb4_ll::line::*;
use usb4_ll::sb::*;
use usb4_ll::t::*;

/// One lane of one direction: the words in tick order.
struct Lane {
    tx: LaneTx4,
    w: Vec<Word>,
}

impl Lane {
    fn new(l: usize) -> Lane {
        Lane { tx: LaneTx4::new(l), w: Vec::new() }
    }
    fn flush(&mut self) {
        let q: Vec<Word> = self.tx.q.drain(..).collect();
        self.w.extend(q);
    }
    fn ts(&mut self, k: TsKind, v: u8, n: usize) {
        for _ in 0..n {
            self.tx.ts(k, v);
            self.flush();
        }
    }
}

/// A Gen 4 Link of `n` lanes trained up to CL0 (De-skew Block and two idle blocks sent), per direction: `lanes[l]`.
fn trained(n: usize) -> Vec<Lane> {
    let mut v: Vec<Lane> = (0..n).map(Lane::new).collect();
    for (l, s) in v.iter_mut().enumerate() {
        s.ts(TsKind::Ts1, 1, 2);
        s.ts(TsKind::Ts1, 2, 16);
        s.tx.ts.load_prts(l);
        s.ts(TsKind::Ts2, 3, 2);
        s.ts(TsKind::Ts2, 4, 16);
        s.ts(TsKind::Ts3, 5, 2);
        s.ts(TsKind::Ts3, 6, 16);
        for k in 0..285 {
            let _ = k;
            s.ts(TsKind::Ts4, 0, 1);
        }
        for c in 1..=15u8 {
            s.ts(TsKind::Ts4, c, 1);
        }
        s.tx.activate();
    }
    for b in 0..3 {
        let payload = if b == 0 { gen4::deskew_payload(n) } else { (0..480u16).map(|i| ((i * 5 + 1) & 0x7FF, false)).collect() };
        let blk = gen4::fec_block(&payload);
        let per = blk.distribute(n);
        for (l, s) in v.iter_mut().enumerate() {
            s.tx.block(&per[l]);
            s.flush();
        }
    }
    v
}

fn ssc_stream(lanes: &[Lane]) -> usize {
    lanes[0].w.len()
}

fn check(d: [&[Lane]; 2], cfgf: impl Fn(&mut CheckCfg)) -> Checker {
    let mut cfg = CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, ..CheckCfg::default() };
    cfgf(&mut cfg);
    let mut chk = Checker::new(cfg);
    let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    let n = d.iter().map(|x| x.iter().map(|l| l.w.len()).max().unwrap_or(0)).max().unwrap_or(0) + 8;
    for i in 0..n {
        let mut a = quiet;
        let mut b = quiet;
        for (l, lane) in d[0].iter().enumerate() {
            a.lane[l] = *lane.w.get(i).unwrap_or(&Word::EI);
        }
        for (l, lane) in d[1].iter().enumerate() {
            b.lane[l] = *lane.w.get(i).unwrap_or(&Word::EI);
        }
        a.ssc = i > 400;
        b.ssc = i > 400;
        chk.feed(i as u64 * TICK_G4_PS, &a, &b);
    }
    chk
}

fn ids(c: &Checker) -> BTreeSet<&'static str> {
    c.rule_ids().into_iter().filter(|r| !["U4L-I4", "U4L-I6", "U4L-I7", "U4L-I8", "U4L-G9", "U4L-G10"].contains(r)).collect()
}

/// CL_OFF Ordered Sets after CL0: `n` of them per lane with the state fields `st`, `extra` Data blocks between the last CL_OFF and the idle on lane `l`.
fn cl_off(n: usize, st: [u8; 2], idle_after: [usize; 2], lanes: usize) -> Vec<Lane> {
    let mut v = trained(lanes);
    for (l, s) in v.iter_mut().enumerate() {
        s.tx.os_sets(Ctl::ClOff(st[l], 0), n);
        s.flush();
        for _ in 0..idle_after[l] {
            // Sets after the last CL_OFF that are not CL_OFF: Ignore Ordered Sets
            s.tx.os_sets(Ctl::Ignore, 1);
            s.flush();
        }
    }
    v
}

#[test]
fn a_clean_clx_entry_is_quiet() {
    for lanes in [1usize, 2] {
        let a = cl_off(126, [1, 1], [0, 0], lanes);
        let b = trained(lanes);
        let c = check([&a, &b], |_| {});
        let r = ids(&c);
        assert!(!r.iter().any(|x| x.starts_with("U4L-H")), "{lanes} lanes: {r:?}");
    }
}

#[test]
fn h1_126_cl_off_with_the_same_clx_state_on_every_lane() {
    for n in [125usize, 126, 127] {
        let a = cl_off(n, [2, 2], [0, 0], 2);
        let c = check([&a, &trained(2)], |_| {});
        assert_eq!(ids(&c).contains("U4L-H1"), n != 126, "{n} CL_OFF: {:?}", ids(&c));
    }
    // CLx State 1t / 2t are both fine, a lane with another state than lane 0 is not, a state of 0t / 3t is no CL_OFF at all
    for (st, bad) in [([1u8, 1u8], false), ([2, 2], false), ([1, 2], true), ([2, 1], true)] {
        let a = cl_off(126, st, [0, 0], 2);
        let c = check([&a, &trained(2)], |_| {});
        assert_eq!(ids(&c).contains("U4L-H1"), bad, "states {st:?}: {:?}", ids(&c));
    }
}

#[test]
fn h2_the_transmitter_is_idle_within_ttxoff_of_the_last_cl_off() {
    // `k` Sets of another kind between the last CL_OFF and the idle: the idle starts k + 1 units after it; tTxOff 150 ns + one unit = 138.1 units
    let lim = ((T_TX_OFF_MAX_G4 + TICK_G4_PS) / TICK_G4_PS) as usize;
    for k in [lim - 2, lim - 1, lim, lim + 1] {
        let a = cl_off(126, [1, 1], [k, k], 2);
        let c = check([&a, &trained(2)], |_| {});
        let r = ids(&c);
        let idle_at = (k as u64 + 1) * TICK_G4_PS;
        assert_eq!(r.contains("U4L-H2"), idle_at > T_TX_OFF_MAX_G4 + TICK_G4_PS, "{k} Sets after the last CL_OFF: {r:?}");
    }
}

// ---- Link Recovery ------------------------------------------------------------------------------------------------------------------------------------

struct Wave {
    e: Vec<(u64, bool)>,
}

impl Wave {
    fn new() -> Wave {
        Wave { e: Vec::new() }
    }
    fn level(&self, t: u64) -> bool {
        self.e.iter().rev().find(|x| x.0 <= t).is_none_or(|x| x.1)
    }
    fn txn(&mut self, t0: u64, bytes: &[u8]) -> u64 {
        let mut t = t0;
        for &b in bytes {
            let mut cur = true;
            let bits: Vec<bool> = std::iter::once(false).chain((0..8).map(|i| (b >> i) & 1 == 1)).chain(std::iter::once(true)).collect();
            for bit in bits {
                if bit != cur {
                    self.e.push((t, bit));
                    cur = bit;
                }
                t += SB_UI_NOM;
            }
        }
        t
    }
}

struct Rec {
    /// start of each direction's ELT_Recovery (None: none sent)
    elt: [Option<u64>; 2],
    /// the tick at which each direction's lane 0 goes idle (None: stays active)
    off: [Option<u64>; 2],
    /// generation announced by the Broadcast RT of each direction
    selgen: u8,
    /// a low on SBTX of dir x from `.0` for `.1` ps
    low: [Option<(u64, u64)>; 2],
    /// CL0 reached again at tick (None: never)
    end: u64,
    tscale: u64,
    trained: bool,
}

impl Default for Rec {
    fn default() -> Rec {
        Rec { elt: [Some(100 * US), Some(110 * US)], off: [Some(130 * US), Some(120 * US)], selgen: 4, low: [None; 2], end: 400 * US, tscale: 100, trained: true }
    }
}

fn recovery(r: &Rec) -> Checker {
    let cfg = CheckCfg { tscale: r.tscale, a_is_dfp: true, tol: 0, ..CheckCfg::default() };
    let mut chk = Checker::new(cfg);
    let mut w = [Wave::new(), Wave::new()];
    let els = else_sym(EltKind::Recovery);
    for d in 0..2 {
        // Broadcast RT with the generation, early
        w[d].txn(5 * US + d as u64 * 90 * US / 10, &Txn::rt_broadcast(if r.selgen == 4 { 0x01 } else { 0x09 }, r.selgen << 4 | 0x03).encode());
        if let Some(t) = r.elt[d] {
            w[d].txn(t, &Txn::Elt { els }.encode());
        }
        if let Some((t, dur)) = r.low[d] {
            w[d].e.push((t, false));
            w[d].e.push((t + dur, true));
        }
    }
    // lane 0 of each direction: a trained Link, then more idle blocks until it goes idle
    let mut lanes = [trained(1), trained(1)];
    if !r.trained {
        lanes = [vec![Lane::new(0)], vec![Lane::new(0)]];
    }
    let mut t = 0u64;
    let idle = Pins { lane: [Word::EI; 3], sb: Some(true), ssc: false };
    let end_tick = (r.end / TICK_G4_PS) as usize;
    let blk = |s: &mut Lane| {
        let b = gen4::fec_block(&(0..480u16).map(|i| ((i * 5 + 1) & 0x7FF, false)).collect::<Vec<_>>());
        let p = b.distribute(1);
        s.tx.block(&p[0]);
        s.flush();
    };
    let mut i = 0usize;
    while i < end_tick {
        let mut p = [idle, idle];
        for d in 0..2 {
            p[d].sb = Some(w[d].level(t));
            p[d].ssc = i > 400;
            let off = r.off[d].is_some_and(|o| t >= o);
            if !off && r.trained {
                if i >= lanes[d][0].w.len() {
                    blk(&mut lanes[d][0]);
                }
                p[d].lane[0] = lanes[d][0].w[i];
            }
        }
        chk.feed(t, &p[0], &p[1]);
        t += TICK_G4_PS;
        i += 1;
    }
    let _ = ssc_stream(&lanes[0]);
    chk
}

fn rids(c: &Checker) -> BTreeSet<&'static str> {
    c.rule_ids().into_iter().filter(|r| r.starts_with("U4L-R")).collect()
}

#[test]
fn a_clean_recovery_is_quiet() {
    let c = recovery(&Rec { end: 300 * US, ..Rec::default() });
    assert!(rids(&c).is_empty(), "{:?} {:?}", rids(&c), c.violations().iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}

#[test]
fn r1_the_response_comes_within_trecoveryresponse_of_the_first_elt() {
    // the first ELT_Recovery ends at 100 us + 30 UI; the response must start within 200 us of that
    let end0 = 100 * US + 30 * SB_UI_NOM;
    for (start1, bad) in [(end0 + T_RECOVERY_RESPONSE_MAX - 2 * US, false), (end0 + T_RECOVERY_RESPONSE_MAX - 500 * NS, false), (end0 + T_RECOVERY_RESPONSE_MAX + 500 * NS, true), (end0 + T_RECOVERY_RESPONSE_MAX + 2 * US, true), (end0 + T_RECOVERY_RESPONSE_MAX + 20 * US, true)] {
        // dir 1 is idle 60 us after the first ELT_Recovery ended, dir 0 60 us after the response: both inside tRecoveryTxOff
        let r = Rec { elt: [Some(100 * US), Some(start1)], off: [Some(start1 + 60 * US), Some(end0 + 60 * US)], end: start1 + 100 * US, ..Rec::default() };
        let c = recovery(&r);
        assert_eq!(rids(&c).contains("U4L-R1"), bad, "response starts {} us after the end of the first: {:?}", (start1 - end0) / US, rids(&c));
    }
}

#[test]
fn r1_the_transmitter_is_idle_within_ttxoff_of_the_partners_elt() {
    // dir 1's ELT ends at 110 us + 30 UI; dir 0 must be idle 150 us later; dir 0's own ELT ends at 100 us + 30 UI; dir 1 must be idle 150 us after that
    let e0 = 100 * US + 30 * SB_UI_NOM;
    let e1 = 110 * US + 30 * SB_UI_NOM;
    for (off0, off1, bad) in [
        (e1 + T_RECOVERY_TX_OFF_MAX - 5 * US, e0 + T_RECOVERY_TX_OFF_MAX - 5 * US, false),
        (e1 + T_RECOVERY_TX_OFF_MAX + 5 * US, e0 + T_RECOVERY_TX_OFF_MAX - 5 * US, true),
        (e1 + T_RECOVERY_TX_OFF_MAX - 5 * US, e0 + T_RECOVERY_TX_OFF_MAX + 5 * US, true),
    ] {
        let r = Rec { off: [Some(off0), Some(off1)], end: e1 + 200 * US, ..Rec::default() };
        let c = recovery(&r);
        assert_eq!(rids(&c).contains("U4L-R1"), bad, "off {} / {} us: {:?}", off0 / US, off1 / US, rids(&c));
    }
}

#[test]
fn r2_no_disconnect_when_the_link_is_not_in_cl0_after_trecoveryabort() {
    // tscale 100: tRecoveryAbort = 100 us; judged 150 us later (defined here); the link never trains again in these streams
    let abort = 10 * MS / 100;
    let e0 = 100 * US + 30 * SB_UI_NOM;
    let judged = e0 + abort + 150 * US;
    // no low on SBTX: both directions are flagged once the time has passed
    let r = Rec { end: judged + 40 * US, ..Rec::default() };
    assert!(rids(&recovery(&r)).contains("U4L-R2"));
    // before the limit: nothing; the limit is exact to half a microsecond
    let r = Rec { end: judged - 40 * US, ..Rec::default() };
    assert!(!rids(&recovery(&r)).contains("U4L-R2"));
    let r = Rec { end: judged - 500 * NS, ..Rec::default() };
    assert!(!rids(&recovery(&r)).contains("U4L-R2"));
    let r = Rec { end: judged + 500 * NS, ..Rec::default() };
    assert!(rids(&recovery(&r)).contains("U4L-R2"));
    // a Disconnect (a low of 30 us or more on SBTX) of both directions after their ELT: fine; a low of 20 us is a Symbol's worth, not a Disconnect
    for (dur, bad) in [(20 * US, true), (29 * US, true), (31 * US, false), (60 * US, false)] {
        let r = Rec { low: [Some((e0 + abort, dur)), Some((e0 + abort, dur))], end: judged + 80 * US, ..Rec::default() };
        assert_eq!(rids(&recovery(&r)).contains("U4L-R2"), bad, "low {} us", dur / US);
    }
}

#[test]
fn r3_elt_recovery_only_on_a_gen_4_link_in_cl0() {
    // a Gen 3 Link
    let r = Rec { selgen: 2, ..Rec::default() };
    assert!(rids(&recovery(&r)).contains("U4L-R3"));
    // a Gen 4 Link that has not completed training: no scrambling on the line
    let r = Rec { trained: false, ..Rec::default() };
    assert!(rids(&recovery(&r)).contains("U4L-R3"));
    // the first ELT of a recovery already running is not judged again
    assert!(!rids(&recovery(&Rec::default())).contains("U4L-R3"));
}

// ---- the CL_OFF run of an asymmetric transition, the Index runs of a Link with a Re-timer ----------------------------------------------------------------

fn check_pre(d: [&[Lane]; 2], pre: impl Fn(&mut Checker), cfgf: impl Fn(&mut CheckCfg)) -> Checker {
    let mut cfg = CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, ..CheckCfg::default() };
    cfgf(&mut cfg);
    let mut chk = Checker::new(cfg);
    pre(&mut chk);
    let quiet = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    let n = d.iter().map(|x| x.iter().map(|l| l.w.len()).max().unwrap_or(0)).max().unwrap_or(0) + 8;
    for i in 0..n {
        let mut a = quiet;
        let mut b = quiet;
        for (l, lane) in d[0].iter().enumerate() {
            a.lane[l] = *lane.w.get(i).unwrap_or(&Word::EI);
        }
        for (l, lane) in d[1].iter().enumerate() {
            b.lane[l] = *lane.w.get(i).unwrap_or(&Word::EI);
        }
        a.ssc = i > 400;
        b.ssc = i > 400;
        chk.feed(i as u64 * TICK_G4_PS, &a, &b);
    }
    chk
}

#[test]
fn h2_the_switching_lane_of_an_asymmetric_transition_is_idle_within_ttxoff_too() {
    let lim = ((T_TX_OFF_MAX_G4 + TICK_G4_PS) / TICK_G4_PS) as usize;
    for (k, bad) in [(lim - 1, false), (lim + 1, true)] {
        // lane 0 is idle at once, lane 1 (the switching lane of the transition that A started) `k` Sets late
        let a = cl_off(126, [1, 1], [0, k], 2);
        let c = check_pre([&a, &trained(2)], |c| c.asym_hook_unbond(0, 1000, 120, 2), |_| {});
        assert_eq!(ids(&c).contains("U4L-H2"), bad, "{k} Sets after the last CL_OFF of the switching lane: {:?}", ids(&c));
    }
}

#[test]
fn h1_only_the_switching_lane_of_the_initiator_answers_to_the_asymmetric_rules() {
    // the CL_OFF run of 100 on a lane of the other direction, or with no transition running, is a CLx entry error (U4L-H1), never U4L-A2
    let short = cl_off(100, [1, 1], [0, 0], 2);
    let c = check_pre([&trained(2), &short], |c| c.asym_hook_unbond(0, 1000, 120, 2), |_| {});
    assert!(ids(&c).contains("U4L-H1") && !ids(&c).contains("U4L-A2"), "other direction: {:?}", ids(&c));
    let c = check_pre([&short, &trained(2)], |_| {}, |_| {});
    assert!(ids(&c).contains("U4L-H1") && !ids(&c).contains("U4L-A2"), "no transition: {:?}", ids(&c));
    // the switching lane of the transition: the same run is U4L-A2 and not U4L-H1
    let c = check_pre([&short, &trained(2)], |c| c.asym_hook_unbond(0, 1000, 120, 2), |_| {});
    assert!(ids(&c).contains("U4L-A2"), "switching lane: {:?}", ids(&c));
    // a CLx State that differs between lanes is a CLx entry error on the lane that is no switching lane of a running transition
    let c = check_pre([&cl_off(126, [1, 2], [0, 0], 2), &trained(2)], |c| c.asym_hook_unbond(0, 1000, 120, 2), |_| {});
    assert!(ids(&c).contains("U4L-A2"), "state 2t on the switching lane: {:?}", ids(&c));
}

fn index_runs(runs: &[(u8, usize)], lanes: usize) -> Vec<Lane> {
    let mut v = trained(lanes);
    for s in v.iter_mut() {
        for &(idx, n) in runs {
            s.tx.os_sets(Ctl::ClOff(1, idx), n);
            s.flush();
        }
    }
    v
}

#[test]
fn h3_the_index_runs_of_a_link_with_one_retimer() {
    for (runs, bad) in [(vec![(0u8, 126usize), (1, 126)], false), (vec![(0, 126), (2, 126)], true), (vec![(1, 126), (0, 126)], true), (vec![(0, 126), (1, 126), (2, 126)], true)] {
        let a = index_runs(&runs, 2);
        let c = check([&a, &trained(2)], |cfg| cfg.retimers = 1);
        assert_eq!(ids(&c).contains("U4L-H3") || ids(&c).contains("U4L-H1"), bad, "{runs:?}: {:?}", ids(&c));
    }
}

#[test]
fn h3_the_index_runs_must_be_in_order_with_one_run_per_retimer() {
    // (Re-timers, runs, the Index series is wrong): every Index is at most the number of Re-timers, so only the series itself is wrong
    for (rt, runs, bad) in [
        (1u8, vec![(0u8, 126usize), (1, 126)], false),
        (1, vec![(0, 126), (0, 126)], true),
        (2, vec![(0, 126), (1, 126), (2, 126)], false),
        (2, vec![(0, 126), (2, 126), (1, 126)], true),
        (2, vec![(0, 126), (0, 126), (1, 126)], true),
        (2, vec![(0, 126), (1, 126), (1, 126)], true),
    ] {
        let a = index_runs(&runs, 2);
        let c = check([&a, &trained(2)], |cfg| cfg.retimers = rt);
        assert_eq!(ids(&c).contains("U4L-H3"), bad, "{rt} Re-timers, runs {runs:?}: {:?}", ids(&c));
        assert!(!ids(&c).contains("U4L-H1"), "{runs:?}: {:?}", ids(&c));
    }
}
