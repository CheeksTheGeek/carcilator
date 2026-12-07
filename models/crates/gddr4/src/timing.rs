// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution (GD2): the generated parameter rows (docs/ref/gddr4/timing.toml) at an operating clock period, in nCK (rounded up,
//! 3.11.5.8 s6.6) and ps.

use crate::config::Config;
use crate::mutation;
use crate::spec::{Unit, ceil_div, param};

/// Resolved limits at one clock period. nCK fields are whole clocks (`ceil(limit / tCK)`); ps fields are picoseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timings {
    pub tck_ps: u64,
    pub trcdrd: u32,
    pub trcdwr: u32,
    pub trp: u32,
    pub tras: u32,
    pub trc: u32,
    pub trrd: u32,
    pub tfaw: u32,
    pub twr: u32,
    pub trfc: u32,
    pub tmrd: u32,
    pub txsnr: u32,
    pub txsrd: u32,
    pub tcke: u32,
    pub tpdix: u32,
    pub tdl: u32,
    pub tccd: u32,
    pub trtp: u32,
    pub twtr: u32,
    pub tpd: u32,
    pub tis: u64,
    pub tih: u64,
    pub tipw: u64,
    pub tds: u64,
    pub tdh: u64,
    pub tats: u64,
    pub tath: u64,
    pub tch_min: u64,
    pub tch_max: u64,
    pub tcl_min: u64,
    pub tcl_max: u64,
    pub tdqsh_min: u64,
    pub tdqsl_min: u64,
    pub tdss: u64,
    pub tdsh: u64,
    /// Half width of the tDQSS window around the nominal first WDQS edge (+-0.25 CK).
    pub tdqss: u64,
    /// tWPST: the rising edge after the last data edge lies within 0.5 tCK +- tdqss (min tWPST = 0.5 tCK).
    pub tac_off: u64,
    pub trefi: u64,
    pub trefc: u64,
    pub tck_on_max: u64,
    pub tck_on_min: u64,
    pub tck_off_min: u64,
    pub tck_off_max: u64,
    pub tjit: u64,
    pub tsck: u64,
    pub tses: u64,
    pub tseh: u64,
    pub tscs: u64,
    pub tsch: u64,
    pub tsds: u64,
    pub tsdh: u64,
    /// tWL note 41: WL x tCK minimum for WL <= 2 and WL >= 6, ps.
    pub twl_small: u64,
    pub twl_big: u64,
}

fn ps_of(id: &str, tck: u64) -> u64 {
    let p = param(id);
    let v = p
        .min
        .or(p.max)
        .unwrap_or_else(|| panic!("gddr4: parameter {id} has no value"));
    match p.unit {
        Unit::Ps => v as u64,
        Unit::Tck => ceil_div(v.unsigned_abs() * tck, 1000),
        Unit::Nck => v as u64 * tck,
        Unit::Trefi => unreachable!("{id}"),
    }
}

fn nck_of(id: &str, tck: u64, m: bool) -> u32 {
    let p = param(id);
    let v = p
        .min
        .or(p.max)
        .unwrap_or_else(|| panic!("gddr4: parameter {id} has no value"));
    let n = match p.unit {
        Unit::Nck => v as u64,
        Unit::Ps => ceil_div(v as u64, tck),
        Unit::Tck => ceil_div(v as u64 * tck, 1000 * tck),
        Unit::Trefi => unreachable!("{id}"),
    };
    if m {
        mutation::adj_u32(id, n as u32)
    } else {
        n as u32
    }
}

fn ps_m(id: &str, tck: u64, m: bool) -> u64 {
    if m {
        mutation::adj_u64(id, ps_of(id, tck))
    } else {
        ps_of(id, tck)
    }
}

fn au64(m: bool, id: &str, v: u64) -> u64 {
    if m { mutation::adj_u64(id, v) } else { v }
}

impl Timings {
    /// Resolve every parameter at clock period `tck_ps` for the geometry of `cfg`.
    pub fn resolve(cfg: &Config, tck_ps: u64) -> Timings {
        Timings::resolve_inner(cfg, tck_ps, true)
    }

    /// The limits without the mutation offsets (what `Device::timings()` reports).
    pub fn resolve_pristine(cfg: &Config, tck_ps: u64) -> Timings {
        Timings::resolve_inner(cfg, tck_ps, false)
    }

    fn resolve_inner(cfg: &Config, tck_ps: u64, m: bool) -> Timings {
        let g = cfg.geometry();
        let t = tck_ps;
        let max_of = |id: &str| param(id).max.unwrap() as u64;
        let min_of = |id: &str| param(id).min.unwrap() as u64;
        let tck_on_max = max_of("tCK_on");
        Timings {
            tck_ps,
            trcdrd: nck_of("tRCDRD", t, m),
            trcdwr: nck_of("tRCDWR", t, m),
            trp: nck_of("tRP", t, m),
            tras: nck_of("tRAS", t, m),
            trc: nck_of("tRC", t, m),
            trrd: nck_of("tRRD", t, m),
            tfaw: nck_of("tFAW", t, m),
            twr: nck_of("tWR", t, m),
            trfc: nck_of("tRFC", t, m),
            tmrd: nck_of("tMRD", t, m),
            txsnr: nck_of("tXSNR", t, m),
            txsrd: nck_of("tXSRD", t, m),
            tcke: nck_of("tCKE", t, m),
            tpdix: nck_of("tPDIX", t, m),
            tdl: nck_of("tDL", t, m),
            tccd: nck_of("tCCD", t, m),
            trtp: nck_of("tRTP", t, m),
            twtr: nck_of("tWTR", t, m),
            tpd: nck_of("tPD", t, m),
            tis: ps_m("tIS", t, m),
            tih: ps_m("tIH", t, m),
            tipw: ps_m("tIPW", t, m),
            tds: ps_m("tDS", t, m),
            tdh: ps_m("tDH", t, m),
            tats: ps_m("tATS", t, m),
            tath: ps_m("tATH", t, m),
            tch_min: ps_m("tCH", t, m),
            tch_max: param("tCH")
                .max
                .map(|m| ceil_div(m as u64 * t, 1000))
                .unwrap_or(u64::MAX),
            tcl_min: ps_m("tCL", t, m),
            tcl_max: param("tCL")
                .max
                .map(|m| ceil_div(m as u64 * t, 1000))
                .unwrap_or(u64::MAX),
            tdqsh_min: ps_m("tDQSH", t, m),
            tdqsl_min: ps_m("tDQSL", t, m),
            tdss: ps_m("tDSS", t, m),
            tdsh: ps_m("tDSH", t, m),
            tdqss: au64(
                m,
                "tDQSS",
                ceil_div(param("tDQSS").max.unwrap() as u64 * t, 1000),
            ),
            tac_off: cfg.opt.tac_off_ps,
            trefi: g.trefi_ps,
            trefc: g.trefi_ps * au64(m, "tREFC", max_of("tREFC")),
            tck_on_max: au64(m, "tCK_on", tck_on_max),
            tck_on_min: cfg.bin.tck_min_ps as u64,
            tck_off_min: min_of("tCK_off"),
            tck_off_max: max_of("tCK_off"),
            tjit: max_of("tJIT"),
            tsck: ps_m("tSCK", t, m),
            tses: ps_m("tSES", t, m),
            tseh: ps_m("tSEH", t, m),
            tscs: ps_m("tSCS", t, m),
            tsch: ps_m("tSCH", t, m),
            tsds: ps_m("tSDS", t, m),
            tsdh: ps_m("tSDH", t, m),
            twl_small: au64(m, "tWL", min_of("tWL")),
            twl_big: au64(m, "tWL_big", min_of("tWL_big")),
        }
    }

    /// `n` clocks in ps at this clock period.
    pub fn clocks(&self, n: u32) -> u64 {
        n as u64 * self.tck_ps
    }

    /// RU(ps / tCK).
    pub fn ru(&self, ps: u64) -> u32 {
        ceil_div(ps, self.tck_ps) as u32
    }
}

/// Minimum CL of a bin at a clock period: max(7, RU(tAA / tCK)), at most 22 (s4.1.2).
pub fn cl_min(taa_ps: u64, tck_ps: u64) -> u32 {
    (ceil_div(taa_ps, tck_ps) as u32).clamp(7, 22)
}

/// tAA of the model, ps (docs/ref/gddr4/timing.toml `taa_ps`; defined here).
pub const TAA_PS: u64 = 13000;
