// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Picosecond-exact boundary scenarios of the LPDDR1 timing checker (the counterpart of `lpddr4/tests/exact.rs`).
//!
//! Two commands are sampled on CK rising edges, so on a fixed-grid clock a separation is a multiple of tCK and a limit that is not (or a limit one
//! picosecond off) is never exercised by `tests/chk`. Each scenario here separates the two events of a limit L by exactly L ps (the legal variant: a
//! checker limit of L + 1 ps reports it) and by L - 1 ps (the bad variant: a checker limit of L - 1 ps misses it; for the maximum limits the bad variant
//! is L + 1 ps). The n clock periods between the events are shortened or stretched by a few picoseconds each (`Harness::squeeze`) so that every period
//! stays a legal clock (at least the grade's tCK minimum, within 0.9 - 1.1 x the configured tCK: tCK, tCH and tCL stay silent) and the scenario
//! isolates its own rule. The operating clock of each scenario is pinned in `table()` (`search_clocks` regenerates it), not searched at run time. The expected limits come from the unmutated `Timings`, so a checker limit that is off by one picosecond fails a scenario.

mod common;
use common::*;
use lpddr1::{Bits, Density, Rule, Width};
use std::collections::BTreeSet;

const D4: [u32; 4] = [1, 2, 3, 4];

fn base(c: u32) -> Harness {
    Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", c, fast()), &MrSetup::default())
}

fn act(ba: u32) -> Cmd {
    Cmd::Act { ba, row: 1 }
}

fn rd(ba: u32) -> Cmd {
    Cmd::Rd { ba, col: 0, ap: false }
}

fn fin(mut h: Harness) -> Harness {
    h.nops(30);
    h.settle();
    h
}

/// Spread `dist` ps over the fewest legal periods from edge `a`; None when no legal spread exists at this clock.
fn sq(h: &mut Harness, a: u64, dist: i64) -> Option<u64> {
    let n = h.periods_for(u64::try_from(dist).ok()?)?;
    h.squeeze(a, n, dist as u64);
    Some(n)
}

type Build = fn(u32, i64) -> Option<Harness>;

struct Ex {
    /// the mutation target this scenario is for (documentation; the mutation run decides)
    limit: &'static str,
    rule: Rule,
    shadow: &'static [Rule],
    /// the offset of the bad variant from the limit: -1 for a minimum, +1 for a maximum
    neg: i64,
    /// the configured clock period the scenario runs at (ps): pinned, not searched at run time (`search_clocks` regenerates the column), so that a
    /// mutated checker cannot pick a clock at which it happens to pass
    clock: u32,
    build: Build,
}

fn tm(h: &Harness) -> lpddr1::Timings {
    h.dev.timings().clone()
}

// ---------------------------------------------------------------------------------------------------- scenarios
fn b_trcd(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).trcd;
    let a = h.next_edge;
    let n = sq(&mut h, a, l + d)?;
    h.tick(act(0));
    h.at_cycle(a + n, rd(0));
    Some(fin(h))
}

fn b_trp(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).trp;
    let a = h.tick(act(0));
    let p = a + 12;
    h.until(p);
    let n = sq(&mut h, p, l + d)?;
    h.tick(Cmd::Pre { ba: 0 });
    h.at_cycle(p + n, act(0));
    Some(fin(h))
}

fn b_tras(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).tras;
    let a = h.next_edge;
    let n = sq(&mut h, a, l + d)?;
    h.tick(act(0));
    h.at_cycle(a + n, Cmd::Pre { ba: 0 });
    Some(fin(h))
}

/// tRC = tRAS + tRP: ACTIVE, PRECHARGE exactly tRAS later, ACTIVE tRP (+ d) later. The bad variant is a tRP violation, so tRC fires with it.
fn b_trc(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let t = tm(&h);
    let a = h.next_edge;
    let n1 = sq(&mut h, a, t.tras)?;
    h.tick(act(0));
    let p = a + n1;
    h.until(p);
    let n2 = sq(&mut h, p, t.trp + d)?;
    h.tick(Cmd::Pre { ba: 0 });
    h.at_cycle(p + n2, act(0));
    Some(fin(h))
}

fn b_trrd(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).trrd;
    let a = h.next_edge;
    let n = sq(&mut h, a, l + d)?;
    h.tick(act(0));
    h.at_cycle(a + n, act(1));
    Some(fin(h))
}

fn b_twr(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).twr;
    let a = h.tick(act(0));
    let w = h.at_cycle(a + 4, Cmd::Wr { ba: 0, col: 0, ap: false });
    let o = h.wr_opts();
    h.wr_data(w, &D4, None, o);
    // tWR runs from the clock edge after the last data pair: edge w + 3
    let n = sq(&mut h, w + 3, l + d)?;
    h.at_cycle(w + 3 + n, Cmd::Pre { ba: 0 });
    Some(fin(h))
}

fn b_tdal(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let t = tm(&h);
    let a = h.tick(act(0));
    let w = a + 4;
    h.until(w);
    // the ACTIVE of the bank may follow the WRITE with auto precharge by (1 + BL/2 + tDAL clocks) x tCK
    let dist = (3 + t.tdal_clk) * c as i64;
    let n = sq(&mut h, w, dist + d)?;
    h.tick(Cmd::Wr { ba: 0, col: 0, ap: true });
    let o = h.wr_opts();
    h.wr_data(w, &D4, None, o);
    h.at_cycle(w + n, act(0));
    Some(fin(h))
}

fn b_trfc(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).trfc;
    let r = h.next_edge;
    let n = sq(&mut h, r, l + d)?;
    h.tick(Cmd::Ref);
    h.at_cycle(r + n, act(0));
    Some(fin(h))
}

fn b_trefi(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = 8 * tm(&h).trefi;
    let r = h.next_edge;
    let n = sq(&mut h, r, l + d)?;
    h.tick(Cmd::Ref);
    // the next refresh at exactly the limit is in time; one picosecond later the array contents are lost
    h.at_cycle(r + n, Cmd::Ref);
    Some(fin(h))
}

fn b_trasmax(c: u32, d: i64) -> Option<Harness> {
    // 128 Mb x16: tREFI = 15.6 us, so the refresh interval (8 x tREFI) does not bind before tRAS(max)
    let mut h = Harness::ready_with(cfg(Width::X16, Density::Mb128, "LPDDR400", c, fast()), &MrSetup::default());
    let l = tm(&h).tras_max;
    let a = h.next_edge;
    let n = sq(&mut h, a, l + d)?;
    h.tick(act(0));
    h.at_cycle(a + n, Cmd::Pre { ba: 0 });
    Some(fin(h))
}

fn b_tinit(c: u32, d: i64) -> Option<Harness> {
    let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", c, fast()));
    let l = h.dev.config().options.init_wait_ps as i64;
    // the 200 us run starts at the first rising edge with CKE high (cycle 0)
    let n = sq(&mut h, 0, l + d)?;
    h.at_cycle(n, Cmd::PreAll);
    Some(fin(h))
}

fn b_tsr(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).trfc;
    let s = h.next_edge;
    // the exit pin rises half a clock (the command setup) before edge s + n
    let setup = h.cmd_setup as i64;
    let n = sq(&mut h, s, l + d + setup)?;
    h.cke = false;
    h.tick(Cmd::Ref);
    h.until(s + n);
    h.cke = true;
    h.tick(Cmd::Nop);
    h.nops(60);
    Some(fin(h))
}

fn b_txsr(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let t = tm(&h);
    h.cke = false;
    let s = h.tick(Cmd::Ref);
    h.until(s + h.nck(t.trfc) + 2);
    let x = h.next_edge;
    let setup = h.cmd_setup as i64;
    let n = sq(&mut h, x, t.txsr + d - setup)?;
    h.cke = true;
    h.tick(Cmd::Nop);
    h.at_cycle(x + n, act(0));
    Some(fin(h))
}

fn b_txp(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let l = tm(&h).txp;
    h.cke = false;
    let p = h.tick(Cmd::Nop);
    h.until(p + 3);
    let x = h.next_edge;
    let n = sq(&mut h, x, l + d)?;
    h.cke = true;
    h.tick(Cmd::Nop);
    h.at_cycle(x + n, act(0));
    Some(fin(h))
}

fn b_tdqss_max(c: u32, d: i64) -> Option<Harness> {
    let mut h = base(c);
    let t = tm(&h);
    let a = h.tick(act(0));
    let w = h.at_cycle(a + 4, Cmd::Wr { ba: 0, col: 0, ap: false });
    let mut o = h.wr_opts();
    o.off = t.frac_ps(t.tdqss_max) - c as i64 + d;
    h.wr_data(w, &D4, None, o);
    Some(fin(h))
}

fn table() -> Vec<Ex> {
    let e = |limit, rule, shadow: &'static [Rule], neg, clock, build: Build| Ex { limit, rule, shadow, neg, clock, build };
    vec![
        e("tRCD", Rule::tRCD, &[], -1, 6900, b_trcd),
        e("tRP", Rule::tRP, &[], -1, 6900, b_trp),
        e("tRAS", Rule::tRAS, &[], -1, 5200, b_tras),
        e("tRC", Rule::tRC, &[Rule::tRP], -1, 6900, b_trc),
        e("tRRD", Rule::tRRD, &[], -1, 9100, b_trrd),
        e("tWR", Rule::tWR, &[], -1, 6900, b_twr),
        e("tDAL", Rule::tDAL, &[], -1, 5100, b_tdal),
        e("tRFC", Rule::tRFC, &[], -1, 5000, b_trfc),
        e("tREFI(max)", Rule::tREFI_max, &[], 1, 5000, b_trefi),
        e("tRAS(max)", Rule::tRAS_max, &[], 1, 5000, b_trasmax),
        e("tINIT", Rule::tINIT, &[], -1, 5000, b_tinit),
        e("tSR(min)", Rule::tSR_min, &[], -1, 5000, b_tsr),
        e("tXSR", Rule::tXSR, &[], -1, 5000, b_txsr),
        e("tXP", Rule::tXP, &[], -1, 5700, b_txp),
        e("tDQSS.max", Rule::tDQSS, &[], 1, 5000, b_tdqss_max),
    ]
}

/// Run both variants of a scenario at clock `c`: Ok when the one at the limit is silent and the other reports exactly the rule (and its shadows).
fn judge(ex: &Ex, c: u32) -> Result<(), String> {
    let want: BTreeSet<Rule> = BTreeSet::from([ex.rule]).union(&ex.shadow.iter().copied().collect()).copied().collect();
    let (Some(pos), Some(neg)) = ((ex.build)(c, 0), (ex.build)(c, ex.neg)) else {
        return Err(format!("tCK {c}: no legal spread of the clock periods exists"));
    };
    if !pos.rules().is_empty() {
        return Err(format!("tCK {c}: the variant at the limit reported:\n{}", pos.fmt_viol()));
    }
    if neg.rules() != want {
        return Err(format!("tCK {c}: the variant {:+} ps off the limit reported {:?}, want {:?}:\n{}", ex.neg, neg.rules(), want, neg.fmt_viol()));
    }
    Ok(())
}

#[test]
fn exact_limits() {
    let mut failures = Vec::new();
    let table = table();
    for ex in &table {
        if let Err(e) = judge(ex, ex.clock) {
            failures.push(format!("{} ({}): {e}", ex.limit, ex.rule.name()));
        }
    }
    assert!(failures.is_empty(), "{} exact failures:\n{}", failures.len(), failures.join("\n"));
    eprintln!("EXACT: {} limits checked to the picosecond", table.len());
}

/// Regenerates the `clock` column of `table()`: the first clock (5000..13000 ps, step 100) at which a scenario isolates its rule. Run with
/// `cargo test --release -p lpddr1 --test exact -- --ignored --nocapture search_clocks` on the unmutated checker.
#[test]
#[ignore]
fn search_clocks() {
    for ex in table() {
        match (5000..=13000u32).step_by(100).find(|&c| judge(&ex, c).is_ok()) {
            Some(c) => eprintln!("EXACT-CLOCK {} {c}", ex.limit),
            None => eprintln!("EXACT-CLOCK {} none", ex.limit),
        }
    }
}

/// The clock stop boundary tCK(max) = 100 ns (defined here): a clock period of exactly 100 ns is a slow clock, one picosecond more is a clock stop (which is
/// a violation while an operation is pending); CKE may rise up to tCK(max) after the last clock edge.
#[test]
fn exact_clock_stop_limit() {
    let run = |period: u64| {
        let mut h = base(5000);
        let r = h.tick(Cmd::Ref);
        h.periods.insert(r, period);
        h.tick(Cmd::Nop);
        h.tick(Cmd::Nop);
        fin(h)
    };
    let slow = run(100_000);
    let stop = run(100_001);
    assert_eq!(slow.rules(), BTreeSet::from([Rule::tCL]), "{}", slow.fmt_viol());
    assert_eq!(stop.rules(), BTreeSet::from([Rule::ck_stop]), "{}", stop.fmt_viol());
    // CK held high for exactly tCK(max) / one picosecond more
    let run_hi = |hi: u64| {
        let mut h = base(5000);
        h.hi = hi;
        h.tick(Cmd::Nop);
        h.hi = 2500;
        h.skip(25);
        h.tick(Cmd::Nop);
        fin(h)
    };
    let a = run_hi(100_000);
    let b = run_hi(100_001);
    assert!(!a.rules().contains(&Rule::ck_stop), "{}", a.fmt_viol());
    assert!(b.rules().contains(&Rule::ck_stop), "{}", b.fmt_viol());
    // CKE rises in power-down exactly tCK(max) / one picosecond after the last rising edge
    let run_cke = |extra: u64| {
        let mut h = base(5000);
        h.cke = false;
        let p = h.tick(Cmd::Nop);
        h.until(p + 2);
        let last = h.edge_time(h.next_edge - 1);
        h.skip(30);
        h.at(last + 100_000 + extra, |p| p.cke = Bits::known(1), false);
        h.cke = true;
        h.tick(Cmd::Nop);
        fin(h)
    };
    let ok = run_cke(0);
    let bad = run_cke(1);
    assert!(ok.rules().is_empty(), "{}", ok.fmt_viol());
    assert_eq!(bad.rules(), BTreeSet::from([Rule::CKE_clock]), "{}", bad.fmt_viol());
}

/// BURST TERMINATE is legal up to BL/2 clocks after the READ (defined here), one clock more is `BST(use)`.
#[test]
fn exact_burst_terminate_upper_limit() {
    for bad in [false, true] {
        let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() });
        let a = h.tick(act(0));
        let r = h.at_cycle(a + 3, rd(0));
        h.at_cycle(r + 4 + bad as u64, Cmd::Bst);
        let h = fin(h);
        if bad {
            assert_eq!(h.rules(), BTreeSet::from([Rule::bst_use]), "{}", h.fmt_viol());
        } else {
            assert!(h.rules().is_empty(), "{}", h.fmt_viol());
        }
    }
}

/// TQ is valid exactly tTQ after the first MODE REGISTER SET (defined here: unknown before, never high impedance): the pin is unknown one picosecond
/// before and known at tTQ.
#[test]
fn exact_ttq_validity() {
    let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
    let tmg = h.dev.timings().clone();
    h.until(h.nck(1_000_000) + 1);
    let a = h.tick(Cmd::PreAll);
    let b = h.after(a, tmg.trp);
    let c = h.at_cycle(b, Cmd::Ref);
    let d = h.after(c, tmg.trfc);
    let e = h.at_cycle(d, Cmd::Ref);
    let f = h.after(e, tmg.trfc);
    let g = h.at_cycle(f, Cmd::Mrs { ba: 0, op: MrSetup::default().mr_op() });
    h.at_cycle(g + 2, Cmd::Mrs { ba: 2, op: 0 });
    h.nops(4);
    h.settle();
    let m = h.edge_time(g) as i64;
    let pins = h.pins;
    let before = h.dev.eval((m + tmg.ttq - 1) as u64, &pins).tq;
    assert!(before.unk != 0, "TQ is valid one picosecond before tTQ");
    let at = h.dev.eval((m + tmg.ttq) as u64, &pins).tq;
    assert!(at.unk == 0 && at.val == 0, "TQ is not valid and low at tTQ");
}
