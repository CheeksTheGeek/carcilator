// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CL / CWL legality from the speed-bin tables (JESD79-4C §10 Tables 144-150, §10.1 notes) and MR2 Table 21.

use crate::config::Config;
use crate::generated::{CWL_BANDS, MODE_REGISTER_ROWS};
use crate::spec::ClRow;

/// `tck` in [min, max) or [min, max] when `incl`.
pub fn in_band(tck: i64, min: i64, max: i64, incl: bool) -> bool {
    tck >= min && (tck < max || (incl && tck == max))
}

/// The CL row of the configuration's bin that allows `cl` at the configured clock (None = illegal).
/// Optional rows count only when [`crate::Options::optional_bin_values`] is set (§10.1 notes 5, 13).
pub fn cl_row(cfg: &Config, cl: u32) -> Option<&'static ClRow> {
    let tck = cfg.tck_ps as i64;
    cfg.bin.cl_rows.iter().find(|r| {
        !r.reserved
            && r.cl == cl
            && (!r.optional || cfg.options.optional_bin_values)
            && in_band(tck, r.tck_min_ps, r.tck_max_ps, r.max_incl)
    })
}

/// The CL row whose read-DBI CL (cl_dbi column) is `cl` at the configured clock.
pub fn cl_dbi_row(cfg: &Config, cl: u32) -> Option<&'static ClRow> {
    let tck = cfg.tck_ps as i64;
    cfg.bin.cl_rows.iter().find(|r| {
        !r.reserved
            && r.cl_dbi == cl
            && (!r.optional || cfg.options.optional_bin_values)
            && in_band(tck, r.tck_min_ps, r.tck_max_ps, r.max_incl)
    })
}

/// All legal read-DBI CL settings at the configured clock.
pub fn legal_cls_dbi(cfg: &Config) -> Vec<u32> {
    (9..=40).filter(|&c| cl_dbi_row(cfg, c).is_some()).collect()
}

/// Is `cl` a legal MR0 CL with read DBI `read_dbi` under the configured [`crate::ReadDbiCl`] reading?
pub fn cl_legal(cfg: &Config, cl: u32, read_dbi: bool) -> bool {
    if read_dbi
        && cfg.options.read_dbi_cl == crate::ReadDbiCl::ProgrammedDbiCl
        && cfg.width != crate::Width::X4
    {
        cl_dbi_row(cfg, cl).is_some()
    } else {
        cl_row(cfg, cl).is_some()
    }
}

/// All legal CL values at the configured clock.
pub fn legal_cls(cfg: &Config) -> Vec<u32> {
    let mut v: Vec<u32> = (9..=32).filter(|&c| cl_row(cfg, c).is_some()).collect();
    v.dedup();
    v
}

/// The read-DBI latency adder at this clock and CL: cl_dbi - cl of the row (§10, Fig 117 tDBI).
pub fn tdbi(cfg: &Config, cl: u32) -> Option<u32> {
    cl_row(cfg, cl).map(|r| r.cl_dbi - r.cl)
}

/// Rate family of a tCK band for MR2 Table 21 (None for the 1.5-1.6 ns band below DDR4-1600).
fn band_rate(tck: i64) -> Option<u32> {
    let bands = [
        (1250, 1500, 1600),
        (1071, 1250, 1866),
        (937, 1071, 2133),
        (833, 937, 2400),
        (750, 833, 2666),
        (682, 750, 2933),
        (625, 682, 3200),
    ];
    bands
        .iter()
        .find(|(lo, hi, _)| tck >= *lo && tck < *hi)
        .map(|b| b.2)
}

/// Legal CWL values at the configured clock. `wpre2` = 2 tCK write preamble (MR4 A12).
/// 1 tCK: the tCK band's CWL pair (§10 Tables 144-150), restricted to the bin's supported CWL set.
/// 2 tCK: the MR2 Table 21 "2tCK" entries for the band's data rate (1st set CWL+2, 2nd set unchanged, §4.20.1).
pub fn legal_cwls(cfg: &Config, wpre2: bool) -> Vec<u32> {
    let tck = cfg.tck_ps as i64;
    if !wpre2 {
        return CWL_BANDS
            .iter()
            .filter(|b| in_band(tck, b.tck_min_ps, b.tck_max_ps, b.max_incl))
            .flat_map(|b| b.cwl.iter().copied())
            .filter(|c| cfg.bin.supported_cwl.contains(c))
            .collect();
    }
    if cfg.options.wpre2_cwl == crate::Wpre2Cwl::OnePlus {
        // Figures reading: lowest 1 tCK CWL of the band + 1 .. highest + 1, among the encodable CWLs.
        let base = legal_cwls(cfg, false);
        let (Some(&lo), Some(&hi)) = (base.iter().min(), base.iter().max()) else {
            return Vec::new();
        };
        return [9u32, 10, 11, 12, 14, 16, 18, 20]
            .into_iter()
            .filter(|&c| c > lo && c <= hi + 1)
            .collect();
    }
    let Some(rate) = band_rate(tck) else {
        return Vec::new();
    };
    let field = MODE_REGISTER_ROWS[2]
        .fields
        .iter()
        .find(|f| f.name.starts_with("CAS Write Latency"))
        .expect("MR2 CWL");
    let mut out = Vec::new();
    for (_, meaning) in field.encoding {
        let Some((head, rest)) = meaning.split_once(':') else {
            continue;
        };
        let cwl: u32 = head
            .trim_start_matches("CWL")
            .trim()
            .parse()
            .expect("CWL n");
        for entry in rest.split(';') {
            let e = entry.trim();
            if let Some(rates) = e
                .strip_prefix("2tCK 1st set ")
                .or_else(|| e.strip_prefix("2tCK 2nd set "))
                && rates
                    .split('/')
                    .any(|r| r.trim().parse::<u32>() == Ok(rate))
            {
                out.push(cwl);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}
