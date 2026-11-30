// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Speed bins (JESD79-3F §12.3 Tables 62-67): which (CL, CWL) pairs a tCK(avg) may use, tAA / tRCD / tRP / tRC / tRAS.

use crate::config::Config;
use crate::generated::{CL_ROWS, SPEED_BINS};
use crate::spec::{ClRow, SpeedBin};

pub fn find_bin(name: &str) -> Option<&'static SpeedBin> {
    SPEED_BINS.iter().find(|b| b.name == name)
}

pub fn bin_of(cfg: &Config) -> &'static SpeedBin {
    find_bin(cfg.bin).expect("config holds a valid bin")
}

/// The (bin, CL, CWL) cell.
pub fn cl_row(bin: &str, cl: u32, cwl: u32) -> Option<&'static ClRow> {
    CL_ROWS
        .iter()
        .find(|r| r.bin == bin && r.cl == cl && r.cwl == cwl)
}

fn in_band(r: &ClRow, tck: i64) -> bool {
    !r.reserved
        && tck >= r.tck_min_ps
        && (tck < r.tck_max_ps || (r.max_incl && tck == r.tck_max_ps))
}

/// Smallest tCK(avg) of any non-reserved cell of the bin (ps).
pub fn bin_min_tck(bin: &str) -> Option<i64> {
    CL_ROWS
        .iter()
        .filter(|r| r.bin == bin && !r.reserved)
        .map(|r| r.tck_min_ps)
        .min()
}

/// Is `cfg.tck_ps` inside a non-reserved band of the bin (any CL/CWL, optional cells included)?
pub fn clock_in_bin(cfg: &Config) -> bool {
    CL_ROWS
        .iter()
        .any(|r| r.bin == cfg.bin && in_band(r, cfg.tck_ps as i64))
}

/// Is (CL, CWL) allowed at the configured clock: both the CL row and the CWL row of the matrix accept tCK(avg)
/// (the combined cell is one row of Tables 62-67; notes 1-4 p.165). Optional cells need `Options::optional_bin_values`.
pub fn pair_legal(cfg: &Config, cl: u32, cwl: u32) -> bool {
    pair_legal_at(cfg, cl, cwl, cfg.tck_ps as i64)
}

pub fn pair_legal_at(cfg: &Config, cl: u32, cwl: u32, tck: i64) -> bool {
    match cl_row(cfg.bin, cl, cwl) {
        Some(r) => in_band(r, tck) && (!r.optional || cfg.options.optional_bin_values),
        None => false,
    }
}

/// Legal CL values at the clock (some CWL accepts it).
pub fn legal_cls(cfg: &Config) -> Vec<u32> {
    let mut v: Vec<u32> = (5..=14)
        .filter(|&cl| (5..=10).any(|cwl| pair_legal(cfg, cl, cwl)))
        .collect();
    v.dedup();
    v
}

pub fn legal_cwls(cfg: &Config) -> Vec<u32> {
    (5..=10)
        .filter(|&cwl| (5..=14).any(|cl| pair_legal(cfg, cl, cwl)))
        .collect()
}

/// The CL / CWL a controller would pick: the smallest legal pair (CL first, then CWL).
pub fn smallest_pair(cfg: &Config) -> Option<(u32, u32)> {
    for cl in 5..=14 {
        for cwl in 5..=10 {
            if pair_legal(cfg, cl, cwl) {
                return Some((cl, cwl));
            }
        }
    }
    None
}

/// tAA / tRCD / tRP in ps (the optional lower value with `optional_bin_values`).
pub fn taa_ps(cfg: &Config) -> i64 {
    let b = bin_of(cfg);
    match (cfg.options.optional_bin_values, b.taa_opt_ps) {
        (true, Some(o)) => o,
        _ => b.taa_ps,
    }
}

pub fn trc_ps(cfg: &Config) -> i64 {
    let b = bin_of(cfg);
    match (cfg.options.optional_bin_values, b.trc_opt_ps) {
        (true, Some(o)) => o,
        _ => b.trc_ps,
    }
}
