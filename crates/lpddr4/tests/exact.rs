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

#[path = "chk/cbt2_c.rs"]
mod cbt2_c;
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
    v.extend(cbt2_c::cases());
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
    /// two rows of a scenario that places both itself (`gl`): the clock must suit both
    Two(&'static str, &'static str),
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
            Lim::Two(a, _) => tm().min_ps(a, t),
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
        let per_of = |l: i64| {
            let n = (l + t - 1) / t;
            if n < 2 { i64::MAX } else if skew { n * t - l } else { ((n * t - l) + n - 2) / (n - 1) }
        };
        let per = match lim {
            Lim::Two(a, b) => per_of(tm().min_ps(a, t)).max(per_of(tm().min_ps(b, t))),
            _ => per_of(lim.eval(t)),
        };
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

fn rtrrd(t: i64) -> i64 {
    let dq = (tm().max_ps("tDQSCK", t) + t - 1) / t;
    (lat(t).rl as i64 + dq + 8) * t + tm().min_ps("tRTRRD_add", t).max(8 * t)
}
fn wrwtr_fifo(t: i64) -> i64 {
    let td = (tm().max_ps("tDQSS", t) + t - 1) / t;
    (lat(t).wl_a as i64 + 8 + td) * t + tm().min_ps("tWRWTR_add", t).max(8 * t)
}

fn wr_pre(t: i64) -> i64 {
    (lat(t).wl_a as i64 + 1 + 8) * t + tm().min_ps("tWR", t)
}
fn vrcg_en(t: i64) -> i64 {
    tm().max_ps("tVRCG_ENABLE", t)
}
fn vrcg_dis(t: i64) -> i64 {
    tm().max_ps("tVRCG_DISABLE", t)
}

/// CBT mode 2: the distance from a CS sample to the CKE high that ends training, up to a quarter period before the clock edge (CKE sits there):
/// the end of the asynchronous read data (tADR(max) + tAD2DQ7(min) + tADSPW(min) + tDQ7SH(min)) + tCBTRTW.
fn cbtrtw(t: i64) -> i64 {
    tm().max_ps("tADR", t) + tm().min_ps("tAD2DQ7", t) + tm().min_ps("tADSPW", t) + tm().min_ps("tDQ7SH", t) + tm().min_ps("tCBTRTW", t) + t / 4
}

fn vref_long_gate(t: i64) -> i64 {
    tm().max_ps("tVREFCA_LONG", t) - t / 4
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
        ex("tCKPRECS", tCKPRECS, "clock valid before CS high", Sum(&["tCKPRECS_add", "tXP"], 0)),
        exk("tCKPSTCS", tCKPSTCS, "clock valid after CS high", Sum(&["tCKPSTCS"], 1)),
        ex("tCACD_m2", tCACD, "CA training command to CA training command (mode 2)", Row("tCACD_m2")),
        exk("tCBTRTW", tCBTRTW, "CKE high after the read data of a CA sample", F(cbtrtw)),
        ex("tVREFCA_LONG", cbt_mode, "MRW leaving training before tVREFCA_LONG after CKE high", F(vref_long_gate)),
        ex("TdIVW_total", TdIVW, "DQ transition inside the data valid window", Whole),
        ex("tWR", tWR, "WR to PRE", F(wr_pre)),
        ex("tXSR", tXSR, "SRX to ACT", Sum(&["tRFCab", "tXSR_base"], 0)),
        ex("tXSR_abort", tXSR_abort, "SRX to ACT after self refresh abort", Sum(&["tRFCpb", "tXSR_abort_add"], 0)),
        ex("tFC_Short", tFC, "FSP switch, same VREF(CA)", Row("tFC_Short")),
        ex("tFC_Middle", tFC, "FSP switch, two VREF(CA) steps", Row("tFC_Middle")),
        ex("tFC_Long", tFC, "FSP switch, VREF(CA) range change", Row("tFC_Long")),
        ex("tXCBT_Short", tXCBT, "leave training, same VREF(CA)", Row("tXCBT_Short")),
        ex("tXCBT_Middle", tXCBT, "leave training, two VREF(CA) steps", Row("tXCBT_Middle")),
        ex("tXCBT_Long", tXCBT, "leave training, VREF(CA) range change", Row("tXCBT_Long")),
        ex("tVRCG_ENABLE", tVRCG, "VRCG enable", F(vrcg_en)),
        ex("tVRCG_DISABLE", tVRCG, "VRCG disable", F(vrcg_dis)),
        ex("tOSCO", tOSCO, "MRR of MR18 after Stop DQS Osc", Row("tOSCO")),
        ex("tRTRRD", tRTRRD, "RD DQ calibration to READ", F(rtrrd)),
        ex("tRTRRD", tRTRRD, "READ to RD DQ calibration", F(rtrrd)),
        ex("tWRWTR", tWRWTR, "WRITE to MPC WR FIFO", F(wrwtr_fifo)),
        ex("tWRWTR", tWRWTR, "WRITE to RD DQ calibration", F(wtr)),
        ex("tRFMab", tRFMab, "RFMab to ACT", Row("tRFMab")),
        ex("tRFMpb", tRFMpb, "RFMpb to ACT of the bank", Row("tRFMpb")),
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

/// tRC = tRAS + tRPpb, and it can only be violated together with one of them: ACT, PRE exactly tRAS later, ACT exactly tRPpb after the PRE
/// (tRC exactly). The bad variant shortens the PRE-to-ACT gap by 1 ps, so tRPpb and tRC fire together.
fn rc_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let (ras_ps, rp_ps) = (b.lim("tRAS"), b.lim("tRPpb"));
    let (ras, rp) = (b.lim_ck("tRAS"), b.lim_ck("tRPpb"));
    let a = b.open(0, 1);
    let p = b.cmd_at(0, &pre(0), a + gl(ras, ras_ps, false));
    b.cmd_at(0, &act(0, 2), p + gl(rp, rp_ps, bad));
    b.finish(60)
}

/// tSR: SRE, CKE low, CKE high, SRX exactly tSR after the SRE. tSR is shadowed by tESCKE + tCKE + tCKEHCS (they total more than tSR at every clock of
/// the band), so tCKEHCS fires with it at the limit; the case checks the whole set: a limit of tSR + 1 ps or + 1 clock adds tSR to the at-limit
/// set, a limit of tSR - 1 ps loses it from the bad one.
fn sr_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let (l, n) = (b.lim("tSR"), b.lim_ck("tSR"));
    let s = b.cmd(0, &sre());
    let at = s + gl(n, l, bad);
    b.idle_to(s + 4);
    b.pd(0, 14, None, 0);
    b.cmd_at(0, &srx(), at);
    b.finish(500)
}

/// tINIT4: five clock periods before CKE high, as an edge count and as a time. Three stretched periods make the time (5 x the last period) long
/// enough with only four edges, so the time branch alone decides; CKE rises exactly 5 x tCK after the first edge (bad: 1 ps earlier).
fn init4_case(bad: bool) -> Vec<Rule> {
    let mut b = Bench::new(3200, 8, 1);
    let t = b.tck as i64;
    let d = t / 12 + 6;
    let s = 3 * d - t / 4;
    assert!(s > 0 && d < 70);
    squeeze_next(&[0, -d, -d, -d]);
    skew_next(s + bad as i64, true);
    b.power_up_with(&InitKnobs { clk_cycles: 5, ..InitKnobs::default() });
    b.finish(5)
}

/// tINIT5: CKE high to the first MRW. A calibration pass measures the distance of the nominal run, the real run puts CKE high exactly tINIT5 before
/// the MRW's clock edge (bad: 1 ps later).
fn init5_case(bad: bool) -> Vec<Rule> {
    let run = |n: u64, skew: Option<i64>| {
        let mut b = Bench::new(3200, 8, 1);
        if let Some(s) = skew {
            skew_next(s, true);
        }
        b.power_up_with(&InitKnobs { t5_cycles: Some(n), ..InitKnobs::default() });
        let stamp = b.mrw_wait(0, 1, 0);
        let d = b.edge(stamp) as i64 - b.cke_high_ps() as i64;
        (b, d)
    };
    let t = Bench::new(3200, 8, 1).tck as i64;
    let l = tm().min_ps("tINIT5", t);
    let (_, d0) = run(3000, None);
    let n = 3000 + ((l - d0 + t - 1) / t).max(0) as u64;
    let (_, d1) = run(n, None);
    let (mut b, _) = run(n, Some(-(d1 - l + bad as i64)));
    b.finish(5)
}

/// tCKFSPE: the first edge of the new clock period comes exactly tCKFSPE after the FSP-switch MRW (the periods before it are squeezed).
fn ckfspe_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let (t, t2) = (b.tck as i64, 938);
    let l = tm().min_ps("tCKFSPE", t2);
    let k = ((l - t2 + t - 1) / t) as u64;
    let s = b.cmd(0, &mrw(13, 0x80));
    squeeze_next(&spread(k as i64 * t + t2 - l + bad as i64, k));
    b.idle_to(s + k);
    b.set_tck(t2 as u64);
    b.idle(400);
    b.finish(10)
}

/// tCKFSPX: the first command after a clock frequency change sits exactly tCKFSPX after the first edge of the new period.
fn ckfspx_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.idle(10);
    let t2 = 938;
    b.set_tck(t2 as u64);
    b.idle(1);
    let l = tm().min_ps("tCKFSPX", t2);
    let n = ((l + t2 - 1) / t2) as u64;
    let mut v = vec![0];
    v.extend(spread(n as i64 * t2 - l + bad as i64, n - 1));
    squeeze_next(&v);
    let at = b.now() + n;
    b.cmd_at(0, &pre(0), at);
    b.finish(10)
}

/// tRAS(max) (9 x tREFI here): the row is closed by a PRE whose edge is exactly the limit after the ACT (the check is strict: a PRE 1 ps later is late).
fn ras_max_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    for _ in 0..8 {
        let s = b.cmd(0, &refab());
        let n = b.lim_ck("tRFCab");
        b.idle_to(s + n);
    }
    let a = b.open(0, 1);
    let lim = (9 * b.lim_max("tREFI")).min(b.lim_max("tRAS(max)"));
    let t = b.tck as i64;
    let n = ((lim + 1 + t - 1) / t) as u64;
    squeeze_next(&spread(n as i64 * t - lim - bad as i64, n - 1));
    b.cmd_at(0, &pre(0), a + n);
    b.finish(60)
}

/// Write leveling: the first DQS_t edge exactly `name` after the MRW that enters the mode. A DQS edge on a clock edge would break tWLS / tWLH, so
/// the clock edges after the MRW are squeezed (a few ps each, 1/2 tCK in all) until the DQS edge falls in the middle of a clock cycle.
fn wl_exact(name: &str, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = train_c::wl_enter(&mut b);
    let (l, tck) = (b.lim(name), b.tck as i64);
    let sq = (tck / 2 - l % tck).rem_euclid(tck);
    squeeze_next(&spread(sq, (l / tck - 1) as u64));
    let t = b.edge(s) + l as u64 - bad as u64;
    train_c::wl_pulse(&mut b, t);
    b.idle_until_ps(t + 4000);
    b.finish(2)
}
fn wlmrd_case(bad: bool) -> Vec<Rule> {
    wl_exact("tWLMRD", bad)
}
fn wldqsen_case(bad: bool) -> Vec<Rule> {
    wl_exact("tWLDQSEN", bad)
}

/// tREFI(postpone) counts refresh units (REFab = 8, REFpb = 1): seven REFpb make the debt of the ninth interval 8 x 9 - 7 = 65 units, one above
/// the limit of 64, which a limit of 65 would miss.
fn postpone_pb_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let gap = b.lim_ck("tRFCpb").max(b.lim_ck("tpbR2pbR"));
    let mut s = b.cmd(0, &refpb(0));
    for k in 1..7 {
        s = b.cmd_at(0, &refpb(k), s + gap);
    }
    let target = b.cke_high_ps() + 9 * b.lim_max("tREFI") as u64;
    while b.t < target - 2 * b.tck + if bad { 4 * b.tck } else { 0 } {
        b.idle(1);
    }
    b.finish(1)
}

/// tREFI(burst): 16 REFab are 128 units, a 17th unit (one REFpb) is over the limit, which a limit of 129 would miss.
fn burst_pb_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let rfc = b.lim_ck("tRFCab");
    let mut s = b.cmd(0, &refab());
    for _ in 1..16 {
        s = b.cmd_at(0, &refab(), s + rfc);
    }
    if bad {
        b.cmd_at(0, &refpb(0), s + rfc);
    }
    b.finish(rfc)
}

/// VREF(CA) training: CS high at a clock edge exactly `name` after the DQS_t edge that latched the update (the DQS edge is a pin event, placed to the
/// picosecond; the bad variant puts it 1 ps later).
fn settle_exact(code: u32, name: &str, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let tc = train_c::cbt_enter(&mut b, 20_000);
    let w = b.lim_max(name) as u64;
    let k = (tc + 300_000 + w).saturating_sub(b.t).div_ceil(b.tck);
    let edge = b.t + k * b.tck;
    let t = edge - w + bad as u64;
    train_c::vref_pulse(&mut b, t, code, 5000, 6000);
    b.idle_to(b.cyc + k);
    train_c::cs_pulse(&mut b);
    b.finish(10)
}
fn vref_short_case(bad: bool) -> Vec<Rule> {
    settle_exact(0x4E, "tVREFCA_SHORT", bad)
}
fn vref_long_case(bad: bool) -> Vec<Rule> {
    settle_exact(0x50, "tVREFCA_LONG", bad)
}

/// The refresh interval base: tREFI sets when the debt of postponed refreshes grows by 8 units. A rising edge exactly 9 x tREFI after the first CKE high
/// owes nine intervals (64 allowed, 72 owed); the last edge 1 ps earlier owes eight.
fn refi_boundary_case(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let target = b.cke_high_ps() as i64 + 9 * b.lim_max("tREFI");
    let t = b.tck as i64;
    let now = b.t as i64;
    let k = ((target - now + t - 1) / t) as u64;
    let s = now + k as i64 * t - target + !bad as i64;
    let mut v = vec![0];
    v.extend(spread(s, k));
    squeeze_next(&v);
    b.idle(k + 1);
    b.finish(0)
}

fn own() -> Vec<(&'static str, Lim, Case)> {
    vec![
        ("tVREFCA_SHORT", Lim::Whole, case(cbt_mode, "CS high exactly tVREFCA_SHORT after a one step VREF(CA) update", &[], &[cbt_mode], vref_short_case)),
        ("tVREFCA_LONG", Lim::Whole, case(cbt_mode, "CS high exactly tVREFCA_LONG after a multi step VREF(CA) update", &[], &[cbt_mode], vref_long_case)),
        ("tREFI", Lim::Whole, case(tREFI_postpone, "an edge exactly nine tREFI after the first CKE high", &[], &[tREFI_postpone], refi_boundary_case)),
        ("tRAS(max)", Lim::Whole, case(tRAS_max, "PRE exactly at the row open limit", &[], &[tRAS_max], ras_max_case)),
        ("tWLMRD", Lim::Whole, case(tWLMRD, "first DQS edge exactly tWLMRD after the MRW", &[], &[tWLMRD], wlmrd_case)),
        ("tWLDQSEN", Lim::Whole, case_b(tWLDQSEN, "first DQS edge exactly tWLDQSEN after the MRW (tWLMRD is longer)", &[], &[tWLMRD], &[tWLMRD, tWLDQSEN], wldqsen_case)),
        ("tREFI(postpone)", Lim::Whole, case(tREFI_postpone, "ninth interval with seven REFpb (65 units owed)", &[], &[tREFI_postpone], postpone_pb_case)),
        ("tREFI(burst)", Lim::Whole, case(tREFI_burst, "16 REFab and one REFpb (129 units)", &[], &[tREFI_burst], burst_pb_case)),
        ("tSR", Lim::Whole, case_b(tSR, "SRX exactly tSR after SRE", &[], &[tCKEHCS], &[tSR, tCKEHCS], sr_case)),
        ("tINIT4", Lim::Whole, case(tINIT4, "CKE high exactly 5 tCK after the first edge (time branch)", &[], &[tINIT4], init4_case)),
        ("tINIT5", Lim::Whole, case(tINIT5, "first MRW exactly tINIT5 after CKE high", &[], &[tINIT5], init5_case)),
        ("tCKFSPE", Lim::Whole, case(tCKFSPE, "clock change exactly tCKFSPE after the MRW", &[], &[tCKFSPE], ckfspe_case)),
        ("tCKFSPX", Lim::Whole, case(tCKFSPX, "command exactly tCKFSPX after the clock change", &[], &[tCKFSPX], ckfspx_case)),
        ("tRC", Lim::Two("tRAS", "tRPpb"), case(tRC, "ACT to ACT of one bank at exactly tRAS + tRPpb", &[], &[tRC, tRPpb], rc_case)),("tFAW", Lim::Row("tFAW"), case(tFAW, "fifth ACT exactly tFAW after the first", &[], &[tRRD, tFAW], faw_case))]
}

/// Every scenario with its limit, mode and case: the table entries first, then the scenarios of their own.
fn scenarios() -> Vec<(&'static str, Lim, bool, Case)> {
    let cases = all_cases();
    let mut v = Vec::new();
    for e in table() {
        let c = cases.iter().find(|c| c.rule == e.rule && c.name == e.case).unwrap_or_else(|| panic!("no case {:?} / {}", e.rule, e.case)).clone();
        v.push((e.limit, e.lim, e.skew, c));
    }
    for (label, lim, c) in own() {
        v.push((label, lim, false, c));
    }
    v
}

/// The clock period each scenario runs at. Pinned (not searched at run time): a mutated checker must not be able to pick a clock at which it
/// happens to pass. Regenerate with `cargo test --release --test exact -- --ignored --nocapture search_clocks` after adding a scenario.
const PINS: &[(&str, &str, i64)] = &[
    ("tRCD", "ACT to RD", 720),
    ("tRPpb", "PRE to ACT", 720),
    ("tRPab", "PREA to ACT", 700),
    ("tRAS", "ACT to PRE", 700),
    ("tRRD", "ACT to ACT", 667),
    ("tPPD", "PRE to PRE", 630),
    ("tCCD", "RD to RD", 650),
    ("tCCDMW", "MWR to MWR", 650),
    ("tRTP", "RD to PRE", 630),
    ("tWTR", "WR to RD", 667),
    ("tRTW", "RD to WR", 650),
    ("AP(precharge)", "RDA to ACT", 720),
    ("AP(precharge)", "WRA to ACT", 720),
    ("tMRD", "MRW to command", 700),
    ("tMRW", "MRW to MRW", 667),
    ("tMRR", "MRR to MRR", 630),
    ("tZQCAL", "ZQCal Start to Latch", 630),
    ("tZQLAT", "ZQCal Latch to command", 639),
    ("tZQRESET", "ZQ reset to command", 633),
    ("tCMDCKE", "command to CKE low", 630),
    ("tCKE", "CKE low pulse", 682),
    ("tCKELCK", "clock stops after CKE low", 690),
    ("tCKCKEH", "clock restarts before CKE high", 630),
    ("tCKELCS", "CS changes after CKE low", 715),
    ("tCSCKE", "CS fall before CKE low (only reachable inside a command: cmd_seq fires with it)", 630),
    ("tCSCKEH", "CS changes before CKE high", 630),
    ("tCKEHCS", "CS changes after CKE high (self refresh exit)", 682),
    ("tXP", "first command after power-down exit (tCKEHCS shadows the first command's CS)", 667),
    ("tMRWCKEL", "MRW to CKE low", 644),
    ("tZQCKE", "ZQCal Start to CKE low", 630),
    ("tESCKE", "SRE to CKE low (tCMDCKE has the same limit)", 630),
    ("tMRRI", "MRR after power-down exit", 634),
    ("tMRRI", "MPC RD DQ calibration after power-down exit", 634),
    ("tMPCWR", "MPC WR FIFO after power-down exit", 634),
    ("tCKPRECS", "clock valid before CS high", 682),
    ("tCKPSTCS", "clock valid after CS high", 698),
    ("tCACD_m2", "CA training command to CA training command (mode 2)", 633),
    ("tCBTRTW", "CKE high after the read data of a CA sample", 658),
    ("tVREFCA_LONG", "MRW leaving training before tVREFCA_LONG after CKE high", 630),
    ("TdIVW_total", "DQ transition inside the data valid window", 650),
    ("tWR", "WR to PRE", 720),
    ("tXSR", "SRX to ACT", 630),
    ("tXSR_abort", "SRX to ACT after self refresh abort", 630),
    ("tFC_Short", "FSP switch, same VREF(CA)", 631),
    ("tFC_Middle", "FSP switch, two VREF(CA) steps", 631),
    ("tFC_Long", "FSP switch, VREF(CA) range change", 630),
    ("tXCBT_Short", "leave training, same VREF(CA)", 631),
    ("tXCBT_Middle", "leave training, two VREF(CA) steps", 631),
    ("tXCBT_Long", "leave training, VREF(CA) range change", 630),
    ("tVRCG_ENABLE", "VRCG enable", 631),
    ("tVRCG_DISABLE", "VRCG disable", 633),
    ("tOSCO", "MRR of MR18 after Stop DQS Osc", 635),
    ("tRTRRD", "RD DQ calibration to READ", 682),
    ("tRTRRD", "READ to RD DQ calibration", 682),
    ("tWRWTR", "WRITE to MPC WR FIFO", 682),
    ("tWRWTR", "WRITE to RD DQ calibration", 667),
    ("tRFMab", "RFMab to ACT", 700),
    ("tRFMpb", "RFMpb to ACT of the bank", 680),
    ("tRFCab", "REFab to ACT", 700),
    ("tRFCpb", "REFpb to ACT of the bank", 700),
    ("tpbR2pbR", "REFpb to REFpb of another bank", 720),
    ("tVREFCA_SHORT", "CS high exactly tVREFCA_SHORT after a one step VREF(CA) update", 650),
    ("tVREFCA_LONG", "CS high exactly tVREFCA_LONG after a multi step VREF(CA) update", 650),
    ("tREFI", "an edge exactly nine tREFI after the first CKE high", 650),
    ("tRAS(max)", "PRE exactly at the row open limit", 650),
    ("tWLMRD", "first DQS edge exactly tWLMRD after the MRW", 650),
    ("tWLDQSEN", "first DQS edge exactly tWLDQSEN after the MRW (tWLMRD is longer)", 650),
    ("tREFI(postpone)", "ninth interval with seven REFpb (65 units owed)", 650),
    ("tREFI(burst)", "16 REFab and one REFpb (129 units)", 650),
    ("tSR", "SRX exactly tSR after SRE", 650),
    ("tINIT4", "CKE high exactly 5 tCK after the first edge (time branch)", 650),
    ("tINIT5", "first MRW exactly tINIT5 after CKE high", 650),
    ("tCKFSPE", "clock change exactly tCKFSPE after the MRW", 650),
    ("tCKFSPX", "command exactly tCKFSPX after the clock change", 650),
    ("tRC", "ACT to ACT of one bank at exactly tRAS + tRPpb", 667),
    ("tFAW", "fifth ACT exactly tFAW after the first", 635),
];

fn pinned(label: &str, case: &str) -> i64 {
    PINS.iter()
        .find(|p| p.0 == label && p.1 == case)
        .unwrap_or_else(|| panic!("no pinned clock for {label} / {case}: run the ignored test search_clocks"))
        .2
}

#[test]
fn exact_scenarios() {
    let mut fail = Vec::new();
    for (label, lim, _, c) in scenarios() {
        let tck = pinned(label, c.name);
        fail.extend(run(&c, lim, tck).into_iter().map(|m| format!("{label}: {m}")));
    }
    assert!(fail.is_empty(), "\n{}", fail.join("\n"));
}

/// Finds, for every scenario, the first clock period at which it is exact (prints the PINS table).
#[test]
#[ignore = "regenerates PINS"]
fn search_clocks() {
    let mut fail = Vec::new();
    for (label, lim, skew, c) in scenarios() {
        match first_exact(label, &c, lim, skew) {
            Ok(t) => println!("    ({label:?}, {:?}, {t}),", c.name),
            Err(m) => fail.push(m),
        }
    }
    assert!(fail.is_empty(), "\n{}", fail.join("\n"));
}
