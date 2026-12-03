// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-DDR1: for every core rule a negative test one nCK (or one ps) inside the limit that reports exactly that rule (plus the rules that
//! necessarily fire with it, listed per case), and a positive test at the limit that reports nothing. `chk_covers_every_core_rule` is the
//! catalogue gate: every `Owner::Core` rule of the registry has a case. Rules whose limit is one clock cannot be violated (the earlier edge is the
//! command itself): `POSITIVE_ONLY`.
mod common;
use common::*;
use ddr1::{Density, Owner, Rule, Width};
use std::collections::BTreeSet;

type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

const BIN: &str = "DDR400B";
const TCK: u32 = 7500;
/// Rules whose limit is 1 nCK: only the at-limit positive test exists.
const POSITIVE_ONLY: &[Rule] = &[Rule::tXP];

fn d() -> MrSetup {
    MrSetup { cl_x2: 6, ..MrSetup::default() }
}
fn ready(s: &MrSetup) -> Harness {
    Harness::ready(s, Width::X8, Density::Gb1, BIN, TCK)
}
fn nck(h: &Harness, n: &str) -> u64 {
    h.nck(n)
}
fn gap(from: u64, limit: u64, bad: bool) -> u64 {
    from + limit - bad as u64
}
fn act(h: &mut Harness, ba: u32) -> u64 {
    let c = h.next_cycle() + 1;
    h.at_cycle(c, Cmd::Act { ba, row: 3 })
}
fn rd(ba: u32) -> Cmd {
    Cmd::Rd { ba, col: 0, ap: false }
}
fn opts() -> WriteOpts {
    WriteOpts::new(TCK as i64)
}
fn data4() -> Vec<u32> {
    vec![0x10, 0x20, 0x30, 0x40]
}
fn tms(h: &Harness, n: &str) -> i64 {
    h.dev.timings().t(n).ps
}
fn sre(h: &mut Harness, cycle: u64) {
    h.cmd_cke(cycle, false, Cmd::Ref);
}
fn cke_up(h: &mut Harness, cycle: u64) {
    h.cmd_cke(cycle, true, Cmd::Nop);
}
fn pde(h: &mut Harness, cycle: u64) {
    h.cmd_cke(cycle, false, Cmd::Nop);
}
fn refresh_n(h: &mut Harness, n: u32) {
    let nrfc = nck(h, "tRFC");
    for _ in 0..n {
        let c = h.next_cycle() + 1;
        h.at_cycle(c, Cmd::Ref);
        h.until(c + nrfc);
    }
}
/// The cycle the read burst of a READ at `r` ends (whole clocks): (2 r + CL x 2 + BL) / 2 rounded up.
fn rd_end(h: &Harness, r: u64, bl: u64) -> u64 {
    (2 * r + h.dev.latency().cl_x2 as u64 + bl).div_ceil(2)
}

fn wr_case(o: WriteOpts) -> Harness {
    let mut h = ready(&d());
    let a = act(&mut h, 0);
    let w = a + nck(&h, "tRCD");
    h.write(w, 0, 8, false, &data4(), &o);
    h.des(12);
    h
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // ------------------------------------------------------------ bank timing
    case!(Rule::tRCD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRCD");
        h.at_cycle(gap(a, t, bad), rd(0));
        h.des(20);
        h
    });
    case!(Rule::tRAP, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRAP");
        h.at_cycle(gap(a, t, bad), Cmd::Rd { ba: 0, col: 0, ap: true });
        h.des(20);
        h
    });
    case!(Rule::tRP, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let p = h.at_cycle(a + nck(&h, "tRAS") + 3, Cmd::Pre { ba: 0 });
        let t = nck(&h, "tRP");
        h.at_cycle(gap(p, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRAS, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        h.at_cycle(gap(a, nck(&h, "tRAS"), bad), Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    // nRC = nRAS + nRP in every bin: tRC cannot be violated without tRP
    case!(Rule::tRC, &[Rule::tRP], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        h.at_cycle(a + nck(&h, "tRAS"), Cmd::Pre { ba: 0 });
        let t = nck(&h, "tRC");
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 0, row: 2 });
        h.des(4);
        h
    });
    case!(Rule::tRAS_max, &[], |bad| {
        let mut h = ready(&d());
        refresh_n(&mut h, 1);
        let max = h.dev.timings().tmax("tRAS(max)").unwrap().nck as u64;
        let a = act(&mut h, 0);
        h.at_cycle(a + max + bad as u64, Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tRRD, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let t = nck(&h, "tRRD");
        h.at_cycle(gap(a, t, bad), Cmd::Act { ba: 1, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tWTR, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 0, false, &data4(), &opts());
        let g = 1 + 2 + nck(&h, "tWTR");
        h.at_cycle(gap(w, g, bad), rd(0));
        h.des(20);
        h
    });
    // a WRITE inside the read burst: the controller drives DQS while the device does (the preamble check sees DQS go low late)
    case!(Rule::tRTW, &[Rule::tWPRES, Rule::tWPRE], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
        let end = rd_end(&h, r, 4);
        h.write(gap(end, 0, bad), 0, 0, false, &data4(), &opts());
        h.des(12);
        h
    });
    case!(Rule::tWR, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 0, false, &data4(), &opts());
        let end = w + 1 + 2;
        h.at_cycle(gap(end, nck(&h, "tWR"), bad), Cmd::Pre { ba: 0 });
        h.des(4);
        h
    });
    case!(Rule::tDAL, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 0, true, &data4(), &opts());
        let tdal = h.dev.timings().eval("tDAL").nck as u64;
        h.at_cycle(gap(w + 1 + 2, tdal, bad), Cmd::Act { ba: 0, row: 4 });
        h.des(4);
        h
    });
    case!(Rule::bst_usage, &[], |bad| {
        let mut h = ready(&MrSetup { bl: 8, ..d() });
        let a = act(&mut h, 0);
        if bad {
            h.at_cycle(a + 4, Cmd::Bst);
        } else {
            let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
            h.at_cycle(r + 1, Cmd::Bst);
        }
        h.des(20);
        h
    });
    // ------------------------------------------------------------ mode registers
    case!(Rule::tMRD, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: d().emr(false) });
        h.at_cycle(gap(m, nck(&h, "tMRD"), bad), Cmd::Mrs { sel: 1, op: d().emr(false) });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ refresh
    case!(Rule::tRFC, &[], |bad| {
        let mut h = ready(&d());
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        h.at_cycle(gap(r, nck(&h, "tRFC"), bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tREFI_postpone, &[], |bad| {
        let mut h = ready(&d());
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        let lim = (9 * h.dev.timings().trefi_ps / h.tck as i64) as u64;
        h.at_cycle(r + lim + bad as u64, Cmd::Ref);
        h.des(2);
        h
    });
    case!(Rule::tXSNR, &[], |bad| {
        let mut h = ready(&d());
        let s = h.next_cycle() + 2;
        sre(&mut h, s);
        let x = s + 6;
        cke_up(&mut h, x);
        h.at_cycle(gap(x, nck(&h, "tXSNR"), bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tXSRD, &[], |bad| {
        let mut h = ready(&d());
        let s = h.next_cycle() + 2;
        sre(&mut h, s);
        let x = s + 6;
        cke_up(&mut h, x);
        h.at_cycle(x + nck(&h, "tXSNR"), Cmd::Act { ba: 0, row: 1 });
        h.at_cycle(gap(x, nck(&h, "tXSRD"), bad), rd(0));
        h.des(20);
        h
    });
    // ------------------------------------------------------------ power down
    case!(Rule::tXP, &[], |_bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 2;
        pde(&mut h, e);
        let p = e + 4;
        cke_up(&mut h, p);
        assert_eq!(nck(&h, "tXP"), 1, "tXP is one clock: the command is at the earliest the next edge");
        h.at_cycle(p + 1, Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::tPD_max, &[], |bad| {
        let mut h = ready(&d());
        let r = h.next_cycle() + 1;
        h.at_cycle(r, Cmd::Ref);
        let n0 = nck(&h, "tRFC");
        pde(&mut h, r + n0 + 2);
        let lim = (9 * h.dev.timings().trefi_ps / h.tck as i64) as u64;
        cke_up(&mut h, r + lim + bad as u64);
        let c = h.cmd_cycle;
        h.until(c);
        h
    });
    case!(Rule::pd_busy, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let r = h.at_cycle(a + nck(&h, "tRCD"), rd(0));
        let end = rd_end(&h, r, 4);
        pde(&mut h, gap(end, 0, bad));
        h.des(4);
        h
    });
    case!(Rule::sr_idle, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        if bad {
            sre(&mut h, a + 4);
        } else {
            let p = h.at_cycle(a + nck(&h, "tRAS"), Cmd::Pre { ba: 0 });
            let n0 = nck(&h, "tRP");
            sre(&mut h, p + n0);
        }
        h.des(4);
        h
    });
    case!(Rule::dll_lock, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 0, op: d().mr(true) });
        h.at_cycle(gap(m, nck(&h, "tDLLK"), bad), Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ initialization
    case!(Rule::init_clock, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { cke_delta: -1 - bad as i64, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_order, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { emrs_first: bad, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_refresh, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { refs: 2 - bad as u32, ..InitKnobs::default() });
        h.des(4);
        h
    });
    case!(Rule::init_incomplete, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        let k = if bad { InitKnobs { stop: InitStop::BeforeFinalMrs, ..InitKnobs::default() } } else { InitKnobs::default() };
        let c = h.init_with(&d(), &k);
        h.at_cycle(c + 3, Cmd::Act { ba: 0, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::init_cke, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, TCK);
        h.init_with(&d(), &InitKnobs { cke_low: bad, ..InitKnobs::default() });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ state and protocol
    case!(Rule::state, &[], |bad| {
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        if bad {
            h.at_cycle(a + 12, Cmd::Act { ba: 0, row: 2 });
        } else {
            let p = h.at_cycle(a + 6, Cmd::Pre { ba: 0 });
            h.at_cycle(p + 4, Cmd::Act { ba: 0, row: 2 });
        }
        h.des(4);
        h
    });
    // the device has 4 banks (BA0, BA1): a bank address or a row address beyond the device's address pins
    case!(Rule::cmd_illegal, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 1;
        h.at_cycle(c, Cmd::Act { ba: if bad { 4 } else { 3 }, row: 1 });
        h.des(4);
        h
    });
    case!(Rule::x_cmd, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 1;
        if bad {
            h.at_cycle(c, Cmd::Raw { cs: false, ras: false, cas: true, we: true, x_addr: true });
        } else {
            h.at_cycle(c, Cmd::Act { ba: 0, row: 0 });
        }
        h.des(4);
        h
    });
    case!(Rule::x_clock, &[], |bad| {
        let mut h = ready(&d());
        let t = h.t + 100;
        if bad {
            h.at(t, |p| p.ck_c = ddr1::Bits::x(1));
        }
        h.des(4);
        h
    });
    case!(Rule::x_data, &[], |bad| {
        let mut o = opts();
        if bad {
            o.x_beat = Some(1);
        }
        wr_case(o)
    });
    case!(Rule::mr_reserved, &[], |bad| {
        let mut h = ready(&d());
        let m = h.next_cycle() + 1;
        h.at_cycle(m, Cmd::Mrs { sel: 1, op: if bad { 4 } else { 0 } });
        h.des(4);
        h
    });
    case!(Rule::mr_cl, &[], |bad| {
        let mut h = Harness::fast(Width::X8, Density::Gb1, BIN, if bad { 7501 } else { 7500 });
        h.init(&MrSetup { cl_x2: 6, ..MrSetup::default() });
        h.des(4);
        h
    });
    // ------------------------------------------------------------ clock
    case!(Rule::tCK_abs, &[], |bad| {
        let cfg = ddr1::Config::new(Width::X8, Density::Gb1, BIN, 5000).unwrap().with_options(fast_options());
        let mut h = Harness::new(cfg);
        let c = h.init(&MrSetup { cl_x2: 6, ..MrSetup::default() });
        h.until(c + 4);
        let e = h.next_cycle() + 4;
        if bad {
            h.shift_both.insert(e, -1);
        }
        h.des(12);
        h
    });
    case!(Rule::tCH_abs, &[Rule::tCL_abs], |bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 4;
        h.shift_fall.insert(e, 375 + bad as i64);
        h.des(12);
        h
    });
    case!(Rule::tCL_abs, &[Rule::tCH_abs], |bad| {
        let mut h = ready(&d());
        let e = h.next_cycle() + 4;
        h.shift_fall.insert(e, -(375 + bad as i64));
        h.des(12);
        h
    });
    // ------------------------------------------------------------ command / address pins
    case!(Rule::tIS, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 2;
        let t = tms(&h, "tIS(base)") as u64;
        h.cmd_ps(c, Cmd::Act { ba: 0, row: 1 }, t - bad as u64, 3750);
        h.des(4);
        h
    });
    case!(Rule::tIH, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 2;
        let t = tms(&h, "tIH(base)") as u64;
        h.cmd_ps(c, Cmd::Act { ba: 0, row: 1 }, 3750, t - bad as u64);
        h.des(4);
        h
    });
    case!(Rule::tIPW, &[], |bad| {
        let mut h = ready(&d());
        let c = h.next_cycle() + 2;
        let w = tms(&h, "tIPW");
        h.cmd_ps(c, Cmd::Act { ba: 0, row: 1 }, 1000, (w - 1000) as u64 - bad as u64);
        h.des(4);
        h
    });
    // ------------------------------------------------------------ write data / strobe
    case!(Rule::tDQSS, &[], |bad| {
        let mut o = opts();
        o.off = 1875 + bad as i64;
        wr_case(o)
    });
    case!(Rule::tDSS, &[], |bad| {
        let mut o = opts();
        o.off = 1875;
        o.fall_shift = 375 + bad as i64;
        wr_case(o)
    });
    case!(Rule::tDSH, &[], |bad| {
        let mut o = opts();
        o.off = -1875;
        o.fall_shift = -375 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tDQSH, &[], |bad| {
        let mut o = opts();
        o.fall_shift = -1125 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tDQSL, &[], |bad| {
        let mut o = opts();
        o.fall_shift = 1125 + bad as i64;
        wr_case(o)
    });
    case!(Rule::tWPRES, &[], |bad| {
        let mut o = opts();
        o.pre = -(bad as i64);
        wr_case(o)
    });
    // tWPRE (0.25 tCK = 1875 ps) is implied by tWPRES and tDQSS (DQS low from the command edge, first edge >= 0.72 tCK later): it fires only with tWPRES
    case!(Rule::tWPRE, &[Rule::tWPRES], |bad| {
        let mut o = opts();
        if bad {
            o.pre_abs = Some(1874);
            o.dq_lead = 1000;
        }
        wr_case(o)
    });
    case!(Rule::tWPST, &[], |bad| {
        let mut o = opts();
        o.post = 3000 - bad as i64;
        wr_case(o)
    });
    case!(Rule::wr_strobe, &[], |bad| {
        let mut o = opts();
        if bad {
            o.skip_edge = Some(2);
        }
        wr_case(o)
    });
    case!(Rule::tDS, &[], |bad| {
        let mut o = opts();
        o.dq_lead = 400 - bad as i64;
        o.dq_hold = 3750;
        wr_case(o)
    });
    case!(Rule::tDH, &[], |bad| {
        let mut o = opts();
        o.dq_lead = 3350 + bad as i64;
        o.dq_hold = 400 - bad as i64;
        wr_case(o)
    });
    case!(Rule::tDIPW, &[], |bad| {
        let mut o = opts();
        o.dq_lead = 1600 + bad as i64;
        o.glitch = Some((1, 400));
        let mut h = ready(&d());
        let a = act(&mut h, 0);
        let w = a + nck(&h, "tRCD");
        h.write(w, 0, 8, false, &[0x10, 0x20, 0x30, 0x40], &o);
        h.des(12);
        h
    });
    v
}

fn run_case(rule: Rule, shadow: &[Rule], f: &dyn Fn(bool) -> Harness) {
    let ok = f(false);
    assert!(ok.dev.violations().is_empty(), "{rule:?} at the limit must be clean, got:\n{}", ok.fmt_viol());
    if POSITIVE_ONLY.contains(&rule) {
        return;
    }
    let bad = f(true);
    let got: BTreeSet<Rule> = bad.rules();
    let mut want: BTreeSet<Rule> = shadow.iter().copied().collect();
    want.insert(rule);
    assert!(got.contains(&rule), "{rule:?} one step inside its limit not reported; got {got:?}\n{}", bad.fmt_viol());
    assert_eq!(got, want, "{rule:?}: rules reported one step inside the limit\n{}", bad.fmt_viol());
}

#[test]
fn chk_every_core_rule() {
    for (rule, shadow, f) in cases() {
        run_case(rule, shadow, &*f);
    }
}

/// Catalogue gate: every `Owner::Core` rule of the registry has a case (a rule without a case fails here, never silently).
#[test]
fn chk_covers_every_core_rule() {
    let covered: BTreeSet<Rule> = cases().iter().map(|c| c.0).collect();
    let missing: Vec<Rule> = Rule::ALL.iter().copied().filter(|r| r.owner() == Owner::Core && !covered.contains(r)).collect();
    assert!(missing.is_empty(), "core rules without a CHK case: {missing:?}");
    let dup = cases().iter().map(|c| c.0).collect::<Vec<_>>();
    let uniq: BTreeSet<Rule> = dup.iter().copied().collect();
    assert_eq!(dup.len(), uniq.len(), "a rule has two cases");
}

#[test]
fn every_timing_param_is_classified() {
    for r in ddr1::generated::TIMING_ROWS.iter() {
        assert!(ddr1::rules::classify_param(r.name).is_some(), "timing row {} has no classification", r.name);
    }
}
