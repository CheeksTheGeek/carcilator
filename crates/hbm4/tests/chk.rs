// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM4: for every core rule a negative test one half clock (or one cycle where only rising edges can carry the command) inside the
//! limit that reports that rule (plus the listed shadows that necessarily fire with it), and a positive test exactly at the limit that
//! reports nothing. The catalogue test at the end lists every `Rule` without a case.

mod common;
use common::ctx::*;
use common::*;
use hbm4::{Owner, Rule};
use std::collections::BTreeSet;

#[path = "chk/pd.rs"]
mod pd;
#[path = "chk/ref.rs"]
mod refr;
#[path = "chk/pin.rs"]
mod pin;

pub type Case = (Rule, &'static [Rule], fn(&mut Ctx, bool));
pub type Unreachable = (Rule, fn(&mut Ctx, bool));

fn tras_ok(c: &Ctx, act_at: u64) -> u64 {
    act_at + c.t.tras
}

// ------------------------------------------------------------------ bank / command spacing
fn c_trcdrd(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let t = 2 + c.t.trcdrd - 2 * bad as u64;
    c.rd(t, 0, 3, false);
    c.finish(t + 80);
}
fn c_trcdwr(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let t = 2 + c.t.trcdwr - 2 * bad as u64;
    c.wr(t, 0, 3, false);
    c.finish(t + 80);
}
fn c_tras(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    c.prepb(2 + c.t.tras - bad as u64, 0, 3);
    c.finish(2 + c.t.tras + 80);
}
fn c_trtp(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let r = even(tras_ok(c, 2));
    c.rd(r, 0, 3, false);
    c.prepb(r + c.t.trtp - bad as u64, 0, 3);
    c.finish(r + 100);
}
fn c_twr(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let w = even(tras_ok(c, 2));
    c.wr(w, 0, 3, false);
    c.prepb(w + 2 * (WL + 2) + c.t.twr - bad as u64, 0, 3);
    c.finish(w + 160);
}
fn c_trp(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let p = even(tras_ok(c, 2)).max(2 + c.t.trc - even(c.t.trp));
    c.prepb(p, 0, 3);
    c.act(p + even(c.t.trp) - 2 * bad as u64, 0, 3);
    c.finish(p + 160);
}
fn c_trc(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let p = tras_ok(c, 2);
    c.prepb(p, 0, 3);
    c.act(2 + c.t.trc - 2 * bad as u64, 0, 3);
    c.finish(p + 200);
}
fn c_trrdl(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrdl - 2 * bad as u64, 0, 1);
    c.finish(150);
}
fn c_trrds(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds - 2 * bad as u64, 0, 8);
    c.finish(150);
}
fn c_tfaw(c: &mut Ctx, bad: bool) {
    let x = c.t.trrds;
    for (i, bk) in [0u64, 8, 16, 24].iter().enumerate() {
        c.act(2 + i as u64 * x, 0, *bk);
    }
    c.act(2 + c.t.tfaw - 2 * bad as u64, 0, 1);
    c.finish(250);
}
fn c_tppd(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrdl, 0, 8);
    let p = even(2 + c.t.trrdl + c.t.tras);
    c.prepb(p, 0, 0);
    c.prepb(p + c.t.tppd - bad as u64, 0, 8);
    c.finish(p + 100);
}
fn c_tccdl(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrdl, 0, 1);
    let r = even(2 + c.t.trrdl + c.t.trcdrd);
    c.rd(r, 0, 0, false);
    c.rd(r + c.t.tccdl - 2 * bad as u64, 0, 1, false);
    c.finish(r + 150);
}
fn c_tccds(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds, 0, 8);
    let r = even(2 + c.t.trrds + c.t.trcdrd);
    c.rd(r, 0, 0, false);
    c.rd(r + c.t.tccds - 2 * bad as u64, 0, 8, false);
    c.finish(r + 150);
}
fn c_tccdr(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds, 0, 16);
    let r = even(2 + c.t.trrds + c.t.trcdrd);
    c.rd(r, 0, 0, false);
    c.rd(r + c.t.tccdr - 2 * bad as u64, 0, 16, false);
    c.finish(r + 150);
}
fn c_twtrl(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrdl, 0, 1);
    let w = even(2 + c.t.trrdl + c.t.trcdrd);
    c.wr(w, 0, 0, false);
    c.rd(w + 2 * (WL + 2) + c.t.twtrl - 2 * bad as u64, 0, 1, false);
    c.finish(w + 250);
}
fn c_twtrs(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds, 0, 8);
    let w = even(2 + c.t.trrds + c.t.trcdrd);
    c.wr(w, 0, 0, false);
    c.rd(w + 2 * (WL + 2) + c.t.twtrs - 2 * bad as u64, 0, 8, false);
    c.finish(w + 250);
}
fn c_trtw(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 0);
    c.act(2 + c.t.trrds, 0, 8);
    let r = even(2 + c.t.trrds + c.t.trcdrd);
    c.rd(r, 0, 0, false);
    // Table 108 note 18: (RL + BL/4 - WL + 0.5) tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min), rounded up to a cycle
    let tck = c.t.tck_fs;
    let need = (RL + 2 - WL) * tck + tck / 2 + 2_500_000 - 100_000;
    let n = 2 * need.div_ceil(tck);
    c.wr(r + n - 2 * bad as u64, 0, 8, false);
    c.finish(r + n + 150);
}
fn c_tdal(c: &mut Ctx, bad: bool) {
    c.act(2, 0, 3);
    let w = even(tras_ok(c, 2));
    c.wr(w, 0, 3, true);
    let wr = ru(c.t.twr_fs, c.t.tck_fs);
    let ras = ru(c.t.tras_fs, c.t.tck_fs);
    let pre = even((w + 2 * (WL + 2 + wr)).max(2 + 2 * ras));
    c.act(pre + even(c.t.trp) - 2 * bad as u64, 0, 3);
    c.finish(pre + 200);
}
fn c_trfcab(c: &mut Ctx, bad: bool) {
    c.refab(2, 0);
    c.act(2 + c.t.trfcab - 2 * bad as u64, 0, 3);
    c.finish(2 + c.t.trfcab + 100);
}
fn c_trfcpb(c: &mut Ctx, bad: bool) {
    c.refpb(2, 0, 3);
    c.act(2 + c.t.trfcpb - 2 * bad as u64, 0, 3);
    c.finish(2 + c.t.trfcpb + 100);
}
fn c_trrefd(c: &mut Ctx, bad: bool) {
    c.refpb(2, 0, 0);
    c.refpb(2 + c.t.trrefd - 2 * bad as u64, 0, 8);
    c.finish(2 + c.t.trrefd + 100);
}

fn cases() -> Vec<Case> {
    let mut v = base_cases();
    v.extend(pd::cases());
    v.extend(refr::cases());
    v.extend(refr::extra());
    v.extend(pin::cases());
    v
}

fn base_cases() -> Vec<Case> {
    vec![
        (Rule::tRCDRD, &[], c_trcdrd),
        (Rule::tRCDWR, &[], c_trcdwr),
        (Rule::tRAS, &[], c_tras),
        (Rule::tRTP, &[], c_trtp),
        (Rule::tWR, &[], c_twr),
        (Rule::tRP, &[Rule::tRC], c_trp),
        (Rule::tRC, &[], c_trc),
        (Rule::tRRDL, &[], c_trrdl),
        (Rule::tRRDS, &[], c_trrds),
        (Rule::tFAW, &[], c_tfaw),
        (Rule::tPPD, &[], c_tppd),
        (Rule::tCCDL, &[], c_tccdl),
        (Rule::tCCDS, &[], c_tccds),
        (Rule::tCCDR, &[], c_tccdr),
        (Rule::tWTRL, &[], c_twtrl),
        (Rule::tWTRS, &[], c_twtrs),
        (Rule::tRTW, &[], c_trtw),
        (Rule::tDAL, &[], c_tdal),
        (Rule::tRFCab, &[], c_trfcab),
        (Rule::tRFCpb, &[], c_trfcpb),
        (Rule::tRREFD, &[], c_trrefd),
    ]
}

fn run(cs: &[Case]) -> (Vec<String>, BTreeSet<Rule>) {
    run_with(cs, false, &[])
}

/// `sweep`: a shadow rule listed for a case MAY fire (at another rate it need not); `skip`: rules whose at-limit case is built on the 6.4 Gbps
/// half-clock lattice and whose picosecond limit `tests/exact.rs` pins instead.
fn run_with(cs: &[Case], sweep: bool, skip: &[Rule]) -> (Vec<String>, BTreeSet<Rule>) {
    let mut fails = vec![];
    let mut covered = BTreeSet::new();
    for (rule, shadows, f) in cs {
        if skip.contains(rule) {
            continue;
        }
        let mut good = ctx();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut good, false)));
        let mut bad = ctx();
        let ran_bad = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut bad, true)));
        if ran.is_err() || ran_bad.is_err() {
            fails.push(format!("{}: the scenario cannot be built at this rate (a limit is not on the lattice it assumes)", rule.name()));
            continue;
        }
        let g: Vec<String> = good.violations();
        if !g.is_empty() {
            fails.push(format!("{}: at-limit run reported {:?}", rule.name(), g));
        }
        let names: BTreeSet<Rule> = bad.h.viol.iter().map(|v| v.rule).collect();
        if !names.contains(rule) {
            fails.push(format!("{}: negative run did not report it; got {:?}", rule.name(), bad.violations()));
        }
        let mut want: BTreeSet<Rule> = shadows.iter().copied().collect();
        want.insert(*rule);
        let ok = if sweep { names.is_subset(&want) } else { names == want };
        if !ok {
            fails.push(format!("{}: negative run reported {:?}, expected exactly {:?}: {:?}", rule.name(), names.iter().map(|r| r.name()).collect::<Vec<_>>(), want.iter().map(|r| r.name()).collect::<Vec<_>>(), bad.violations()));
        }
        covered.insert(*rule);
    }
    (fails, covered)
}

#[test]
fn rule_cases() {
    let (fails, _) = run(&cases());
    assert!(fails.is_empty(), "\n{}", fails.join("\n"));
}

/// The same cases at the other data rates: limits whose parity or rounding differs with the clock (odd tRP / tWR / tRTP, tRTW rounding) are
/// tested where they differ, not only at 6.4 Gbps.
#[test]
fn rule_cases_at_other_rates() {
    let mut all = vec![];
    for rate in [4800u32, 5200, 5600, 6000, 6800, 7200, 7600, 8000] {
        RATE.with(|r| r.set(Some(rate)));
        let (fails, _) = run_with(&cases(), true, &[Rule::tINIT3, Rule::tINIT5, Rule::tPD_max, Rule::tREFI_post]);
        all.extend(fails.into_iter().map(|f| format!("{rate}: {f}")));
    }
    RATE.with(|r| r.set(None));
    assert!(all.is_empty(), "\n{}", all.join("\n"));
}

#[test]
fn unreachable_limits_are_silent_at_the_earliest_legal_position() {
    for (rule, f) in pd::unreachable().into_iter().chain(refr::unreachable()) {
        let mut c = ctx();
        f(&mut c, false);
        assert!(c.violations().is_empty(), "{}: {:?}", rule.name(), c.violations());
    }
}

#[test]
fn catalogue() {
    let have: BTreeSet<Rule> = cases().iter().map(|c| c.0).chain(pd::unreachable().iter().map(|c| c.0)).chain(refr::unreachable().iter().map(|c| c.0)).collect();
    // the IEEE 1500 port rules are run at the picosecond in chk_port.rs (`chk!(Rule::X, ...)`: one picosecond inside the limit and at the limit)
    let port = concat!(include_str!("chk_port.rs"), include_str!("chk_lb.rs"));
    let in_port = |r: &Rule| port.lines().any(|l| l.starts_with("chk!(") && l.contains(&format!("Rule::{r:?},")));
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| r.owner() == Owner::Core && !have.contains(r) && !in_port(r)).map(|r| r.name()).collect();
    assert!(missing.is_empty(), "rules without a case ({}): {:?}", missing.len(), missing);
}
