// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! At-limit tests of the scheduler: for every limit the controller schedules against, the smallest gap between the two commands it relates, taken over the
//! issued command trace of busy random traffic, must be EXACTLY the limit (never smaller: the device checker; never larger: the controller issues a command
//! the memory clock its limit allows, not one clock later). Limits are JESD79-5 Tables 20 (timing) and 4.13 (refresh); each value is the nCK count of the
//! device's own table (`ddr5::Timings`, through `Params`, cross-checked below against the device's `nck`).
//!
//! The trace is the one `Ddr5Mc::trace` records: (memory clock, `Cmd` text).

mod common;
use std::collections::BTreeMap;

use common::*;
use ddr5::{Config, Width};
use ddr5_mc::{Params, RefreshMode};

#[derive(Clone, Copy, Debug, PartialEq)]
enum K {
    Act,
    Rd,
    Wr,
    Pre,
    PreAb,
    PreSb(u8),
    RefAb,
    RefSb(u8),
    RfmAb,
    RfmSb(u8),
}

#[derive(Clone, Copy, Debug)]
struct Ev {
    m: i64,
    k: K,
    bi: usize,
}

fn open_now(open: &[bool], b: usize) -> bool {
    open[b]
}

fn num(s: &str) -> usize {
    s.trim_start_matches(|c: char| !c.is_ascii_digit()).split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
}

fn parse(t: &[(i64, String)]) -> Vec<Ev> {
    t.iter()
        .map(|(m, s)| {
            let (k, bi) = if s.starts_with("Act(") {
                (K::Act, num(s))
            } else if s.starts_with("Col(") {
                (if s.ends_with("WR") { K::Wr } else { K::Rd }, num(s))
            } else if s.starts_with("PreAb") {
                (K::PreAb, 0)
            } else if s.starts_with("PreSb(") {
                (K::PreSb(num(s) as u8), 0)
            } else if s.starts_with("Pre(") {
                (K::Pre, num(s))
            } else if s.starts_with("RefAb") {
                (K::RefAb, 0)
            } else if s.starts_with("RefSb(") {
                (K::RefSb(num(s) as u8), 0)
            } else if s.starts_with("RfmAb") {
                (K::RfmAb, 0)
            } else if s.starts_with("RfmSb(") {
                (K::RfmSb(num(s) as u8), 0)
            } else {
                panic!("unknown trace entry {s}")
            };
            Ev { m: *m, k, bi }
        })
        .collect()
}

/// Smallest observed gap per constraint name.
type Mins = BTreeMap<&'static str, i64>;

fn upd(mins: &mut Mins, name: &'static str, gap: i64) {
    let e = mins.entry(name).or_insert(i64::MAX);
    *e = (*e).min(gap);
}

/// Walk one trace and record the gap of every command pair the controller's limits relate.
fn gaps(ev: &[Ev], p: &Params, mins: &mut Mins) {
    let bpg = p.banks_per_group as usize;
    let nb = (p.bank_groups * p.banks_per_group) as usize;
    let bg = |bi: usize| bi / bpg;
    let ba = |bi: usize| bi % bpg;
    let (mut t_act, mut t_close, mut t_rd, mut t_wrend) = (vec![i64::MIN / 4; nb], vec![i64::MIN / 4; nb], vec![i64::MIN / 4; nb], vec![i64::MIN / 4; nb]);
    let mut open = vec![false; nb];
    let mut after_act = vec![false; nb];
    let (mut acts, mut cols): (Vec<(i64, usize)>, Vec<(i64, K, usize)>) = (Vec::new(), Vec::new());
    let (mut t_refab, mut t_refsb_any) = (i64::MIN / 4, i64::MIN / 4);
    let mut t_refsb = vec![i64::MIN / 4; bpg];
    let mut t_anyclose = i64::MIN / 4;
    for e in ev {
        let m = e.m;
        match e.k {
            K::Act => {
                let b = e.bi;
                upd(mins, "tRP", m - t_close[b]);
                if m - t_refab < i64::MAX / 8 {
                    upd(mins, "tRFC", m - t_refab);
                }
                upd(mins, "tRFCsb", m - t_refsb[ba(b)]);
                upd(mins, "tREFSBRD(act)", m - t_refsb_any);
                for &(ta, ab) in acts.iter().rev().take(40) {
                    if bg(ab) == bg(b) {
                        upd(mins, "tRRD_L", m - ta);
                    } else {
                        upd(mins, "tRRD_S", m - ta);
                    }
                }
                if acts.len() >= 4 {
                    upd(mins, "tFAW", m - acts[acts.len() - 4].0);
                }
                acts.push((m, b));
                t_act[b] = m;
                open[b] = true;
                after_act[b] = true;
            }
            K::Rd | K::Wr => {
                let b = e.bi;
                if after_act[b] {
                    upd(mins, "tRCD", m - t_act[b]);
                    after_act[b] = false;
                }
                for &(tc, kc, bc) in cols.iter().rev().take(40) {
                    let same = bg(bc) == bg(b);
                    match (kc, e.k) {
                        (K::Rd, K::Rd) => upd(mins, if same { "tCCD_L" } else { "tCCD_S(rd)" }, m - tc),
                        (K::Wr, K::Wr) => upd(mins, if same { "tCCD_L_WR" } else { "tCCD_S(wr)" }, m - tc),
                        (K::Rd, K::Wr) => upd(mins, "tRTW", m - tc),
                        (K::Wr, K::Rd) => upd(mins, if same { "tWTR_L" } else { "tWTR_S" }, m - (tc + p.wl + 8)),
                        _ => unreachable!(),
                    }
                }
                cols.push((m, e.k, b));
                if e.k == K::Rd {
                    t_rd[b] = m;
                } else {
                    t_wrend[b] = m + p.wl + 8;
                }
            }
            K::Pre | K::PreAb | K::PreSb(_) => {
                let banks: Vec<usize> = match e.k {
                    K::Pre => vec![e.bi],
                    K::PreAb => (0..nb).collect(),
                    K::PreSb(x) => (0..nb).filter(|&i| ba(i) == x as usize).collect(),
                    _ => unreachable!(),
                };
                let closing: Vec<usize> = banks.into_iter().filter(|&b| open_now(&open, b)).collect();
                let kind = match e.k {
                    K::Pre => 0,
                    K::PreAb => 1,
                    _ => 2,
                };
                for b in closing {
                    let nm = |a: &'static str, c: &'static str, d: &'static str| [a, c, d][kind];
                    upd(mins, "tRAS", m - t_act[b]);
                    upd(mins, "tRTP", m - t_rd[b]);
                    upd(mins, "tWR", m - t_wrend[b]);
                    upd(mins, nm("tRAS(pre)", "tRAS(preab)", "tRAS(presb)"), m - t_act[b]);
                    upd(mins, nm("tRTP(pre)", "tRTP(preab)", "tRTP(presb)"), m - t_rd[b]);
                    upd(mins, nm("tWR(pre)", "tWR(preab)", "tWR(presb)"), m - t_wrend[b]);
                    open[b] = false;
                    t_close[b] = m;
                }
                t_anyclose = m;
            }
            K::RefAb | K::RfmAb => {
                upd(mins, "tRP(refab)", m - t_anyclose.max(*t_close.iter().max().unwrap()));
                if e.k == K::RefAb {
                    t_refab = m;
                }
            }
            K::RefSb(x) | K::RfmSb(x) => {
                let x = x as usize;
                let last_close = (0..nb).filter(|&i| ba(i) == x).map(|i| t_close[i]).max().unwrap();
                upd(mins, "tRP(refsb)", m - last_close);
                if matches!(e.k, K::RefSb(_)) {
                    upd(mins, "tRFCsb(ref)", m - t_refsb[x]);
                    upd(mins, "tREFSBRD", m - t_refsb_any);
                }
                t_refsb[x] = m;
                t_refsb_any = m;
            }
        }
    }
}

fn collect(spec: &Spec, seeds: impl Iterator<Item = u64>, ops: usize, tweak: impl Fn(&mut Traffic), mins: &mut Mins) -> Params {
    let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
    let mut params = None;
    for seed in seeds {
        let mut rig = Rig::new(spec);
        rig.mc.trace = Some(Vec::new());
        let mut tr = Traffic::new(seed, spec.width, &cfg);
        tweak(&mut tr);
        run_traffic(&mut rig, &mut tr, ops, 6_000_000);
        assert!(rig.device_rules().is_empty() && rig.dfi_rules().is_empty(), "the run must be clean: {:?} {:?}", rig.device_rules(), rig.dfi_rules());
        let t = rig.mc.trace.take().unwrap();
        params = Some(rig.mc.p.clone());
        gaps(&parse(&t), params.as_ref().unwrap(), mins);
    }
    params.unwrap()
}

fn mixed(t: &mut Traffic) {
    t.write_pct = 45;
    t.rows = 3;
    t.cols = 4;
}

fn expect(mins: &Mins, name: &str, limit: i64) {
    let got = mins.get(name).copied().unwrap_or(i64::MAX);
    assert_eq!(got, limit, "{name}: smallest observed gap {got} (i64::MAX = never observed), the limit is {limit}");
}

#[test]
fn every_all_bank_limit_is_met_exactly_and_never_exceeded_by_the_trace_minimum() {
    let spec = Spec::default();
    let mut mins = Mins::new();
    let mut p = collect(&spec, (0..24).map(|s| 0x5eed ^ s), 3000, mixed, &mut mins);
    // the same-bank-group write-to-read window only binds when a read follows a write of its own bank group
    p = collect(&spec, (0..6).map(|s| 0x77 + s), 3000, |t| { mixed(t); t.only_bg = Some(0); }, &mut mins);
    expect(&mins, "tRCD", p.trcd);
    expect(&mins, "tRAS", p.tras);
    expect(&mins, "tRP", p.trp);
    expect(&mins, "tRRD_S", p.trrd_s);
    expect(&mins, "tRRD_L", p.trrd_l);
    expect(&mins, "tCCD_L", p.tccd_l);
    expect(&mins, "tCCD_L_WR", p.tccd_l_wr);
    expect(&mins, "tCCD_S(rd)", p.tccd_s);
    expect(&mins, "tCCD_S(wr)", p.tccd_s);
    expect(&mins, "tRTW", p.trtw());
    expect(&mins, "tWTR_S", p.twtr_s);
    expect(&mins, "tWTR_L", p.twtr_l);
    expect(&mins, "tRTP", p.nrtp);
    expect(&mins, "tWR", p.nwr);
    // the commands that close several banks are exact as well: a PREab one clock late would show here
    expect(&mins, "tRAS(preab)", p.tras);
    expect(&mins, "tWR(preab)", p.nwr);
    expect(&mins, "tRFC", p.trfc1);
    expect(&mins, "tRP(refab)", p.trp);
}

#[test]
fn every_same_bank_refresh_limit_is_met_exactly() {
    let spec = Spec { refresh: RefreshMode::SameBank, ..Spec::default() };
    let mut mins = Mins::new();
    let p = collect(&spec, (0..24).map(|s| 0x5eed ^ s), 3000, mixed, &mut mins);
    expect(&mins, "tRFCsb", p.trfcsb);
    expect(&mins, "tREFSBRD", p.trefsbrd);
    expect(&mins, "tRP(refsb)", p.trp);
    expect(&mins, "tRAS(presb)", p.tras);
    expect(&mins, "tRTP(presb)", p.nrtp);
    expect(&mins, "tWR(presb)", p.nwr);
}

/// The fault knob is exactly one nCK: with `Short(l)` the smallest gap of the limit's own pair is the limit minus one, and the run reports its rule.
#[test]
fn a_short_fault_is_exactly_one_nck_short() {
    use ddr5_mc::{Fault, Lim};
    for (l, name, pick) in [
        (Lim::Trcd, "tRCD", (|p: &Params| p.trcd) as fn(&Params) -> i64),
        (Lim::Trp, "tRP", |p| p.trp),
        (Lim::Tras, "tRAS", |p| p.tras),
        (Lim::TrrdS, "tRRD_S", |p| p.trrd_s),
        (Lim::TrrdL, "tRRD_L", |p| p.trrd_l),
        (Lim::TccdL, "tCCD_L", |p| p.tccd_l),
        (Lim::TccdLWr, "tCCD_L_WR", |p| p.tccd_l_wr),
        (Lim::Trtw, "tRTW", |p| p.trtw()),
        (Lim::Trtp, "tRTP", |p| p.nrtp),
        (Lim::Twr, "tWR", |p| p.nwr),
    ] {
        let spec = Spec { fault: Fault::Short(l), ..Spec::default() };
        let cfg = Config::new(spec.width, spec.density, spec.grade, spec.bin).unwrap();
        let mut rig = Rig::new(&spec);
        rig.mc.trace = Some(Vec::new());
        let mut tr = Traffic::new(0x5eed ^ l as u64, spec.width, &cfg);
        mixed(&mut tr);
        run_traffic(&mut rig, &mut tr, 3000, 6_000_000);
        let p = rig.mc.p.clone();
        let mut mins = Mins::new();
        gaps(&parse(&rig.mc.trace.take().unwrap()), &p, &mut mins);
        expect(&mins, name, pick(&p) - 1);
    }
}

/// `RefSkip` stops refreshing after `after` of them, `RefBurst` follows the `at`-th refresh with `extra` back to back (counted on an idle controller, where every
/// tick is served at once).
#[test]
fn refresh_fault_knobs_count_exactly() {
    use ddr5_mc::Fault;
    for (fault, want) in [(Fault::None, 6u32), (Fault::RefSkip { after: 3 }, 3), (Fault::RefBurst { at: 2, extra: 5 }, 11), (Fault::RefBurst { at: 4, extra: 2 }, 8)] {
        let spec = Spec { fault, ..Spec::default() };
        let mut rig = Rig::new(&spec);
        while rig.init_done_at.is_none() {
            rig.step();
        }
        // six ticks served, the seventh not yet due
        for _ in 0..(6 * rig.mc.p.trefi1 / 2 + 1000) {
            rig.step();
        }
        assert_eq!(rig.mc.refreshes_issued(), want, "{fault:?}");
        assert_eq!(rig.mc.stats.refabs as u32, want, "{fault:?}");
    }
}

#[test]
fn tfaw_is_met_exactly_on_a_2k_page_device() {
    let spec = Spec { width: Width::X16, ..Spec::default() };
    let mut mins = Mins::new();
    let p = collect(&spec, (0..12).map(|s| 0xfa + s), 3000, mixed, &mut mins);
    assert!(p.tfaw > 4 * p.trrd_s, "x16: tFAW binds");
    expect(&mins, "tFAW", p.tfaw);
}

#[test]
fn the_params_are_the_device_tables_nck_counts() {
    // `Params` resolves every limit from `ddr5::Timings`; the device's own `nck` (what its checker enforces) must be the same number for every one of them
    for (w, g, b) in [(Width::X8, 4800, 'B'), (Width::X16, 5600, 'B'), (Width::X4, 3200, 'A'), (Width::X8, 6400, 'C')] {
        let cfg = Config::new(w, 16, g, b).unwrap();
        let rig = Rig::new(&Spec { width: w, grade: g, bin: b, ..Spec::default() });
        let p = Params::new(cfg, &rig.phy.link());
        let n = |s: &str| rig.phy.bench.dev.nck(s);
        let kb = if cfg.geometry().page_kb == 1 { "1K" } else { "2K" };
        assert_eq!((p.trcd, p.trp, p.tras), (n("tRCD"), n("tRP"), n("tRAS")), "{w:?} {g}{b}");
        assert_eq!((p.trrd_s, p.trrd_l, p.tfaw), (n(&format!("tRRD_S({kb})")), n(&format!("tRRD_L({kb})")), n(&format!("tFAW_{kb}"))), "{w:?} {g}{b}");
        assert_eq!((p.tccd_s, p.tccd_l), (n("tCCD_S"), n("tCCD_L")), "{w:?} {g}{b}");
        assert_eq!(p.tccd_l_wr, if w == Width::X4 { n("tCCD_L_WR") } else { n("tCCD_L_WR2") }, "{w:?} {g}{b}");
        assert_eq!((p.twtr_s, p.twtr_l), (n("tWTR_S"), n("tWTR_L")), "{w:?} {g}{b}");
        assert_eq!((p.nwr, p.nrtp), (n("tWR"), n("tRTP")), "{w:?} {g}{b}");
        assert_eq!((p.trfc1, p.trfc2, p.trfcsb, p.trefsbrd), (n("tRFC1"), n("tRFC2"), n("tRFCsb"), n("tREFSBRD")), "{w:?} {g}{b}");
        assert_eq!(p.trc, n("tRC"), "{w:?} {g}{b}");
        assert_eq!((p.rl, p.wl), (rig.phy.rl(), rig.phy.wl()), "{w:?} {g}{b}");
    }
}
