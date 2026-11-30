// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Picosecond-exact boundary scenarios of the LPDDR4 timing checker (the counterpart of the LPDDR5 `scenario.rs` boundary cases).
//!
//! Two CA commands are sampled on CK rising edges, so on a fixed-grid clock a separation is a multiple of tCK and a limit that is not (or a
//! limit one picosecond off) is never exercised. Each scenario here re-runs a case of `tests/chk` on a clock period `tck` (inside the latency
//! band of the speed class) with the limit L under test known to the bench (`common::with_exact`): the legal variant separates the two events by
//! exactly L ps (a checker limit of L + 1 ps reports it) and the bad variant by L - 1 ps (a checker limit of L - 1 ps misses it). The events sit
//! on the clock grid, so the first n - 1 clock periods between them are shortened by a few picoseconds in total (never the last one, so the clock
//! the device measures at the second event is `tck`). The expected boundaries come from the unmutated `Timings`.

mod common;
use common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;

#[path = "chk/core_c.rs"]
mod core_c;
#[path = "chk/data_c.rs"]
mod data_c;
#[path = "chk/power_c.rs"]
mod power_c;
#[path = "chk/refresh_c.rs"]
mod refresh_c;
#[path = "chk/train_c.rs"]
mod train_c;

/// The clock periods of the latency band of LPDDR4-3200 (1333 < f <= 1600 MHz) the scenarios may use.
const TCK_LO: i64 = 630;
const TCK_HI: i64 = 749;

fn all_cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(core_c::cases());
    v.extend(data_c::cases());
    v.extend(refresh_c::cases());
    v.extend(power_c::cases());
    v.extend(train_c::cases());
    v
}

/// How the limit L(tck) of a scenario is obtained.
#[derive(Clone, Copy)]
enum Lim {
    /// a timing.toml row (minimum side)
    Row(&'static str),
    /// the sum of rows (minimum side) plus `q` quarter clock periods (the distance between a CKE / CS pin edge, which sits a quarter period before
    /// its clock edge, and a clock edge)
    Sum(&'static [&'static str], i64),
    /// a limit that is a whole number of clocks (nCK): the bad variant shortens the first period by 1 ps
    Whole,
    /// a limit composed of clocks and picoseconds
    F(fn(i64) -> i64),
}

fn tm() -> lpddr4::spec::Timings {
    lpddr4::spec::Timings::new(3200, 16, 8)
}

impl Lim {
    fn eval(self, t: i64) -> i64 {
        match self {
            Lim::Row(r) => tm().min_ps(r, t),
            Lim::Sum(rs, q) => rs.iter().map(|r| tm().min_ps(r, t)).sum::<i64>() + q * (t / 4),
            Lim::Whole => 0,
            Lim::F(f) => f(t),
        }
    }
}

/// The latency band (Tables 100/101) of clock period `t`.
fn lat(t: i64) -> lpddr4::spec::Lat {
    lpddr4::spec::LAT_X16[lpddr4::spec::band_of_tck(t).unwrap()]
}

struct Ex {
    /// the mutation target this scenario is for (documentation; the mutation run decides)
    limit: &'static str,
    rule: Rule,
    case: &'static str,
    lim: Lim,
    /// the second event is a CKE edge placed to the picosecond (`gk`) instead of squeezed clock periods
    skew: bool,
}

/// The clock periods (inside the latency band) the scenario may run at, least squeeze per clock period first.
fn candidates(lim: Lim, skew: bool) -> Vec<i64> {
    if matches!(lim, Lim::Whole) {
        return vec![650, 660, 700];
    }
    let mut v: Vec<(i64, i64)> = Vec::new();
    for t in TCK_LO..=TCK_HI {
        let l = lim.eval(t);
        let n = (l + t - 1) / t;
        if n < 2 {
            continue;
        }
        let per = if skew { n * t - l } else { ((n * t - l) + n - 2) / (n - 1) };
        if per <= if skew { t * 4 / 5 } else { 30 } {
            v.push((per, t));
        }
    }
    v.sort();
    v.into_iter().map(|x| x.1).collect()
}

fn ex(limit: &'static str, rule: Rule, case: &'static str, lim: Lim) -> Ex {
    Ex { limit, rule, case, lim, skew: false }
}

fn exk(limit: &'static str, rule: Rule, case: &'static str, lim: Lim) -> Ex {
    Ex { limit, rule, case, lim, skew: true }
}

fn wtr(t: i64) -> i64 {
    (lat(t).wl_a as i64 + 1 + 8) * t + tm().min_ps("tWTR", t)
}
fn ap_rd(t: i64) -> i64 {
    lat(t).nrtp as i64 * t + tm().min_ps("tRPpb", t)
}
fn ap_wr(t: i64) -> i64 {
    (lat(t).wl_a as i64 + 1 + 8 + lat(t).nwr as i64) * t + tm().min_ps("tRPpb", t)
}

fn table() -> Vec<Ex> {
    use Lim::*;
    vec![
        ex("tRCD", tRCD, "ACT to RD", Row("tRCD")),
        ex("tRPpb", tRPpb, "PRE to ACT", Row("tRPpb")),
        ex("tRPab", tRPab, "PREA to ACT", Row("tRPab")),
        ex("tRAS", tRAS, "ACT to PRE", Row("tRAS")),
        ex("tRRD", tRRD, "ACT to ACT", Row("tRRD")),
        ex("tPPD", tPPD, "PRE to PRE", Row("tPPD")),
        ex("tCCD", tCCD, "RD to RD", Whole),
        ex("tCCDMW", tCCDMW, "MWR to MWR", Whole),
        ex("tRTP", tRTP, "RD to PRE", Row("tRTP")),
        ex("tWTR", tWTR, "WR to RD", F(wtr)),
        ex("tRTW", tRTW, "RD to WR", Whole),
        ex("AP(precharge)", ap_precharge, "RDA to ACT", F(ap_rd)),
        ex("AP(precharge)", ap_precharge, "WRA to ACT", F(ap_wr)),
        ex("tMRD", tMRD, "MRW to command", Row("tMRD")),
        ex("tMRW", tMRW, "MRW to MRW", Row("tMRW")),
        ex("tMRR", tMRR, "MRR to MRR", Row("tMRR")),
        ex("tZQCAL", tZQCAL, "ZQCal Start to Latch", Row("tZQCAL")),
        ex("tZQLAT", tZQLAT, "ZQCal Latch to command", Row("tZQLAT")),
        ex("tZQRESET", tZQRESET, "ZQ reset to command", Row("tZQRESET")),
        exk("tCMDCKE", tCMDCKE, "command to CKE low", Sum(&["tCMDCKE"], 1)),
        ex("tCKE", tCKE, "CKE low pulse", Row("tCKE")),
        ex("tCKELCK", tCKELCK, "clock stops after CKE low", Sum(&["tCKELCK"], -1)),
        exk("tCKCKEH", tCKCKEH, "clock restarts before CKE high", Sum(&["tCKCKEH"], 1)),
        ex("tCKELCS", tCKELCS, "CS changes after CKE low", Row("tCKELCS")),
        exk("tCSCKE", tCSCKE, "CS fall before CKE low (only reachable inside a command: cmd_seq fires with it)", Row("tCSCKE")),
        exk("tCSCKEH", tCSCKEH, "CS changes before CKE high", Row("tCSCKEH")),
        ex("tCKEHCS", tCKEHCS, "CS changes after CKE high (self refresh exit)", Row("tCKEHCS")),
        ex("tXP", tXP, "first command after power-down exit (tCKEHCS shadows the first command's CS)", Sum(&["tXP"], -1)),
        ex("tMRWCKEL", tMRWCKEL, "MRW to CKE low", Sum(&["tMRWCKEL"], 1)),
        exk("tZQCKE", tZQCKE, "ZQCal Start to CKE low", Sum(&["tZQCKE"], 1)),
        exk("tESCKE", tESCKE, "SRE to CKE low (tCMDCKE has the same limit)", Sum(&["tESCKE"], 1)),
        ex("tMRRI", tMRRI, "MRR after power-down exit", Sum(&["tXP", "tRCD", "tMRRI_add"], -1)),
        ex("tMRRI", tMRRI, "MPC RD DQ calibration after power-down exit", Sum(&["tXP", "tRCD", "tMRRI_add"], -1)),
        ex("tMPCWR", tMPCWR, "MPC WR FIFO after power-down exit", Sum(&["tXP", "tRCD", "tMPCWR_add"], -1)),
        ex("tRFCab", tRFCab, "REFab to ACT", Row("tRFCab")),
        ex("tRFCpb", tRFCpb, "REFpb to ACT of the bank", Row("tRFCpb")),
        ex("tpbR2pbR", tpbR2pbR, "REFpb to REFpb of another bank", Row("tpbR2pbR")),
    ]
}

/// Run the good and the bad variant of `c` at clock `tck` with limit `lim`; the list of mismatches (empty = the scenario is exact).
fn run(c: &Case, lim: Lim, tck: i64) -> Vec<String> {
    let mut out = Vec::new();
    with_exact(tck, move |t| lim.eval(t), || {
        let mut base: Vec<Rule> = c.base.to_vec();
        base.sort();
        let good = (c.f)(false);
        if good != base {
            out.push(format!("tck {tck} / {}: at-limit variant reported {good:?}, expected {base:?}", c.name));
        }
        let mut exp: Vec<Rule> = c.exp.to_vec();
        exp.sort();
        let bad = (c.f)(true);
        if bad != exp {
            out.push(format!("tck {tck} / {}: one picosecond inside the limit reported {bad:?}, expected {exp:?}", c.name));
        }
    });
    out
}

/// The first clock period at which the scenario is exact, or the mismatches of every candidate.
fn first_exact(label: &str, c: &Case, lim: Lim, skew: bool) -> Result<i64, String> {
    let mut all = Vec::new();
    for t in candidates(lim, skew) {
        let m = run(c, lim, t);
        if m.is_empty() {
            return Ok(t);
        }
        all.extend(m);
    }
    all.truncate(4);
    Err(format!("{label}: no clock period gives an exact scenario (first candidates):\n  {}", all.join("\n  ")))
}

// ---- scenarios of their own (the chk case cannot place the squeeze, or the limit is a sum of two limits)

/// tFAW = 4 x tRRD at LPDDR4-3200: the five ACTs each sit exactly tRRD after the previous one (every gap squeezed to tRRD), so the window of the
/// first to the fifth is exactly tFAW; the bad variant shortens the last gap, which breaks tRRD and tFAW together.
fn faw_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let t = b.tck as i64;
    let rrd_ps = b.lim("tRRD");
    assert_eq!(4 * rrd_ps, b.lim("tFAW"), "the scenario assumes tFAW = 4 x tRRD");
    let rrd = b.lim_ck("tRRD");
    let mut s = b.open(0, 1);
    for i in 1..5 {
        gl(rrd, rrd_ps, bad && i == 4);
        s = b.cmd_at(0, &act(i, 1), s + rrd);
    }
    let _ = t;
    b.finish(60)
}

fn own() -> Vec<(&'static str, Lim, Case)> {
    vec![("tFAW", Lim::Row("tFAW"), case(tFAW, "fifth ACT exactly tFAW after the first", &[], &[tRRD, tFAW], faw_case))]
}

#[test]
fn exact_scenarios() {
    let cases = all_cases();
    let mut fail = Vec::new();
    for e in table() {
        let c = cases.iter().find(|c| c.rule == e.rule && c.name == e.case).unwrap_or_else(|| panic!("no case {:?} / {}", e.rule, e.case));
        if let Err(m) = first_exact(e.limit, c, e.lim, e.skew) {
            fail.push(m);
        }
    }
    for (label, lim, c) in own() {
        if let Err(m) = first_exact(label, &c, lim, false) {
            fail.push(m);
        }
    }
    assert!(fail.is_empty(), "\n{}", fail.join("\n"));
}
