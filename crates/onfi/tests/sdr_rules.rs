// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDR rule tests (and the common / device rules exercised through the SDR interface): for every rule and every SDR timing mode,
//! one scenario in which exactly one gap is moved:
//!   limit - 1 ps  -> the checker reports exactly that rule (plus the documented shadow rules, if any)   [negative, ps-exact]
//!   limit         -> no violation                                                                       [at-limit, ps-exact]
//!   limit + 1 ps  -> no violation
//! A device-side rule uses an injected `DevFault` (one picosecond past the limit) instead of a host knob.

use onfi::cfg::{Cfg, DevFault};
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::spec::{Iface, Timing};

pub type Scn = fn(&mut Host);

pub struct Case {
    pub rule: Rule,
    pub knob: Option<Rule>,
    pub fault: DevFault,
    pub run: Scn,
    /// Rules that necessarily fire together with `rule` (documented shadows).
    pub shadow: &'static [Rule],
    /// Name of the table limit that must be non-zero for the case to apply.
    pub limit: &'static str,
    pub min_mode: u32,
    /// Scenario used for the legal (delta >= 0) runs when the negative scenario is not a knob.
    pub ok: Option<Scn>,
}

fn setup(mode: u32) -> Host {
    let mut h = Host::new(Cfg::new(), ChkCfg::default(), Knobs::default());
    h.ce_low();
    h.reset(0xFF);
    if mode != 0 {
        h.select_mode(Iface::Sdr, mode);
    }
    // uniform start: selected for a short while, CE_n was not high for longer than 1 us
    h.ce_high();
    h.idle(100_000);
    h.ce_low_now();
    h.idle(1_000_000);
    h.finish();
    assert!(h.violations().is_empty(), "setup violated: {:?}", h.sim.chk.violations());
    h
}

pub fn run_case(c: &Case, mode: u32, delta: i64) -> Vec<Rule> {
    let mut h = setup(mode);
    h.stretch = false;
    if let Some(k) = c.knob {
        h.k = Knobs::default().with(k, delta);
    }
    h.sim.dev.nand.cfg.fault = if delta < 0 { c.fault } else { DevFault::None };
    let run = if delta >= 0 { c.ok.unwrap_or(c.run) } else { c.run };
    run(&mut h);
    h.settle();
    h.rules_seen()
}

fn read_id(h: &mut Host) {
    h.cmd(0x90);
    h.addr(0x20);
    h.dout(4);
    h.ce_high();
}

fn latch_ce(h: &mut Host) {
    h.cmd(0x70);
    h.ce_high();
}

fn ce_cycle(h: &mut Host) {
    h.ce_high();
    h.ce_low();
    h.cmd(0x70);
    h.dout(1);
}

fn ce_dout(h: &mut Host) {
    // CE_n falls just before RE_n falls (the device is still in status-output state)
    h.cmd(0x70);
    h.dout(1);
    h.ce_high();
    h.ce_low();
    h.dout(1);
}

fn ce_dout_long(h: &mut Host) {
    h.cmd(0x90);
    h.addr(0x20);
    h.ce_high();
    h.idle(2_000_000);
    h.ce_low();
    h.dout(1);
}

fn ce_dout_long_status(h: &mut Host) {
    h.cmd(0x70);
    h.ce_high();
    h.idle(2_000_000);
    h.ce_low();
    h.dout(1);
}

fn ce_long_din(h: &mut Host) {
    // CE_n don't care during data input: the burst continues after a long deselect
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din(0x11);
    h.ce_high();
    h.idle(2_000_000);
    h.ce_low();
    h.din(0x22);
    h.cmd(0xFF);
    h.wait_ready();
}

fn wp_cmd(h: &mut Host) {
    h.wp(false);
    h.cmd(0x70);
    h.wp(true);
    h.cmd(0x70);
}

fn itc(h: &mut Host) {
    h.set_features_nowait(0x01, [0, 0, 0, 0]);
    h.cmd(0x70);
    h.wait_ready();
}

fn twb(h: &mut Host) {
    h.cmd(0xFF);
    h.cmd(0x70);
    h.wait_ready();
}

fn rhw(h: &mut Host) {
    h.cmd(0x70);
    h.dout(1);
    h.cmd(0x70);
}

fn adl(h: &mut Host) {
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din(0xAA);
    h.cmd(0xFF);
    h.wait_ready();
}

fn whr(h: &mut Host) {
    h.cmd(0x70);
    h.dout(1);
}

fn ccs(h: &mut Host) {
    h.cmd(0x05);
    h.addr(0);
    h.addr(0);
    h.cmd(0xE0);
    h.dout(1);
}

fn rr(h: &mut Host) {
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.wait_ready();
    h.dout(2);
}

fn clr(h: &mut Host) {
    // read mode restored by 00h after a status read: no tWHR / tCCS applies to the next RE_n fall
    h.park();
    rr(h);
    h.cmd(0x70);
    h.dout(1);
    h.cmd(0x00);
    h.unpark();
    h.dout(1);
}

fn busy_cmd(h: &mut Host) {
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    // a command latched while R/B_n is low
    h.cmd(0x00);
    h.wait_ready();
}

fn busy_cmd_ok(h: &mut Host) {
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.wait_ready();
    h.cmd(0x00);
}

fn feat(h: &mut Host) {
    h.set_features(0x80, [1, 2, 3, 4]);
}

fn odt(h: &mut Host) {
    h.odt_configure(0x00, [0x01, 0x00, 0x24, 0x01]);
    h.cmd(0x70);
    h.dout(1);
}

fn zq_long(h: &mut Host) {
    h.zq(true);
}

fn zq_short(h: &mut Host) {
    h.zq(false);
}

fn rst_prog(h: &mut Host) {
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din(0x12);
    h.cmd(0x10);
    h.cmd(0xFF);
    h.wait_ready();
}

fn rst_read(h: &mut Host) {
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.cmd(0xFF);
    h.wait_ready();
}

fn rst_erase(h: &mut Host) {
    h.cmd(0x60);
    for b in [0u8, 0, 0] {
        h.addr(b);
    }
    h.cmd(0xD0);
    h.cmd(0xFF);
    h.wait_ready();
}

const NONE: &[Rule] = &[];

pub fn cases() -> Vec<Case> {
    let k = |rule: Rule, run: Scn, limit: &'static str| Case { rule, knob: Some(rule), fault: DevFault::None, run, shadow: NONE, limit, min_mode: 0, ok: None };
    let f = |rule: Rule, fault: DevFault, run: Scn, limit: &'static str, min_mode: u32| Case { rule, knob: None, fault, run, shadow: NONE, limit, min_mode, ok: None };
    vec![
        k(Rule::Tcls, read_id, "tCLS"),
        k(Rule::Tclh, read_id, "tCLH"),
        k(Rule::Tals, read_id, "tALS"),
        k(Rule::Talh, read_id, "tALH"),
        k(Rule::Twp, read_id, "tWP"),
        k(Rule::Twh, read_id, "tWH"),
        k(Rule::Twc, read_id, "tWC"),
        k(Rule::Tds, read_id, "tDS"),
        k(Rule::Tdh, read_id, "tDH"),
        k(Rule::Tch, latch_ce, "tCH"),
        k(Rule::Trp, read_id, "tRP"),
        k(Rule::Treh, read_id, "tREH"),
        k(Rule::Trc, read_id, "tRC"),
        k(Rule::Tcs, ce_cycle, "tCS"),
        k(Rule::Tceh, ce_cycle, "tCEH"),
        k(Rule::Tcr, ce_dout, "tCR"),
        k(Rule::Tcr2, ce_dout_long, "tCR2"),
        k(Rule::Tcr2, ce_dout_long_status, "tCR2"),
        k(Rule::Tcs3, ce_long_din, "tCS3"),
        k(Rule::Tww, wp_cmd, "tWW"),
        k(Rule::Titc, itc, "tITC"),
        k(Rule::Twb, twb, "tWB"),
        k(Rule::Trhw, rhw, "tRHW"),
        k(Rule::Tadl, adl, "tADL"),
        k(Rule::Twhr, whr, "tWHR"),
        k(Rule::Tccs, ccs, "tWHR"),
        k(Rule::Trr, rr, "tRR"),
        k(Rule::Tclr, clr, "tCLR"),
        Case { rule: Rule::Tar, knob: Some(Rule::Tar), fault: DevFault::None, run: read_id_dout, shadow: &[Rule::Twhr], limit: "tAR", min_mode: 0, ok: None },
        Case { rule: Rule::BusyCmd, knob: None, fault: DevFault::None, run: busy_cmd, shadow: NONE, limit: "tWB", min_mode: 0, ok: Some(busy_cmd_ok) },
        f(Rule::TwbDev, DevFault::TwbLate, twb, "tWB", 0),
        f(Rule::Tfeat, DevFault::TfeatLate, feat, "tFEAT", 0),
        f(Rule::Tzq, DevFault::TzqLate, zq_long, "tZQCL", 0),
        f(Rule::Tzq, DevFault::TzqLate, zq_short, "tZQCS", 0),
        k(Rule::Todt, odt, "tODT"),
        f(Rule::Trst, DevFault::TrstLate, rst_prog, "tRST", 0),
        f(Rule::Trst, DevFault::TrstLate, rst_read, "tRST", 0),
        f(Rule::Trst, DevFault::TrstLate, rst_erase, "tRST", 0),
        f(Rule::Trea, DevFault::TreaLate, read_id, "tREA", 0),
        f(Rule::Trhz, DevFault::TrhzLate, rhz, "tRHZ", 0),
        f(Rule::Tchz, DevFault::TchzLate, read_id, "tCHZ", 0),
        f(Rule::Trloh, DevFault::TrlohEarly, read_id, "tRLOH", 0),
    ]
}

fn read_id_dout(h: &mut Host) {
    h.cmd(0x90);
    h.addr(0x20);
    h.dout(1);
}

fn rhz(h: &mut Host) {
    h.cmd(0x90);
    h.addr(0x20);
    h.dout(2);
    h.idle(500_000);
    h.cmd(0x70);
}

/// Does the case apply in this mode (its limit is non-zero)?
fn applies(c: &Case, mode: u32) -> bool {
    let t = Timing::new(Iface::Sdr, mode);
    let lim = match c.rule {
        Rule::BusyCmd | Rule::Trst | Rule::Tchz | Rule::Trhz => 1,
        Rule::TwbDev | Rule::Tfeat | Rule::Trea | Rule::Tzq => 1,
        _ => {
            if t.has_min(c.limit) {
                t.min(c.limit) as i64
            } else {
                1
            }
        }
    };
    // tRLOH is 0 in modes 0-3 (a zero minimum cannot be violated)
    if c.rule == Rule::Trloh {
        return t.min("tRLOH") > 0;
    }
    lim > 0 && mode >= c.min_mode
}

#[test]
fn sdr_every_rule_every_mode_ps_exact() {
    let mut n = 0;
    for c in cases() {
        for mode in 0..6u32 {
            if !applies(&c, mode) {
                continue;
            }
            let neg = if c.knob.is_some() { -1 } else { 0 };
            let _ = neg;
            let bad = run_case(&c, mode, -1);
            let mut want = vec![c.rule];
            want.extend_from_slice(c.shadow);
            want.sort();
            want.dedup();
            assert_eq!(bad, want, "{:?} mode {mode}: limit - 1 ps must report exactly {want:?}", c.rule);
            for d in [0i64, 1] {
                let ok = run_case(&c, mode, d);
                assert!(ok.is_empty(), "{:?} mode {mode} delta {d}: {ok:?}", c.rule);
            }
            n += 1;
        }
    }
    assert!(n > 150, "ran {n} (rule, mode) cases");
    eprintln!("sdr rule cases: {n}");
}

/// Rules tested elsewhere (tests/sdr_extra.rs: levels and four-state conditions) and rules of the interfaces that are not through
/// the bar (docs/ref/onfi/wip/STATE.md): everything else must have a `Case` above.
const IN_EXTRA: &[Rule] = &[Rule::CtlX, Rule::DqX, Rule::Bus, Rule::OdtIface, Rule::OdtRtt];
/// Rules of the DDR interfaces: tested in tests/ddr2_rules.rs (ONFI-D1..D9, V8, V9; NV-DDR2 modes 0..10, NV-DDR3 modes 11, 12) and
/// tests/nvddr_rules.rs (ONFI-N1..N12, V10..V13 and the shared rules in NV-DDR); each of those files asserts its own coverage.
const IN_DDR_FILES: &[Rule] = &[
    Rule::Tdsc,
    Rule::Tdqsh,
    Rule::Tdqsl,
    Rule::TdsDq,
    Rule::TdhDq,
    Rule::DqWin,
    Rule::Twpre,
    Rule::Twpst,
    Rule::Twpsth,
    Rule::Tdbs,
    Rule::Tdqsd,
    Rule::Tdqsre,
    Rule::Tck,
    Rule::Tckh,
    Rule::Tckl,
    Rule::WrS,
    Rule::WrH,
    Rule::Tcad,
    Rule::Tdqss,
    Rule::Tdss,
    Rule::Tdsh,
    Rule::Twrck,
    Rule::Tckwr,
    Rule::NvRes,
    Rule::Tdqsck,
    Rule::Tdqsq,
    Rule::Tqh,
    Rule::Tdqshz,
];

#[test]
fn every_rule_has_a_case() {
    let covered: Vec<Rule> = cases().iter().map(|c| c.rule).collect();
    for r in Rule::ALL {
        let ok = covered.contains(r) || IN_EXTRA.contains(r) || IN_DDR_FILES.contains(r);
        assert!(ok, "rule {} ({:?}) has no negative / at-limit / ps-exact case", r.id(), r);
    }
    for r in IN_DDR_FILES {
        assert!(Rule::ALL.contains(r));
    }
}
