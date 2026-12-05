// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The generated timing tables (tools/onfi/gen_tables.py from ONFI 5.2): spot values with their table citations, and a coverage gate:
//! every parameter named in the description tables (Tables 4-63, 4-68, 4-69, 4-70) is either in the tables, derived, or on an
//! explicit "not tabulated" list with the reason.

use onfi::generated::ROWS;
use onfi::spec::{Iface, Timing, trst_max};

#[test]
fn spot_values() {
    // Table 4-72 / 4-73 (SDR)
    let t0 = Timing::new(Iface::Sdr, 0);
    assert_eq!(t0.min("tWP"), 50_000);
    assert_eq!(t0.min("tRC"), 100_000);
    assert_eq!(t0.max("tREA"), 40_000);
    assert_eq!(t0.max("tWB"), 200_000);
    assert_eq!(t0.min("tADL"), 400_000);
    let t5 = Timing::new(Iface::Sdr, 5);
    assert_eq!(t5.min("tRC"), 20_000);
    assert_eq!(t5.max("tREA"), 16_000);
    assert_eq!(t5.min("tDS"), 7_000);
    assert_eq!(t5.min("tRLOH"), 5_000);
    assert_eq!(Timing::new(Iface::Sdr, 3).min("tCS"), 25_000);
    // Table 4-74 (NV-DDR)
    let n3 = Timing::new(Iface::NvDdr, 3);
    assert_eq!(n3.period, 15_000);
    assert_eq!(n3.min("tCAS"), 3_000);
    assert_eq!(n3.min("tDS"), 1_500);
    assert_eq!(n3.min("tDSC"), 15_000);
    // Table 4-75 / 4-77 / 4-79 (NV-DDR2 / NV-DDR3)
    let d7 = Timing::new(Iface::NvDdr2, 7);
    assert_eq!(d7.period, 5_000);
    assert_eq!(d7.min("tDS_relaxed"), 400);
    assert_eq!(d7.min("tWP"), 11_000);
    assert_eq!(d7.min("tCALS"), 15_000);
    // 0.43 tRC(avg) = 2150 ps exactly
    assert_eq!(d7.min("tREH/tRP(abs) (no training)"), 2_150);
    let d22 = Timing::new(Iface::NvDdr3, 22);
    assert_eq!(d22.period, 555);
    assert!(d22.has_min("tDIVW1") || d22.has_max("tDIVW1"));
    // tRST maxima: SDR mode 0 5000 us, mode 3 10/30/500 us, NV-DDR2/3 18/30/500 us
    assert_eq!(trst_max(Iface::Sdr, 0), [5_000_000_000; 3]);
    assert_eq!(trst_max(Iface::Sdr, 3), [10_000_000, 30_000_000, 500_000_000]);
    assert_eq!(trst_max(Iface::NvDdr2, 4), [18_000_000, 30_000_000, 500_000_000]);
    assert!(ROWS.len() > 1100, "{} rows", ROWS.len());
}

/// Relative limits resolve against the actual host period: the same parameter at a slower period is wider.
#[test]
fn relative_limits_follow_the_host_period() {
    let nominal = Timing::new(Iface::NvDdr2, 7);
    let slower = Timing::new(Iface::NvDdr2, 7).at_period(5_999);
    let n = nominal.min("tREH/tRP(abs) (no training)");
    let s = slower.min("tREH/tRP(abs) (no training)");
    assert_eq!(n, 2_150);
    assert_eq!(s, 2_580); // 0.43 * 5999 = 2579.57 -> 2580 (rounded up to a whole ps)
}

const SDR_NAMES: &[&str] = &[
    "tADL", "tALH", "tALS", "tAR", "tCEA", "tCEH", "tCH", "tCHZ", "tCLH", "tCLR", "tCLS", "tCOH", "tCR", "tCR2", "tCS3", "tCS", "tDH", "tDS", "tFEAT", "tIR", "tITC",
    "tRC", "tREA", "tREH", "tRHOH", "tRHW", "tRHZ", "tRLOH", "tRP", "tRR", "tWB", "tWC", "tWH", "tWHR", "tWP", "tWW",
];

/// Parameters of the description tables that are not in the timing tables, and why.
const NOT_TABULATED: &[(&str, &str)] = &[
    ("tCCS", "vendor specific (Table 4-63 note); a ChkCfg value, 500 ns before initialisation completes"),
    ("tRST", "three maxima; trst_max()"),
    ("tWHRT", "training commands (out of scope)"),
    ("tWTRN", "training commands (out of scope)"),
    ("tCK(avg)", "NV-DDR: the mode period (NVDDR_TCK_PS)"),
    ("tCK(abs)", "NV-DDR: derived tCK(avg) + tJIT(per)"),
    ("tCKWR", "NV-DDR: derived RoundUp{(tDQSCK(max) + tCK) / tCK}"),
    ("tHP", "NV-DDR: derived min(tCKL, tCKH)"),
    ("tQH", "NV-DDR: derived tHP - tQHS"),
    ("tDVW", "NV-DDR: derived tQH - tDQSQ"),
    ("tDSC(abs)", "NV-DDR2/3: derived tDSC(avg) + tJITper(DQS), Timing::tdsc_abs_min_fs"),
    ("tRC(abs)", "NV-DDR2/3: derived tRC(avg) + tJITper(RE_n), Timing::trc_abs_min_fs"),
    ("tRPST", "NV-DDR2/3: formula tDQSRE + 0.5 tRC"),
    ("dQSQ/dT", "informational slope, not a timing limit"),
    ("dQSQ/dV", "informational slope, not a timing limit"),
];

#[test]
fn every_described_parameter_is_tabulated_or_explained() {
    for n in SDR_NAMES {
        assert!(ROWS.iter().any(|r| r.iface == "sdr" && r.name == *n), "SDR parameter {n} is not in the generated tables");
    }
    for (n, why) in NOT_TABULATED {
        assert!(!why.is_empty(), "{n}");
    }
    // NV-DDR2/3 constants of Table 4-75 / 4-77 / 4-79
    for n in [
        "tADL", "tAR", "tCAH", "tCAS", "tCALH", "tCALS", "tCEH", "tCH", "tCS", "tCS1", "tCS2", "tCSD", "tCHZ", "tCLHZ", "tCLR", "tCR", "tCR2", "tDBS", "tRHW", "tWC", "tWH",
        "tWP", "tWHR", "tWW", "tFEAT", "tITC", "tRR", "tWB", "tCALQS", "tCDQSS", "tCDQSH", "tCD", "tWPRE2", "tWPST", "tWPSTH", "tDQSD", "tCALR", "tRPRE2", "tRPSTH", "tDQSRH",
        "tJITper(DQS)", "tJITper(RE_n)", "tJITcc(DQS)", "tJITcc(RE_n)", "tDIPW", "tDQSH (abs)", "tDQSL (abs)", "tDSC(avg) or tDSC", "tDQSQ", "tRC(avg) or tRC", "tAC", "tDQSRE",
    ] {
        assert!(ROWS.iter().any(|r| r.iface.starts_with("ddr2") && r.name == n), "NV-DDR2/3 parameter {n} is not in the generated tables");
    }
    // NV-DDR Table 4-74
    for n in ["tAC", "tADL", "tCADf", "tCADs", "tCAH", "tCALH", "tCALS", "tCAS", "tCEH", "tCH", "tDPZ", "tDQSCK", "tDQSD", "tDQSHZ", "tDQSQ", "tDQSS", "tDS", "tDH", "tDSC", "tDSH", "tDSS", "tQHS", "tRHW", "tRR", "tWB", "tWHR", "tWPRE", "tWPST", "tWRCK", "tWW", "tCKH(abs)", "tCKL(abs)", "tJIT(per)"] {
        assert!(ROWS.iter().any(|r| r.iface == "nvddr" && r.name == n), "NV-DDR parameter {n} is not in the generated tables");
    }
}
