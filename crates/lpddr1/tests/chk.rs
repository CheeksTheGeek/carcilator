// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR1: for every rule a negative test one clock (or one ps step) inside the limit that reports exactly that rule (plus the
//! rules that necessarily fire with it, listed as "shadowed"), and a positive test at the limit that reports nothing. The catalogue
//! gate `chk_covers_every_rule` fails when a rule of the registry has no case.

mod common;
use common::*;
use lpddr1::{Bits, CheckMode, Density, Options, Rule, Width};
use std::collections::BTreeSet;

type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

fn base() -> Harness {
    Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default())
}

fn base_bl8() -> Harness {
    Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup { bl: 8, ..MrSetup::default() })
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

const D4: [u32; 4] = [1, 2, 3, 4];

/// SELF REFRESH entry: AUTO REFRESH with CKE low.
fn sr_entry(h: &mut Harness) -> u64 {
    h.cke = false;
    h.tick(Cmd::Ref)
}

/// Clocks of `ps` (ceil), minus one when `bad`.
fn n(h: &Harness, ps: i64, bad: bool) -> u64 {
    h.nck(ps) - bad as u64
}

fn cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)))
        };
    }

    // ---------------------------------------------------------------- bank timing
    case!(Rule::tRCD, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let g = n(&h, h.dev.timings().trcd, bad);
        h.at_cycle(a + g, rd(0));
        fin(h)
    });
    case!(Rule::tRP, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let p = h.at_cycle(a + 10, Cmd::Pre { ba: 0 });
        let g = n(&h, h.dev.timings().trp, bad);
        h.at_cycle(p + g, act(0));
        fin(h)
    });
    case!(Rule::tRAS, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let g = n(&h, h.dev.timings().tras, bad);
        h.at_cycle(a + g, Cmd::Pre { ba: 0 });
        fin(h)
    });
    case!(Rule::tRAS_max, &[], |bad| {
        // 128 Mb x16 (tREFI 15.6 us: the refresh interval does not bind first)
        let c = cfg(Width::X16, Density::Mb128, "LPDDR400", 5000, fast());
        let mut h = Harness::ready_with(c, &MrSetup::default());
        let a = h.tick(act(0));
        let g = h.nck(h.dev.timings().tras_max) + bad as u64;
        h.at_cycle(a + g, Cmd::Pre { ba: 0 });
        fin(h)
    });
    // tRC = tRAS + tRP is implied by the two rules; it fires with tRP when only the precharge was too short
    case!(Rule::tRC, &[Rule::tRP], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let p = h.at_cycle(a + 8, Cmd::Pre { ba: 0 });
        let g = h.nck(h.dev.timings().trc) - 8 - bad as u64;
        let _ = p;
        h.at_cycle(a + 8 + g, act(0));
        fin(h)
    });
    case!(Rule::tRRD, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let g = n(&h, h.dev.timings().trrd, bad);
        h.at_cycle(a + g, act(1));
        fin(h)
    });
    case!(Rule::tWR, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
        let o = h.wr_opts();
        h.wr_data(w, &D4, None, o);
        let g = 3 + n(&h, h.dev.timings().twr, bad);
        h.at_cycle(w + g, Cmd::Pre { ba: 0 });
        fin(h)
    });
    case!(Rule::tDAL, &[], |bad| {
        // tCK 7000 ps: ceil(tWR/tCK) + ceil(tRP/tCK) = 6 clocks exceeds tWR + tRP = 30000 ps, so tDAL binds alone
        let mut h = Harness::ready("LPDDR400", 7000, Width::X32, &MrSetup::default());
        let a = h.tick(act(0));
        let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: true });
        let o = h.wr_opts();
        h.wr_data(w, &D4, None, o);
        let dal = w + 3 + h.dev.timings().tdal_clk as u64;
        h.at_cycle(dal - bad as u64, act(0));
        fin(h)
    });
    case!(Rule::tWTR, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
        let o = h.wr_opts();
        h.wr_data(w, &D4, None, o);
        let g = 3 + h.dev.timings().twtr_clk as u64 - bad as u64;
        h.at_cycle(w + g, rd(0));
        fin(h)
    });
    case!(Rule::tRTW, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let r = h.at_cycle(a + 3, rd(0));
        // CL 3: the data end at cycle r + CL - 1 + 2 = r + 4; the WRITE needs r + 5
        let g = 5 - bad as u64;
        let w = h.at_cycle(r + g, Cmd::Wr { ba: 0, col: 0, ap: false });
        let o = h.wr_opts();
        h.wr_data(w, &D4, None, o);
        fin(h)
    });
    case!(Rule::tMRD, &[], |bad| {
        let mut h = base();
        let m = h.tick(Cmd::Mrs { ba: 0, op: MrSetup::default().mr_op() });
        let g = h.dev.timings().tmrd_clk as u64 - bad as u64;
        h.at_cycle(m + g, act(0));
        fin(h)
    });
    case!(Rule::tRFC, &[], |bad| {
        let mut h = base();
        let r = h.tick(Cmd::Ref);
        let g = n(&h, h.dev.timings().trfc, bad);
        h.at_cycle(r + g, act(0));
        fin(h)
    });
    case!(Rule::tREFI_max, &[], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        let tm = h.dev.timings().clone();
        h.until(h.nck(1_000_000) + 1);
        let a = h.tick(Cmd::PreAll);
        let b = h.after(a, tm.trp);
        let c = h.at_cycle(b, Cmd::Ref);
        let d = h.after(c, tm.trfc);
        let e = h.at_cycle(d, Cmd::Ref);
        let f = h.after(e, tm.trfc);
        let g = h.at_cycle(f, Cmd::Mrs { ba: 0, op: MrSetup::default().mr_op() });
        let i = h.at_cycle(g + 2, Cmd::Mrs { ba: 2, op: 0 });
        // the interval is measured from the last AUTO REFRESH (cycle e): at the limit another refresh is fine
        let lim = h.nck(8 * tm.trefi);
        h.until(i + 2);
        if bad {
            h.until(e + lim + 1);
            h.nops(2);
        } else {
            h.at_cycle(e + lim, Cmd::Ref);
        }
        fin(h)
    });

    // ---------------------------------------------------------------- refresh, self refresh, power-down
    case!(Rule::tSR_min, &[], move |bad| {
        let mut h = base();
        let s = sr_entry(&mut h);
        let dwell = h.nck(h.dev.timings().trfc) + 1 - bad as u64;
        h.until(s + dwell);
        h.cke = true;
        h.tick(Cmd::Nop);
        fin(h)
    });
    case!(Rule::tXSR, &[], move |bad| {
        let mut h = base();
        let s = sr_entry(&mut h);
        h.until(s + 30);
        h.cke = true;
        let k = h.tick(Cmd::Nop);
        // the exit pin rises half a clock before edge k: tXSR = 200 ns = 40 clocks from there
        let g = h.nck(h.dev.timings().txsr) - bad as u64;
        h.at_cycle(k + g, act(0));
        fin(h)
    });
    case!(Rule::tXSR_clk, &[Rule::tXSR], move |bad| {
        // tCK 100 ns: tXSR = 2 clocks and two clock pulses are needed during it
        let mut h = Harness::ready("LPDDR400", 100000, Width::X32, &MrSetup::default());
        let s = sr_entry(&mut h);
        h.until(s + 3);
        h.cke = true;
        let k = h.tick(Cmd::Nop);
        h.at_cycle(k + 2 - bad as u64, act(0));
        fin(h)
    });
    case!(Rule::tXP, &[], |bad| {
        let mut h = base();
        h.cke = false;
        let p = h.tick(Cmd::Nop);
        h.until(p + 3);
        h.cke = true;
        let k = h.tick(Cmd::Nop);
        let g = n(&h, h.dev.timings().txp, bad);
        h.at_cycle(k + g, act(0));
        fin(h)
    });
    case!(Rule::tCKE, &[], |bad| {
        let mut h = base();
        h.cke = false;
        let p = h.tick(Cmd::Nop);
        h.until(p + 2 - bad as u64);
        h.cke = true;
        h.tick(Cmd::Nop);
        fin(h)
    });
    case!(Rule::CKE_exit, &[], |bad| {
        let mut h = base();
        h.cke = false;
        let p = h.tick(Cmd::Nop);
        h.until(p + 3);
        h.cke = true;
        h.tick(if bad { act(0) } else { Cmd::Nop });
        fin(h)
    });
    case!(Rule::CKE_clock, &[], |bad| {
        let mut h = base();
        h.cke = false;
        let p = h.tick(Cmd::Nop);
        h.until(p + 2);
        // the clock stops; CKE rises after 15 clocks (75 ns) or 30 clocks (150 ns > tCK(max))
        h.skip(if bad { 30 } else { 15 });
        h.cke = true;
        h.tick(Cmd::Nop);
        fin(h)
    });
    case!(Rule::PD_entry, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let p = h.at_cycle(a + 8, Cmd::Pre { ba: 0 });
        let g = h.nck(h.dev.timings().trp) - bad as u64;
        h.until(p + g);
        h.cke = false;
        h.tick(Cmd::Nop);
        fin(h)
    });
    case!(Rule::SR_entry, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let at = if bad {
            a + 8
        } else {
            let p = h.at_cycle(a + 8, Cmd::PreAll);
            p + h.nck(h.dev.timings().trp)
        };
        h.until(at);
        sr_entry(&mut h);
        fin(h)
    });
    case!(Rule::DPD_entry, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let at = if bad {
            a + 8
        } else {
            let p = h.at_cycle(a + 8, Cmd::PreAll);
            p + h.nck(h.dev.timings().trp)
        };
        h.until(at);
        h.cke = false;
        h.tick(Cmd::Bst);
        fin(h)
    });
    case!(Rule::tDPD, &[], |bad| {
        let mut h = base();
        h.cke = false;
        let e = h.tick(Cmd::Bst);
        h.until(e + 20);
        h.cke = true;
        let k = h.tick(Cmd::Nop);
        let wait = h.nck(1_000_000);
        h.at_cycle(k + wait - bad as u64, Cmd::PreAll);
        fin(h)
    });
    case!(Rule::tcsr_range, &[], |bad| {
        let mut h = base();
        h.dev.set_temperature_c(if bad { 80 } else { 60 });
        let s = sr_entry(&mut h);
        h.until(s + 30);
        h.cke = true;
        h.tick(Cmd::Nop);
        fin(h)
    });

    // ---------------------------------------------------------------- initialization
    case!(Rule::tINIT, &[], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        let c = h.nck(1_000_000) - bad as u64;
        h.at_cycle(c, Cmd::PreAll);
        fin(h)
    });
    case!(Rule::init_seq, &[], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        let c = h.nck(1_000_000) + 1;
        h.at_cycle(c, if bad { Cmd::Ref } else { Cmd::PreAll });
        fin(h)
    });
    case!(Rule::init_incomplete, &[], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        let c = h.nck(1_000_000) + 1;
        h.at_cycle(c, if bad { act(0) } else { Cmd::PreAll });
        fin(h)
    });
    case!(Rule::init_cke, &[], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        h.nops(3);
        if bad {
            h.cke = false;
        }
        h.tick(Cmd::Nop);
        fin(h)
    });

    // ---------------------------------------------------------------- state and protocol
    case!(Rule::state, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        h.at_cycle(a + 11, act(if bad { 0 } else { 1 }));
        fin(h)
    });
    case!(Rule::cmd_illegal, &[], |bad| {
        let mut h = base();
        h.tick(Cmd::Mrs { ba: if bad { 3 } else { 0 }, op: MrSetup::default().mr_op() });
        fin(h)
    });
    case!(Rule::x_cmd, &[], |bad| {
        let mut h = base();
        let e = h.edge_time(h.next_edge);
        if bad {
            h.at(e - 2000, |p| p.ras_n = Bits::x(1), false);
        }
        h.tick(Cmd::Nop);
        fin(h)
    });
    case!(Rule::x_clock, &[], |bad| {
        let mut h = base();
        let e = h.edge_time(h.next_edge);
        if bad {
            h.at(e + 100, |p| p.ck = Bits::x(1), true);
        }
        h.tick(Cmd::Nop);
        h.flush_to(e + 200);
        fin(h)
    });
    case!(Rule::x_data, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
        let mut o = h.wr_opts();
        if bad {
            o.x_beat = Some(1);
        }
        h.wr_data(w, &D4, None, o);
        fin(h)
    });
    case!(Rule::wr_strobe, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
        let mut o = h.wr_opts();
        if bad {
            o.pairs = Some(1);
        }
        h.wr_data(w, &D4, None, o);
        fin(h)
    });
    case!(Rule::mr_reserved, &[], |bad| {
        let mut h = base();
        let op = if bad { 0x30 } else { MrSetup::default().mr_op() };
        h.tick(Cmd::Mrs { ba: 0, op });
        fin(h)
    });
    case!(Rule::mr_cl, &[], |bad| {
        let mut h = Harness::ready("LPDDR333", 6000, Width::X32, &MrSetup::default());
        let op = if bad { 0x42 } else { MrSetup::default().mr_op() };
        h.tick(Cmd::Mrs { ba: 0, op });
        fin(h)
    });
    case!(Rule::opt_feature, &[], |bad| {
        let o = Options { opt_bl16: false, ..fast() };
        let mut h = Harness::ready_with(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, o), &MrSetup::default());
        let op = if bad { 4 | 3 << 4 } else { 3 | 3 << 4 };
        h.tick(Cmd::Mrs { ba: 0, op });
        fin(h)
    });
    case!(Rule::bst_use, &[], |bad| {
        let mut h = base_bl8();
        let a = h.tick(act(0));
        let r = h.at_cycle(a + 3, rd(0));
        if bad {
            h.at_cycle(r + 6, Cmd::Bst);
        } else {
            h.at_cycle(r + 1, Cmd::Bst);
        }
        fin(h)
    });
    case!(Rule::ap_access, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        h.at_cycle(a + 2, act(1));
        let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: true });
        let o = h.wr_opts();
        h.wr_data(w, &D4, None, o);
        h.at_cycle(a + 9 - bad as u64, rd(1));
        fin(h)
    });
    case!(Rule::srr_seq, &[], |bad| {
        let mut h = base();
        let m = h.tick(Cmd::Mrs { ba: 1, op: 0 });
        h.at_cycle(m + 2, if bad { act(0) } else { rd(0) });
        fin(h)
    });
    case!(Rule::tSRR, &[Rule::tMRD], |bad| {
        let mut h = base();
        let m = h.tick(Cmd::Mrs { ba: 1, op: 0 });
        h.at_cycle(m + 2 - bad as u64, rd(0));
        fin(h)
    });
    case!(Rule::tSRC, &[], |bad| {
        let mut h = base();
        let m = h.tick(Cmd::Mrs { ba: 1, op: 0 });
        let r = h.at_cycle(m + 2, rd(0));
        h.at_cycle(r + 4 - bad as u64, act(0));
        fin(h)
    });

    // ---------------------------------------------------------------- clock
    case!(Rule::tCK, &[], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        h.tck = if bad { 4999 } else { 5000 };
        h.hi = h.tck / 2;
        h.cmd_setup = h.tck / 2;
        h.init(&MrSetup::default());
        fin(h)
    });
    case!(Rule::tCH, &[Rule::tCL], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        h.hi = 2750 + bad as u64;
        h.init(&MrSetup::default());
        fin(h)
    });
    case!(Rule::tCL, &[Rule::tCH], |bad| {
        let mut h = Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()));
        h.hi = 2250 - bad as u64;
        h.init(&MrSetup::default());
        fin(h)
    });
    case!(Rule::ck_stop, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        if !bad {
            h.until(a + 4);
        }
        h.skip(30);
        h.tick(Cmd::Nop);
        fin(h)
    });
    case!(Rule::ck_restart, &[], |bad| {
        let mut h = base();
        let a = h.tick(act(0));
        h.until(a + 4);
        h.skip(30);
        h.tick(if bad { act(1) } else { Cmd::Nop });
        fin(h)
    });

    // ---------------------------------------------------------------- input timing
    case!(Rule::tIS, &[], |bad| {
        let mut h = base();
        h.cmd_setup = 900 - bad as u64;
        h.tick(act(0));
        h.cmd_setup = 2500;
        fin(h)
    });
    case!(Rule::tIH, &[], |bad| {
        let mut h = base();
        let e = h.edge_time(h.next_edge);
        h.at(e + 900 - bad as u64, |p| p.ba = Bits::known(2), false);
        h.tick(act(0));
        fin(h)
    });
    case!(Rule::tIPW, &[], |bad| {
        let mut h = base();
        let e = h.edge_time(h.next_edge);
        h.cmd_setup = 1200;
        h.at(e + 1100 - bad as u64, |p| p.ba = Bits::known(0), false);
        h.tick(act(1));
        h.cmd_setup = 2500;
        fin(h)
    });

    // ---------------------------------------------------------------- write strobe and data timing
    fn wcase(f: impl Fn(&mut WrOpts, bool) + 'static) -> impl Fn(bool) -> Harness {
        move |bad| {
            let mut h = base();
            let a = h.tick(act(0));
            let w = h.at_cycle(a + 3, Cmd::Wr { ba: 0, col: 0, ap: false });
            let mut o = h.wr_opts();
            f(&mut o, bad);
            h.wr_data(w, &D4, None, o);
            fin(h)
        }
    }
    v.push((Rule::tDQSS, &[], Box::new(wcase(|o, bad| o.off = -1250 - bad as i64))));
    v.push((Rule::tDQSH, &[], Box::new(wcase(|o, bad| o.duty = -500 - bad as i64))));
    v.push((Rule::tDQSL, &[], Box::new(wcase(|o, bad| o.duty = 500 + bad as i64))));
    v.push((Rule::tDSH, &[], Box::new(wcase(|o, bad| {
        o.off = -1250;
        o.duty = -250 - bad as i64;
    }))));
    v.push((Rule::tDSS, &[], Box::new(wcase(|o, bad| {
        o.off = 1250;
        o.duty = 250 + bad as i64;
    }))));
    v.push((Rule::tWPRE, &[], Box::new(wcase(|o, bad| o.pre = 1250 - bad as u64))));
    v.push((Rule::tWPRES, &[Rule::tWPRE], Box::new(wcase(|o, bad| {
        o.off = 1250;
        o.pre = 1250 - bad as u64;
    }))));
    v.push((Rule::tWPST, &[], Box::new(wcase(|o, bad| o.post = 2000 - bad as u64))));
    v.push((Rule::tDS, &[], Box::new(wcase(|o, bad| {
        o.lead = 480 - bad as u64;
        o.hold = 1400;
    }))));
    v.push((Rule::tDH, &[], Box::new(wcase(|o, bad| {
        o.lead = 1400;
        o.hold = 480 - bad as u64;
    }))));
    v.push((Rule::tDIPW, &[], Box::new(wcase(|o, bad| {
        o.lead = 900;
        o.hold = 900 - bad as u64;
    }))));
    v
}

#[test]
fn chk_every_rule() {
    let cases = cases();
    let mut failures = Vec::new();
    for (rule, shadow, f) in &cases {
        let pos = f(false);
        if !pos.rules().is_empty() {
            failures.push(format!("{} positive (at the limit) reported:\n{}", rule.name(), pos.fmt_viol()));
        }
        let neg = f(true);
        let mut want: BTreeSet<Rule> = BTreeSet::from([*rule]);
        want.extend(shadow.iter().copied());
        if neg.rules() != want {
            failures.push(format!("{} negative (one step inside) reported {:?}, want {:?}:\n{}", rule.name(), neg.rules(), want, neg.fmt_viol()));
        }
    }
    assert!(failures.is_empty(), "{} CHK failures:\n{}", failures.len(), failures.join("\n"));
    eprintln!("CHK: {} rules, {} positive + {} negative tests", cases.len(), cases.len(), cases.len());
}

/// Every rule of the registry has a CHK case, and no rule has two.
#[test]
fn chk_covers_every_rule() {
    let covered: Vec<Rule> = cases().iter().map(|c| c.0).collect();
    let set: BTreeSet<Rule> = covered.iter().copied().collect();
    assert_eq!(set.len(), covered.len(), "duplicate CHK case");
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| !set.contains(r)).map(|r| r.name()).collect();
    assert!(missing.is_empty(), "rules without a CHK case: {missing:?}");
    let _ = CheckMode::Report;
}
