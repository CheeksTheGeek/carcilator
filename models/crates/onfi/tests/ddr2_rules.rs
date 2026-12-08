// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR2 / NV-DDR3 rule tests (ONFI-D1..D9, V8, V9): for every rule and every applicable timing mode (NV-DDR2 0..10, NV-DDR3 11, 12),
//! one scenario in which exactly one gap is moved:
//!   limit - 1 ps  -> the checker reports exactly that rule (plus the documented shadow rules)   [negative, ps-exact]
//!   limit         -> no violation                                                               [at-limit, ps-exact]
//!   limit + 1 ps  -> no violation
//! A device-side rule uses an injected `DevFault` (one picosecond past the limit) instead of a host knob.

use onfi::cfg::{Cfg, DevFault};
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::spec::{Iface, Timing};

type Scn = fn(&mut Host);

struct Case {
    rule: Rule,
    knob: Option<Rule>,
    fault: DevFault,
    run: Scn,
    shadow: &'static [Rule],
    /// Table limit that must be non-zero for the case to apply.
    limit: &'static str,
}

fn setup(iface: Iface, mode: u32) -> Host {
    let mut cfg = Cfg::new();
    let mut chk = ChkCfg::default();
    if iface == Iface::NvDdr3 {
        cfg.power_up = Iface::NvDdr3;
        chk.iface = Iface::NvDdr3;
    }
    let mut h = Host::new(cfg, chk, Knobs::default());
    h.ce_low_now();
    if iface == Iface::NvDdr3 {
        h.dqs_idle();
        h.cmd(0xFF);
        h.wait_ready();
        if mode != 0 {
            h.select_mode(Iface::NvDdr3, mode);
        }
    } else {
        h.reset(0xFF);
        h.select_mode(Iface::NvDdr2, mode);
    }
    h.idle(1_000_000);
    h.finish();
    assert!(h.violations().is_empty(), "setup violated: {:?}", h.sim.chk.violations());
    h
}

fn run_case(c: &Case, iface: Iface, mode: u32, delta: i64) -> Vec<Rule> {
    let mut h = setup(iface, mode);
    h.stretch = false;
    if let Some(k) = c.knob {
        h.k = Knobs::default().with(k, delta);
    }
    if c.fault != DevFault::None {
        // device-side rule: the device runs at limit + 1 ps (negative), exactly at the limit, and 1 ps inside it
        h.sim.dev.nand.cfg.fault = c.fault;
        h.sim.dev.nand.cfg.fault_ps = 1;
        h.sim.dev.nand.cfg.fault_sub = if delta < 0 { 0 } else { delta as u64 + 1 };
    }
    (c.run)(&mut h);
    h.settle();
    h.rules_seen()
}

fn prog(h: &mut Host) {
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din_burst(&[0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x17, 0x28]);
    h.cmd(0xFF);
    h.wait_ready();
}

fn read_id(h: &mut Host) {
    h.cmd(0x90);
    h.addr(0x20);
    h.dout(4);
    h.ce_high();
}

fn read_page(h: &mut Host) {
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.wait_ready();
    h.dout(8);
    h.ce_high();
}

const NONE: &[Rule] = &[];

fn cases() -> Vec<Case> {
    let k = |rule: Rule, run: Scn, limit: &'static str| Case { rule, knob: Some(rule), fault: DevFault::None, run, shadow: NONE, limit };
    let f = |rule: Rule, fault: DevFault, run: Scn, limit: &'static str| Case { rule, knob: None, fault, run, shadow: NONE, limit };
    vec![
        k(Rule::Tdsc, prog, "tDSC(avg) or tDSC"),
        k(Rule::Tdqsh, prog, "tDQSH (abs)"),
        k(Rule::Tdqsl, prog, "tDQSL (abs)"),
        k(Rule::TdsDq, prog, "tDS"),
        k(Rule::TdhDq, prog, "tDH"),
        k(Rule::DqWin, prog, "tDS+tDH"),
        k(Rule::Twpre, prog, "tWPRE"),
        k(Rule::Twpst, prog, "tWPST"),
        k(Rule::Twpsth, prog, "tWPSTH"),
        k(Rule::Tdbs, prog, "tDBS"),
        f(Rule::Tdqsd, DevFault::TdqsdLate, read_id, "tDQSD"),
        f(Rule::Tdqsd, DevFault::TdqsdLate, read_page, "tDQSD"),
        f(Rule::Tdqsre, DevFault::TdqsreLate, read_id, "tDQSRE"),
        f(Rule::Tdqsre, DevFault::TdqsreLate, read_page, "tDQSRE"),
        f(Rule::Tdqsre, DevFault::TdqsreEarly, read_id, "tDQSRE"),
        k(Rule::Trc, read_id, "tRC(avg) or tRC"),
        k(Rule::Trp, read_id, "tRC(avg) or tRC"),
        k(Rule::Treh, read_id, "tRC(avg) or tRC"),
    ]
}

fn applies(c: &Case, iface: Iface, mode: u32) -> bool {
    let t = Timing::new(iface, mode);
    match c.rule {
        Rule::TdsDq => t.ds_name().is_some(),
        Rule::TdhDq => t.dh_name().is_some(),
        Rule::DqWin => t.dq_window_fs().is_some(),
        Rule::Tdsc => t.tdsc_abs_min_fs() > 0,
        Rule::Tdqsd | Rule::Tdqsre => true,
        _ => t.min_fs(c.limit).is_some_and(|v| v > 0) || (c.limit == "tDQSH (abs)" || c.limit == "tDQSL (abs)"),
    }
}

fn combos() -> Vec<(Iface, u32)> {
    let mut v: Vec<(Iface, u32)> = (0..11).map(|m| (Iface::NvDdr2, m)).collect();
    v.extend((11..23).map(|m| (Iface::NvDdr3, m)));
    v
}

#[test]
fn ddr2_every_rule_every_mode_ps_exact() {
    let mut n = 0;
    let mut bad: Vec<String> = Vec::new();
    for c in cases() {
        for (iface, mode) in combos() {
            if !applies(&c, iface, mode) {
                continue;
            }
            let got = run_case(&c, iface, mode, -1);
            let mut want = vec![c.rule];
            want.extend_from_slice(c.shadow);
            want.sort();
            want.dedup();
            if got != want {
                bad.push(format!("{:?} {iface:?} mode {mode}: limit - 1 ps -> {got:?}, want {want:?}", c.rule));
            }
            for d in [0i64, 1] {
                let ok = run_case(&c, iface, mode, d);
                if !ok.is_empty() {
                    bad.push(format!("{:?} {iface:?} mode {mode} delta {d}: {ok:?}", c.rule));
                }
            }
            n += 1;
        }
    }
    eprintln!("ddr2/3 rule cases: {n}");
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
    assert!(n > 80, "ran {n} (rule, mode) cases");
}

/// Every NV-DDR2/3 rule of the catalogue has a case above.
#[test]
fn ddr2_rules_all_covered() {
    let covered: Vec<Rule> = cases().iter().map(|c| c.rule).collect();
    for r in [Rule::Tdsc, Rule::Tdqsh, Rule::Tdqsl, Rule::TdsDq, Rule::TdhDq, Rule::DqWin, Rule::Twpre, Rule::Twpst, Rule::Twpsth, Rule::Tdbs, Rule::Tdqsd, Rule::Tdqsre] {
        assert!(covered.contains(&r), "{:?} has no case", r);
    }
}

/// Maximum side of the absolute pulse widths (ONFI 5.2 Table 4-77 / 4-79, NV-DDR3 modes 20..22: tDQSH / tDQSL (abs) 0.455 .. 0.545
/// tDSC(avg), tRP / tREH (abs) with training 0.455 .. 0.545 tRC(avg)). The legal maximum is the largest whole ps not above the limit:
/// delta -1 and 0 are legal, delta +1 is the first violation, and exactly its own rule reports it.
#[test]
fn ddr3_pulse_maximum_ps_exact() {
    let list: [(Rule, Scn, &str); 5] = [
        (Rule::Tdqsh, prog, "tDQSH (abs)"),
        (Rule::Tdqsl, prog, "tDQSL (abs)"),
        (Rule::Trp, read_id, "tRP(abs) (with training)"),
        (Rule::Trp, read_page, "tRP(abs) (with training)"),
        (Rule::Treh, read_id, "tREH(abs) (with training)"),
    ];
    let mut n = 0;
    let mut bad: Vec<String> = Vec::new();
    for (rule, run, name) in list {
        for mode in 20..23u32 {
            let t = Timing::new(Iface::NvDdr3, mode);
            assert!(t.has_max(name), "mode {mode} {name}: the table gives no maximum");
            for (delta, want) in [(-1i64, false), (0, false), (1, true)] {
                let mut h = setup(Iface::NvDdr3, mode);
                h.stretch = false;
                h.nv_clk_max = true;
                h.k = Knobs::default().with(rule, delta);
                run(&mut h);
                h.settle();
                let got = h.rules_seen();
                let ok = if want { got == vec![rule] } else { got.is_empty() };
                if !ok {
                    bad.push(format!("{rule:?} mode {mode} max {} ps delta {delta}: {got:?}", t.max(name)));
                }
                n += 1;
            }
        }
    }
    eprintln!("ddr3 max-side pulse cases: {n}");
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
    assert_eq!(n, 45);
}

/// ONFI-D10 applies in exactly the NV-DDR3 modes 13..22 (the modes that have neither tDS nor tDH), with the limit written out here from
/// ONFI 5.2 Table 4-77 independently of the generated table: tDS+tDH (with training) 266 ps in modes 13..15, tDIVW1 0.48 UI (UI = tDSC(avg) / 2)
/// in modes 16..22; the first window below the limit is reported by exactly this rule, the limit and one ps above it are clean.
#[test]
fn dqwin_modes_13_to_22_ps_exact() {
    let tdsc: [(u32, i64); 10] = [(13, 1500), (14, 1364), (15, 1250), (16, 1111), (17, 1000), (18, 909), (19, 833), (20, 714), (21, 625), (22, 555)];
    for mode in 0..23u32 {
        let iface = if mode <= 10 { Iface::NvDdr2 } else { Iface::NvDdr3 };
        let t = Timing::new(iface, mode);
        let want = tdsc.iter().find(|(m, _)| *m == mode).map(|&(m, per)| if m <= 15 { 266_000i64 } else { 480 * (per / 2) });
        assert_eq!(t.dq_window_fs(), want, "mode {mode}");
    }
    let c = Case { rule: Rule::DqWin, knob: Some(Rule::DqWin), fault: DevFault::None, run: prog, shadow: NONE, limit: "tDS+tDH" };
    for (mode, _) in tdsc {
        assert_eq!(run_case(&c, Iface::NvDdr3, mode, -1), vec![Rule::DqWin], "mode {mode} limit - 1 ps");
        assert!(run_case(&c, Iface::NvDdr3, mode, 0).is_empty(), "mode {mode} at the limit");
        assert!(run_case(&c, Iface::NvDdr3, mode, 1).is_empty(), "mode {mode} limit + 1 ps");
    }
}
