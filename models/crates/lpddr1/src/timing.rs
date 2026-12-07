// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `Timings`: every Table 14 row resolved for the configured grade, bin, density, width and slew class. ns limits are picoseconds
//! (checked on the real clock edges, no rounding); clock-count limits (tMRD, tWTR, tCKE, tSRR, tXSR pulses) are counts; limits
//! relative to the clock period are milli-tCK (`x_milli` x configured tCK / 1000 = ps, see [`Timings::frac_ps`]).

use crate::config::{Config, Density};
use crate::generated::{PARAM_ROWS, ParamRow, REFI_ROWS};

/// Ceiling division for positive numbers.
pub fn ceil_div(a: i64, b: i64) -> i64 {
    (a + b - 1).div_euclid(b)
}

/// The row (name, grade, variant).
pub fn row(name: &str, grade: &str, variant: &str) -> Option<&'static ParamRow> {
    PARAM_ROWS.iter().find(|r| r.name == name && r.grade == grade && r.variant == variant)
}

fn min_of(name: &str, grade: &str, variant: &str) -> i64 {
    row(name, grade, variant)
        .and_then(|r| r.min)
        .unwrap_or_else(|| panic!("timing.toml: no min of {name} {grade} {variant}"))
}

fn max_of(name: &str, grade: &str, variant: &str) -> i64 {
    row(name, grade, variant)
        .and_then(|r| r.max)
        .unwrap_or_else(|| panic!("timing.toml: no max of {name} {grade} {variant}"))
}

/// All limits the checker uses, for one configured device.
#[derive(Clone, Debug)]
pub struct Timings {
    /// The configured clock period, ps.
    pub tck_ps: i64,
    // ---- core timing (ps)
    pub trcd: i64,
    pub trp: i64,
    pub tras: i64,
    pub tras_max: i64,
    /// tRC = tRAS + tRP.
    pub trc: i64,
    pub trfc: i64,
    pub trrd: i64,
    pub twr: i64,
    pub trefi: i64,
    pub txsr: i64,
    pub txp: i64,
    /// tREF (64 ms), ps.
    pub tref: i64,
    /// 200 us (the table value; the device uses `Options::init_wait_ps`).
    pub tinit: i64,
    pub ttq: i64,
    // ---- clock counts
    pub tmrd_clk: i64,
    pub twtr_clk: i64,
    pub tcke_clk: i64,
    pub tsrr_clk: i64,
    pub txsr_pulses: i64,
    /// tDAL in clocks: ceil(tWR / tCK) + ceil(tRP / tCK) (Table 14 note 26).
    pub tdal_clk: i64,
    // ---- inputs (ps)
    pub tis: i64,
    pub tih: i64,
    pub tipw: i64,
    pub tds: i64,
    pub tdh: i64,
    pub tdipw: i64,
    // ---- clock and strobe quality (milli-tCK)
    pub tch_min: i64,
    pub tch_max: i64,
    pub tcl_min: i64,
    pub tcl_max: i64,
    pub tdqss_min: i64,
    pub tdqss_max: i64,
    pub tdqsh_min: i64,
    pub tdqsl_min: i64,
    pub tdss: i64,
    pub tdsh: i64,
    pub twpre: i64,
    pub twpst_min: i64,
    /// tWPRES (ps; 0).
    pub twpres: i64,
    // ---- clock period limits (ps) per CL: index 0 = CL 2, 1 = CL 3, 2 = CL 4
    pub tck_min: [Option<i64>; 3],
    pub tck_max: i64,
    // ---- device outputs (ps): produced at nominal, not checked
    pub tac_min: i64,
    pub tac_max: i64,
    pub tdqsck_min: i64,
    pub tdqsck_max: i64,
    pub tlz_min: i64,
    pub thz_max: i64,
    pub tdqsq_max: i64,
    pub tqhs_max: i64,
    /// Read preamble (min, max) in milli-tCK per CL.
    pub trpre: [Option<(i64, i64)>; 3],
    pub trpst: (i64, i64),
}

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let g = cfg.grade.name();
        let bin = cfg.options.bin.name();
        let slew = if cfg.options.slow_slew { "slow" } else { "fast" };
        let tck = cfg.tck_ps as i64;
        let trcd = min_of("tRCD", g, bin);
        let trp = min_of("tRP", g, bin);
        let tras = min_of("tRAS", g, "");
        let twr = min_of("tWR", g, "");
        let dens = match cfg.density {
            Density::Mb64 | Density::Mb128 | Density::Mb256 => "64Mb-256Mb",
            Density::Mb512 => "512Mb",
            Density::Gb1 | Density::Gb2 => "1Gb-2Gb",
        };
        let trefi = REFI_ROWS
            .iter()
            .find(|r| r.density_mbit == cfg.density.mbit() && r.width == cfg.width.dq_bits())
            .map(|r| r.trefi_ps)
            .expect("tREFI row");
        let ck = |cl: u32| cfg.cl_row(cl);
        Timings {
            tck_ps: tck,
            trcd,
            trp,
            tras,
            tras_max: max_of("tRAS", g, ""),
            trc: tras + trp,
            trfc: min_of("tRFC", g, dens),
            trrd: min_of("tRRD", g, ""),
            twr,
            trefi,
            txsr: min_of("tXSR", g, ""),
            txp: min_of("tXP", g, ""),
            tref: max_of("tREF", g, ""),
            tinit: min_of("tINIT", g, ""),
            ttq: min_of("tTQ", g, ""),
            tmrd_clk: min_of("tMRD", g, "") / 1000,
            twtr_clk: min_of("tWTR", g, "") / 1000,
            tcke_clk: min_of("tCKE", g, "") / 1000,
            tsrr_clk: min_of("tSRR", g, "") / 1000,
            txsr_pulses: 2,
            tdal_clk: ceil_div(twr, tck) + ceil_div(trp, tck),
            tis: min_of("tIS", g, slew),
            tih: min_of("tIH", g, slew),
            tipw: min_of("tIPW", g, ""),
            tds: min_of("tDS", g, slew),
            tdh: min_of("tDH", g, slew),
            tdipw: min_of("tDIPW", g, ""),
            tch_min: min_of("tCH", g, ""),
            tch_max: max_of("tCH", g, ""),
            tcl_min: min_of("tCL", g, ""),
            tcl_max: max_of("tCL", g, ""),
            tdqss_min: min_of("tDQSS", g, ""),
            tdqss_max: max_of("tDQSS", g, ""),
            tdqsh_min: min_of("tDQSH", g, ""),
            tdqsl_min: min_of("tDQSL", g, ""),
            tdss: min_of("tDSS", g, ""),
            tdsh: min_of("tDSH", g, ""),
            twpre: min_of("tWPRE", g, ""),
            twpst_min: min_of("tWPST", g, ""),
            twpres: min_of("tWPRES", g, ""),
            tck_min: [ck(2).map(|r| r.tck_min_ps), ck(3).map(|r| r.tck_min_ps), ck(4).map(|r| r.tck_min_ps)],
            tck_max: 100_000,
            tac_min: min_of("tAC", g, ""),
            tac_max: max_of("tAC", g, ""),
            tdqsck_min: min_of("tDQSCK", g, ""),
            tdqsck_max: max_of("tDQSCK", g, ""),
            tlz_min: min_of("tLZ", g, ""),
            thz_max: max_of("tHZ", g, ""),
            tdqsq_max: max_of("tDQSQ", g, ""),
            tqhs_max: max_of("tQHS", g, ""),
            trpre: [
                ck(2).map(|r| (r.trpre_min_milli, r.trpre_max_milli)),
                ck(3).map(|r| (r.trpre_min_milli, r.trpre_max_milli)),
                ck(4).map(|r| (r.trpre_min_milli, r.trpre_max_milli)),
            ],
            trpst: (min_of("tRPST", g, ""), max_of("tRPST", g, "")),
        }
    }

    /// `milli` milli-tCK of the configured clock, in ps (rounded to the nearest ps).
    pub fn frac_ps(&self, milli: i64) -> i64 {
        (milli * self.tck_ps + 500).div_euclid(1000)
    }

    /// The tCK minimum for the programmed CAS latency (ps); `None` CL (registers not programmed yet) uses the grade's CL = 3 value.
    pub fn tck_min_for(&self, cl: Option<u32>) -> i64 {
        let i = match cl {
            Some(2) => 0,
            Some(4) => 2,
            _ => 1,
        };
        self.tck_min[i].or(self.tck_min[1]).unwrap_or(0)
    }
}

/// `n` clocks of the configured period, in ps.
pub fn clocks(tck_ps: i64, n: i64) -> i64 {
    n * tck_ps
}
