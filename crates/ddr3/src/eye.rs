// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DQ data eye (DD9). DDR3 specifies write-data setup and hold in time, against Vref levels: `tDS(base)` and `tDH(base)` at a reference slew rate
//! (1 V/ns DQ with 2 V/ns DQS up to DDR3-1600; 2 V/ns DQ with 4 V/ns DQS at 1866/2133; JESD79-3F §13 Tables 68/69, 76) and the slew-rate derating of
//! §13.6 Tables 77-80, which says "for slew rates in between the values listed ... the derating values may be obtained by linear interpolation".
//!
//! Model: a DQ / DM bit must not transition inside the window `[DQS edge - tDS_total, DQS edge + tDH_total]` with
//! `tDS_total = tDS(base) + ΔtDS(DQ slew, DQS slew)` and `tDH_total = tDH(base) + ΔtDH(DQ slew, DQS slew)`; a transition inside it is the named
//! violation `tDS` (before the edge) or `tDH` (after it) and the bit is stored X. A pulse of one bit narrower than `tDIPW` (§13 Tables 68/69, note 28)
//! is `tDIPW`. The DQ and DQS slew rates are inputs of the model ([`EyeCfg`], *defined here*: the specification derates them but never fixes the
//! application's slew); `tVAC` (Table 81) bounds the time a transition must stay beyond the AC level and cannot be checked on a digital pin.
//! Opt-in (`Device::set_eye`); without it the zero-width rule (a change exactly at the DQS edge) is the only DQ check.

use crate::generated::DERATING;
use crate::spec::Level;

/// Eye configuration: slew rates in V/ns x 1000 (DQ single-ended, DQS,DQS# differential) and the reference level of tDS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EyeCfg {
    pub dq_slew_milli: i64,
    pub dqs_slew_milli: i64,
    /// None = the primary level of the grade (`Options::ds_level`).
    pub level: Option<Level>,
}

impl EyeCfg {
    /// The reference slew pair of the grade: 1 V/ns DQ with 2 V/ns DQS, or 2 V/ns DQ with 4 V/ns DQS at DDR3-1866/2133 (Table 76 notes).
    pub fn reference(grade: usize) -> EyeCfg {
        if grade >= 4 {
            EyeCfg {
                dq_slew_milli: 2000,
                dqs_slew_milli: 4000,
                level: None,
            }
        } else {
            EyeCfg {
                dq_slew_milli: 1000,
                dqs_slew_milli: 2000,
                level: None,
            }
        }
    }
}

fn threshold_name(l: Level) -> &'static str {
    match l {
        Level::AC175 => "AC175",
        Level::AC150 => "AC150",
        Level::AC135 => "AC135",
        Level::AC125 => "AC125",
        Level::DC100 => "DC100",
    }
}

/// The derating tables that apply to a grade and threshold, as (dq slew, dqs slew, dS, dH) cells.
fn cells(kind: &str, threshold: &str, grade: usize) -> Vec<(i64, i64, i64, i64)> {
    let want = |g: &str| match g {
        "DDR3-800-1066" => grade <= 1,
        "DDR3-800-1600" => grade <= 3,
        "DDR3-1866-2133" => grade >= 4,
        "DDR3-1866-2133 " => grade >= 4,
        other => panic!("derating grade range {other}"),
    };
    DERATING
        .iter()
        .filter(|c| c.kind == kind && c.threshold == threshold && want(c.grades))
        .map(|c| (c.slew_milli, c.ref_slew_milli, c.d_setup_ps, c.d_hold_ps))
        .collect()
}

/// Bilinear interpolation of the derating at (slew, ref_slew); `Err` when a corner is a "not supported" cell.
pub fn derate(
    kind: &str,
    threshold: &str,
    grade: usize,
    slew: i64,
    ref_slew: i64,
) -> Result<(i64, i64), String> {
    let c = cells(kind, threshold, grade);
    if c.is_empty() {
        return Err(format!(
            "no {kind} derating table for {threshold} at {}",
            crate::spec::GRADES[grade]
        ));
    }
    let mut slews: Vec<i64> = c.iter().map(|x| x.0).collect();
    slews.sort_unstable();
    slews.dedup();
    let mut refs: Vec<i64> = c.iter().map(|x| x.1).collect();
    refs.sort_unstable();
    refs.dedup();
    let bracket = |v: &[i64], x: i64| -> Option<(i64, i64)> {
        if x < v[0] || x > *v.last().unwrap() {
            return None;
        }
        let hi = *v.iter().find(|&&a| a >= x).unwrap();
        let lo = *v.iter().rev().find(|&&a| a <= x).unwrap();
        Some((lo, hi))
    };
    let (s0, s1) = bracket(&slews, slew)
        .ok_or_else(|| format!("{kind}: slew {slew} mV/ns outside the table"))?;
    let (r0, r1) = bracket(&refs, ref_slew)
        .ok_or_else(|| format!("{kind}: reference slew {ref_slew} mV/ns outside the table"))?;
    let get = |s: i64, r: i64| c.iter().find(|x| x.0 == s && x.1 == r).map(|x| (x.2, x.3));
    let corner = |s: i64, r: i64| {
        get(s, r).ok_or_else(|| {
            format!("{kind}: ({s}, {r}) mV/ns is a not-supported cell of the derating table")
        })
    };
    let (a, b, c2, d) = (
        corner(s0, r0)?,
        corner(s0, r1)?,
        corner(s1, r0)?,
        corner(s1, r1)?,
    );
    let lerp = |p: i64, q: i64, lo: i64, hi: i64, x: i64| -> i128 {
        if lo == hi {
            p as i128 * 1000
        } else {
            (p as i128 * (hi - x) as i128 + q as i128 * (x - lo) as i128) * 1000 / (hi - lo) as i128
        }
    };
    let comp = |sel: fn(&(i64, i64)) -> i64| -> i64 {
        let (va, vb, vc, vd) = (sel(&a), sel(&b), sel(&c2), sel(&d));
        let top = lerp(va, vb, r0, r1, ref_slew);
        let bot = lerp(vc, vd, r0, r1, ref_slew);
        let v = if s0 == s1 {
            top
        } else {
            (top * (s1 - slew) as i128 + bot * (slew - s0) as i128) / (s1 - s0) as i128
        };
        ((v + 500).div_euclid(1000)) as i64
    };
    Ok((comp(|x| x.0), comp(|x| x.1)))
}

/// Total setup and hold of a data bit in ps for a grade: (tDS_total, tDH_total).
pub fn totals(
    grade: usize,
    tds_base: i64,
    tdh_base: i64,
    level: Level,
    cfg: &EyeCfg,
) -> Result<(i64, i64), String> {
    let (ds, dh) = derate(
        "tDS/tDH",
        threshold_name(level),
        grade,
        cfg.dq_slew_milli,
        cfg.dqs_slew_milli,
    )?;
    Ok((tds_base + ds, tdh_base + dh))
}
