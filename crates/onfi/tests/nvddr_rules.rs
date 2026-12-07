// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR rule tests: for every rule and every timing mode (0..5), one scenario in which exactly one gap is moved:
//!   limit - 1 ps -> the checker reports exactly that rule (plus documented shadows)   [negative, ps-exact]
//!   limit        -> no violation                                                       [at-limit, ps-exact]
//!   limit + 1 ps -> no violation
//! A device-side rule uses an injected `DevFault` (one picosecond past the limit, at it, one inside it).
//!
//! The host clock period is the mode's nominal period + 2 ps (legal: slower than nominal, faster than the previous mode) so that the
//! relative limits (0.43 tCK, 0.2 tCK ...) are not integers by luck and the pulse-shape cases have room. Latency rules measured from a
//! clock edge (tCAD, tWB, tADL, tWHR, tRHW) are landed on their target by stretching the clock cycles in between by a few ps
//! (`Host::nv_exact`), with the host period chosen as target / k inside the mode's window; where no k puts that period in the window
//! (the mode's window is less than 25 % wide) the (rule, mode) pair is reported as not applicable.

use onfi::cfg::{Cfg, DevFault};
use onfi::checker::{ChkCfg, Rule};
use onfi::host::{Host, Knobs};
use onfi::spec::{Iface, NVDDR_TCK_PS, Timing};

type Scn = fn(&mut Host);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// minimum side of a limit (negative knob violates)
    Min,
    /// maximum side of a limit (negative knob violates)
    Max,
    /// latency from a clock edge: host period chosen per delta, exact landing
    Latency(&'static str, bool),
    /// latency from a clock edge to a limit "defined here" (tCCS, 500 ns): the limit in ps
    Fixed(u64),
}

struct Case {
    rule: Rule,
    knob: Option<Rule>,
    fault: DevFault,
    run: Scn,
    shadow: &'static [Rule],
    kinds: &'static [Kind],
    /// min_mode: the case needs this timing mode or a later one
    min_mode: u32,
    /// the target asks for tCADs (slow) instead of tCADf
    slow: bool,
}

fn window(mode: u32) -> (u64, u64) {
    let lo = NVDDR_TCK_PS[mode as usize];
    let hi = if mode == 0 { 400_000 } else { NVDDR_TCK_PS[mode as usize - 1] };
    (lo, hi)
}

fn setup(mode: u32, per: u64) -> Host {
    setup_cad(mode, per, false)
}

fn setup_cad(mode: u32, per: u64, slow: bool) -> Host {
    let chk = ChkCfg { host_period: Some(per), cad_slow: slow, ..Default::default() };
    let mut h = Host::new(Cfg::new(), chk, Knobs::default());
    h.nv_per = Some(per);
    h.cad_slow = slow;
    h.ce_low_now();
    h.reset(0xFF);
    h.select_mode(Iface::NvDdr, mode);
    h.idle(1_000_000);
    h.finish();
    assert!(h.violations().is_empty(), "setup violated: {:?}", h.sim.chk.violations());
    h
}

fn run_with(c: &Case, mode: u32, per: u64, delta: i64, max: bool, exact: bool) -> Vec<Rule> {
    let mut h = setup_cad(mode, per, c.slow);
    h.stretch = false;
    h.nv_clk_max = max;
    h.nv_exact = exact;
    if let Some(k) = c.knob {
        h.k = Knobs::default().with(k, delta);
    }
    if c.fault != DevFault::None {
        h.sim.dev.nand.cfg.fault = c.fault;
        h.sim.dev.nand.cfg.fault_ps = 1;
        h.sim.dev.nand.cfg.fault_sub = if delta < 0 { 0 } else { delta as u64 + 1 };
    }
    (c.run)(&mut h);
    h.settle();
    h.rules_seen()
}

fn reselect(h: &mut Host) {
    h.ce_high();
    h.idle(100_000);
    h.ce_low_now();
}

fn status(h: &mut Host) {
    reselect(h);
    h.cmd(0x70);
    h.dout(1);
    h.ce_high();
}

fn read_id(h: &mut Host) {
    reselect(h);
    h.cmd(0x90);
    h.addr(0x20);
    h.dout(4);
    h.ce_high();
}

fn read_page(h: &mut Host) {
    reselect(h);
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.wait_ready();
    h.dout(8);
    h.ce_high();
}

fn prog(h: &mut Host) {
    reselect(h);
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din_burst(&[0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6, 0x17, 0x28]);
    h.cmd(0xFF);
    h.wait_ready();
}

fn latch_ce(h: &mut Host) {
    reselect(h);
    h.cmd(0x70);
    h.ce_high();
}

fn ce_cycle(h: &mut Host) {
    reselect(h);
    h.cmd(0x70);
    h.ce_high();
    h.ce_low();
    h.cmd(0x70);
    h.dout(1);
}

fn cad(h: &mut Host) {
    reselect(h);
    h.cmd(0x70);
    h.cmd(0x70);
}

fn twb(h: &mut Host) {
    reselect(h);
    h.cmd(0xFF);
    h.cmd(0x70);
    h.wait_ready();
}

fn adl(h: &mut Host) {
    reselect(h);
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din_burst(&[0xAA, 0xBB]);
    h.cmd(0xFF);
    h.wait_ready();
}

fn whr(h: &mut Host) {
    reselect(h);
    h.cmd(0x70);
    h.dout(1);
    h.ce_high();
}

fn rhw(h: &mut Host) {
    reselect(h);
    h.cmd(0x70);
    h.dout(1);
    h.cmd(0x70);
}

fn ce_long_din(h: &mut Host) {
    // CE_n is a don't care during data input: the burst resumes after a deselect of more than 1 us (tCS3 applies)
    reselect(h);
    h.cmd(0x80);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.din_burst(&[0x11, 0x22]);
    h.ce_high();
    h.idle(2_000_000);
    h.ce_low();
    h.din_burst(&[0x33, 0x44]);
    h.cmd(0xFF);
    h.wait_ready();
}

fn wp_cmd(h: &mut Host) {
    reselect(h);
    h.wp(false);
    h.cmd(0x70);
    h.wp(true);
    h.cmd(0x70);
    h.ce_high();
}

fn itc(h: &mut Host) {
    reselect(h);
    // Set Features of the interface the target already runs: the next cycle may start tITC after the burst
    let m = h.mode as u8;
    h.set_features_nowait(0x01, [(m & 0x0F) | 0x10 | (((m >> 4) & 1) << 7), 0, 0, 0]);
    h.cmd(0x70);
    h.wait_ready();
    h.ce_high();
}

fn ccs(h: &mut Host) {
    reselect(h);
    h.cmd(0x05);
    h.addr(0);
    h.addr(0);
    h.cmd(0xE0);
    h.dout(1);
    h.ce_high();
}

fn rr(h: &mut Host) {
    reselect(h);
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    // no wait: the host knows when the target becomes ready and starts the data output tRR after that instant
    h.dout(2);
    h.ce_high();
}

fn busy_cmd(h: &mut Host) {
    reselect(h);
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
    reselect(h);
    h.cmd(0x00);
    for b in [0u8, 0, 0, 0, 0] {
        h.addr(b);
    }
    h.cmd(0x30);
    h.wait_ready();
    h.cmd(0x00);
}

const NONE: &[Rule] = &[];
const MIN: &[Kind] = &[Kind::Min];
const FIXED_CCS: &[Kind] = &[Kind::Fixed(500_000)];
const BOTH: &[Kind] = &[Kind::Min, Kind::Max];

fn cases() -> Vec<Case> {
    let k = |rule: Rule, run: Scn, kinds: &'static [Kind]| Case { rule, knob: Some(rule), fault: DevFault::None, run, shadow: NONE, kinds, min_mode: 0, slow: false };
    let f = |rule: Rule, fault: DevFault, run: Scn| Case { rule, knob: None, fault, run, shadow: NONE, kinds: MIN, min_mode: 0, slow: false };
    let lat = |rule: Rule, run: Scn, lim: &'static str, max: bool| -> Case {
        let kinds: &'static [Kind] = Box::leak(vec![Kind::Latency(lim, max)].into_boxed_slice());
        Case { rule, knob: Some(rule), fault: DevFault::None, run, shadow: NONE, kinds, min_mode: 0, slow: lim == "tCADs" }
    };
    vec![
        k(Rule::Tck, status, BOTH),
        k(Rule::Tckh, status, BOTH),
        k(Rule::Tckl, status, BOTH),
        k(Rule::WrS, status, MIN),
        k(Rule::WrH, status, MIN),
        k(Rule::Tcls, read_id, MIN),
        k(Rule::Tclh, read_id, MIN),
        k(Rule::Tals, read_id, MIN),
        k(Rule::Talh, read_id, MIN),
        k(Rule::Tds, read_id, MIN),
        k(Rule::Tdh, read_id, MIN),
        k(Rule::Tch, latch_ce, MIN),
        k(Rule::Tcs, ce_cycle, MIN),
        k(Rule::Tcs3, ce_long_din, MIN),
        k(Rule::Tceh, ce_cycle, MIN),
        k(Rule::Tdqss, prog, BOTH),
        k(Rule::Tdsh, prog, MIN),
        k(Rule::Tdss, prog, MIN),
        k(Rule::Tdqsh, prog, BOTH),
        k(Rule::Tdqsl, prog, BOTH),
        k(Rule::Tdsc, prog, MIN),
        k(Rule::TdsDq, prog, MIN),
        k(Rule::TdhDq, prog, MIN),
        k(Rule::Twpre, prog, MIN),
        k(Rule::Twpst, prog, MIN),
        f(Rule::Tdqsd, DevFault::TdqsdLate, read_id),
        f(Rule::Tdqsck, DevFault::TdqsckLate, read_id),
        f(Rule::Tdqsck, DevFault::TdqsckLate, read_page),
        f(Rule::Tdqsck, DevFault::TdqsckEarly, read_id),
        f(Rule::Tdqsq, DevFault::TdqsqLate, read_id),
        f(Rule::Tqh, DevFault::TqhEarly, read_id),
        f(Rule::Tdqshz, DevFault::TdqshzLate, read_id),
        lat(Rule::Tcad, cad, "tCADf", false),
        lat(Rule::Tcad, cad, "tCADs", false),
        lat(Rule::Twb, twb, "tWB", true),
        lat(Rule::Tadl, adl, "tADL", false),
        lat(Rule::Twhr, whr, "tWHR", false),
        lat(Rule::Trhw, rhw, "tRHW", false),
        Case { rule: Rule::Tccs, knob: Some(Rule::Tccs), fault: DevFault::None, run: ccs, shadow: NONE, kinds: FIXED_CCS, min_mode: 0, slow: false },
    ]
}

/// Host period for a latency `total` (ps) in `mode`: total / k inside the mode's window for some k.
fn period_for(mode: u32, total: u64) -> Option<u64> {
    let (lo, hi) = window(mode);
    let strict = (1..=400u64).map(|k| (total + k / 2) / k).find(|&p| p >= lo && p < hi);
    // otherwise a period at the edge of the window whose k cycles the host can stretch (nv_exact: 250 ps per cycle, inside tJIT(per))
    // to total / k: ONFI 5.2 Table 4-74 gives every cycle tCK(abs) = tCK(avg) + tJIT(per), so a cycle may be longer than the window.
    strict.or_else(|| (1..=400u64).find_map(|k| {
        let p = (total + k / 2) / k;
        let c = p.clamp(lo, hi - 1);
        (c.abs_diff(p) <= 250).then_some(c)
    }))
}

/// Host period for the tWRCK case: the W/R_n fall 20 ns before the data output edge must clear every CLK rising edge by tCALS / tCALH.
fn period_wrck(mode: u32) -> u64 {
    let t = Timing::new(Iface::NvDdr, mode);
    let (cs, ch) = (t.min("tCALS"), t.min("tCALH"));
    let wr = t.min("tWRCK");
    let (lo, hi) = window(mode);
    (lo..hi.min(lo + 60_000)).step_by(250).find(|&p| {
        // rising edges at rd - j * p; the fall at rd - g must clear each by tCALS before it and tCALH after it
        (1..=20u64).all(|j| [wr - 1, wr, wr + 1].iter().all(|&g| !(g + cs > j * p && g < j * p + ch)))
    }).unwrap_or(lo + 2)
}

#[test]
fn nvddr_every_rule_every_mode_ps_exact() {
    let mut n = 0;
    let mut na: Vec<String> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for c in cases() {
        for mode in 0..6u32 {
            if mode < c.min_mode {
                continue;
            }
            for &kind in c.kinds {
                let t = Timing::new(Iface::NvDdr, mode);
                let max = kind == Kind::Max;
                // tRHW (100 ns) is never the binding gap in mode 0: tCKWR (2 clocks of >= 50 ns) already keeps the next cycle that far out
                if c.rule == Rule::Trhw && mode == 0 {
                    na.push(format!("{:?} mode {mode} (tCKWR governs)", c.rule));
                    continue;
                }
                let mut pers = [0u64; 3];
                let mut ok = true;
                for (i, d) in [-1i64, 0, 1].iter().enumerate() {
                    pers[i] = match kind {
                        Kind::Fixed(l) => match period_for(mode, (l as i64 + *d) as u64) {
                            Some(p) => p,
                            None => {
                                ok = false;
                                0
                            }
                        },
                        Kind::Latency(lim, mx) => {
                            let l = if mx { t.max(lim) } else { t.min(lim) } as i64;
                            match period_for(mode, (l + *d) as u64) {
                                Some(p) => p,
                                None => {
                                    ok = false;
                                    0
                                }
                            }
                        }
                        _ => NVDDR_TCK_PS[mode as usize] + 2,
                    };
                }
                if !ok {
                    na.push(format!("{:?} mode {mode}", c.rule));
                    continue;
                }
                let exact = matches!(kind, Kind::Latency(..) | Kind::Fixed(_));
                let got = run_with(&c, mode, pers[0], -1, max, exact);
                let mut want = vec![c.rule];
                want.extend_from_slice(c.shadow);
                want.sort();
                want.dedup();
                if got != want {
                    bad.push(format!("{:?} {kind:?} mode {mode}: limit - 1 ps -> {got:?}, want {want:?}", c.rule));
                }
                for (i, d) in [0i64, 1].iter().enumerate() {
                    let ok = run_with(&c, mode, pers[i + 1], *d, max, exact);
                    if !ok.is_empty() {
                        bad.push(format!("{:?} {kind:?} mode {mode} delta {d}: {ok:?}", c.rule));
                    }
                }
                n += 1;
            }
        }
    }
    eprintln!("nvddr rule cases: {n}; not applicable (no clock period in the mode's window): {na:?}");
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
    assert!(n > 150, "ran {n} (rule, mode, side) cases");
}

/// Latencies anchored on an asynchronous event (tWW: WP_n change, tITC: the last DQS edge of Set Features, tRR: R/B_n rising) are
/// measured to a clock edge whose phase the event does not know. The host re-plans the cycles before the target edge so that one lands
/// exactly on the target (`nv_exact`, each cycle within 300 ps of the period), which works when the gap is close to a whole number of
/// clock periods: the clock period is searched inside the mode's window until limit - 1 ps violates exactly its rule while limit and
/// limit + 1 ps are clean. The three results of one period are all required.
#[test]
fn nvddr_async_anchored_latencies_ps_exact() {
    let list: [(Rule, Scn); 3] = [(Rule::Tww, wp_cmd), (Rule::Titc, itc), (Rule::Trr, rr)];
    let mut bad: Vec<String> = Vec::new();
    let mut n = 0;
    for (rule, run) in list {
        for mode in 0..6u32 {
            let c = Case { rule, knob: Some(rule), fault: DevFault::None, run, shadow: NONE, kinds: MIN, min_mode: 0, slow: false };
            let (lo, hi) = window(mode);
            let step = ((hi - lo) / 400).max(1);
            let mut found = None;
            let mut p = lo + 2;
            while p < hi && found.is_none() {
                let neg = run_with(&c, mode, p, -1, false, true);
                if neg == vec![rule] && run_with(&c, mode, p, 0, false, true).is_empty() && run_with(&c, mode, p, 1, false, true).is_empty() {
                    found = Some(p);
                }
                p += step;
            }
            match found {
                Some(p) => {
                    eprintln!("{rule:?} mode {mode}: ps-exact at clock period {p} ps");
                    n += 1;
                }
                None => bad.push(format!("{rule:?} mode {mode}: no clock period in [{lo}, {hi}) lands an edge on the limit")),
            }
        }
    }
    assert!(bad.is_empty(), "{} failures:\n{}", bad.len(), bad.join("\n"));
    assert_eq!(n, 18);
}

/// A status read issued while the array is busy (after a 30h confirm) still samples SR[6] = 0: the tRR start of a data read that does not wait
/// for R/B_n must not delay a Read Status.
#[test]
fn nvddr_status_during_busy_sees_busy() {
    for mode in 0..6u32 {
        let per = NVDDR_TCK_PS[mode as usize] + 2;
        let mut h = setup(mode, per);
        reselect(&mut h);
        h.cmd(0x00);
        for b in [0u8, 0, 0, 0, 0] {
            h.addr(b);
        }
        h.cmd(0x30);
        h.cmd(0x70);
        let sr = h.dout(1)[0];
        let rise = h.sim.dev.nand.busy.map(|b| b.rise);
        assert_eq!(sr & 0x40, 0, "mode {mode}: SR = {sr:#04x}, R/B_n high {rise:?}, now {}", h.sim.now);
        assert!(rise.is_some_and(|r| r > h.sim.now), "mode {mode}: the status read ended after R/B_n rose");
        h.settle();
        assert!(h.rules_seen().is_empty(), "mode {mode}: {:?}", h.rules_seen());
    }
}

#[test]
fn nvddr_busy_cmd() {
    for mode in 0..6u32 {
        let per = NVDDR_TCK_PS[mode as usize] + 2;
        let mut h = setup(mode, per);
        busy_cmd(&mut h);
        h.settle();
        assert_eq!(h.rules_seen(), vec![Rule::BusyCmd], "mode {mode}");
        let mut h = setup(mode, per);
        busy_cmd_ok(&mut h);
        h.settle();
        assert!(h.rules_seen().is_empty(), "mode {mode}: {:?}", h.rules_seen());
    }
}

/// tCKWR is counted in clocks: W/R_n sampled high one clock early is a violation, on time and later are not.
#[test]
fn nvddr_tckwr_clock_count() {
    for mode in 0..6u32 {
        let per = NVDDR_TCK_PS[mode as usize] + 2;
        // a W/R_n that rises one clock early (also before the last CLK falling edge in modes 0..2) is ONFI-N11 and nothing else: the target is
        // not blamed (ONFI-V10) for the falling-edge DQS item the host cut off
        for d in [-1i64, 0, 1] {
            let mut h = setup(mode, per);
            h.k = Knobs::default().with(Rule::Tckwr, d);
            status(&mut h);
            h.settle();
            let got = h.rules_seen();
            if d < 0 {
                assert_eq!(got, vec![Rule::Tckwr], "mode {mode}: {:?}", h.sim.chk.violations());
            } else {
                assert!(got.is_empty(), "mode {mode} delta {d}: {got:?}");
            }
        }
    }
}

/// tWRCK: W/R_n falls tWRCK (+ knob) before the first data output edge, at a clock period that keeps the fall clear of the CLK edges.
#[test]
fn nvddr_twrck() {
    for mode in 0..6u32 {
        let per = period_wrck(mode);
        for (d, want) in [(-1i64, vec![Rule::Twrck]), (0, vec![]), (1, vec![])] {
            let mut h = setup(mode, per);
            h.k = Knobs::default().with(Rule::Twrck, d);
            status(&mut h);
            h.settle();
            assert_eq!(h.rules_seen(), want, "mode {mode} period {per} delta {d}");
        }
    }
}

/// A reserved bus state (CLE xor ALE with W/R_n low) at a CLK rising edge; the legal neighbour (bus driving, 00 / W/R_n low) is clean.
#[test]
fn nvddr_reserved_bus_state() {
    for mode in 0..6u32 {
        let per = NVDDR_TCK_PS[mode as usize] + 2;
        for (cle, ale, want) in [(true, false, vec![Rule::NvRes]), (false, true, vec![Rule::NvRes]), (false, false, vec![])] {
            let mut h = setup(mode, per);
            reselect(&mut h);
            h.cmd(0x70);
            h.finish();
            h.idle(10 * per);
            let t = h.sim.now + 3 * per;
            h.sim.set(t, move |p| {
                p.re_n = false;
                p.cle = cle;
                p.ale = ale;
            });
            h.idle(3 * per);
            let t = h.sim.now;
            h.sim.set(t, |p| {
                p.cle = false;
                p.ale = false;
            });
            h.idle(3 * per);
            let t = h.sim.now;
            h.sim.set(t, |p| p.re_n = true);
            h.idle(20 * per);
            h.settle();
            let got: Vec<Rule> = h.rules_seen().into_iter().filter(|r| *r == Rule::NvRes).collect();
            assert_eq!(got, want, "mode {mode} cle {cle} ale {ale}");
        }
    }
}

#[test]
fn nvddr_rules_all_covered() {
    let covered: Vec<Rule> = cases().iter().map(|c| c.rule).collect();
    let extra = [Rule::Tckwr, Rule::Twrck, Rule::NvRes, Rule::BusyCmd];
    for r in [
        Rule::Tck, Rule::Tckh, Rule::Tckl, Rule::WrS, Rule::WrH, Rule::Tcad, Rule::Tdqss, Rule::Tdss, Rule::Tdsh, Rule::Twrck, Rule::Tckwr, Rule::NvRes,
        Rule::Tdqsck, Rule::Tdqsq, Rule::Tqh, Rule::Tdqshz,
    ] {
        assert!(covered.contains(&r) || extra.contains(&r), "{:?} has no NV-DDR case", r);
    }
}
