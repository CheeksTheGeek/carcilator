// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing-mode tables of ONFI 5.2 (`generated.rs`, produced by `tools/onfi/gen_tables.py`) resolved to femtoseconds.
//!
//! A limit is kept in femtoseconds so that relative parameters (`0.43 tRC`) stay exact: a measured gap of `d` ps violates a minimum
//! `m` fs iff `d * 1000 < m`, and a maximum iff `d * 1000 > m`.

use crate::Ps;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Ps,
    Tck,
    Tdsc,
    Trc,
    Ui,
}

/// One table cell pair: `(value, unit)`; absolute values are picoseconds, relative values micro-units of the named period.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub iface: &'static str,
    pub mode: i32,
    pub name: &'static str,
    pub min: Option<(i64, Unit)>,
    pub max: Option<(i64, Unit)>,
}

/// Femtoseconds.
pub type Fs = i64;

/// The data interface of the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Iface {
    Sdr,
    NvDdr,
    NvDdr2,
    NvDdr3,
}

impl Iface {
    fn tables(self) -> &'static [&'static str] {
        match self {
            Iface::Sdr => &["sdr"],
            Iface::NvDdr => &["nvddr"],
            Iface::NvDdr2 | Iface::NvDdr3 => &["ddr2c", "ddr2k", "ddr2j", "ddr2i", "ddr2o"],
        }
    }
    /// Number of timing modes: NV-DDR2 0-10 (parameter page bytes 142-143 bit 10; Table 4-70 overshoot list), NV-DDR3 0-22; the
    /// timing tables (Tables 4-75..4-79) are shared.
    pub fn modes(self) -> u32 {
        match self {
            Iface::Sdr | Iface::NvDdr => 6,
            Iface::NvDdr2 => 11,
            Iface::NvDdr3 => 23,
        }
    }
}

/// tRST maxima (ps) for a page read (00h-address-30h) in progress, a program, an erase (Table 4-63 note; Tables 4-72..4-79).
/// SDR mode 0 prints one value, 5000 us (used for all three: defined here); SDR modes 1, 2, 4, 5 and NV-DDR print 15/30/500 us,
/// SDR mode 3 prints 10/30/500 us (identical in ONFI 5.0, 5.1 and 5.2, kept as printed), NV-DDR2/3 18/30/500 us (Table 4-75).
pub fn trst_max(iface: Iface, mode: u32) -> [Ps; 3] {
    match (iface, mode) {
        (Iface::Sdr, 0) => [5_000_000_000; 3],
        (Iface::Sdr, 3) => [10_000_000, 30_000_000, 500_000_000],
        (Iface::NvDdr2 | Iface::NvDdr3, _) => [18_000_000, 30_000_000, 500_000_000],
        _ => [15_000_000, 30_000_000, 500_000_000],
    }
}

/// Manual rows the table parser cannot read (`docs/ref/onfi/timing.toml` `rejects`).
const MANUAL: &[(&str, &str, Option<(i64, Unit)>, Option<(i64, Unit)>)] = &[
    // tWPRE of NV-DDR2/3 without ODT: 15 ns in ONFI 4.2 Table 4-78 and earlier; the ONFI 5.2 table print has only tWPRE2 (defined here)
    ("ddr2k", "tWPRE", Some((15_000, Unit::Ps)), None),
    // NV-DDR Table 4-74 note 4: tDQSH / tDQSL 0.4 .. 0.6 tCK (the unit column prints "tCK or 4 tDSC")
    ("nvddr", "tDQSH", Some((400_000, Unit::Tck)), Some((600_000, Unit::Tck))),
    ("nvddr", "tDQSL", Some((400_000, Unit::Tck)), Some((600_000, Unit::Tck))),
    // ODT Configure (6.25): 40 ns from the Rtt2 data cycle to the next cycle in the SDR interface
    ("sdr", "tODT", Some((40_000, Unit::Ps)), None),
    // ZQ calibration maxima (Table 4-67), every interface
    ("sdr", "tZQCL", None, Some((1_000_000, Unit::Ps))),
    ("sdr", "tZQCS", None, Some((400_000, Unit::Ps))),
    ("nvddr", "tZQCL", None, Some((1_000_000, Unit::Ps))),
    ("nvddr", "tZQCS", None, Some((400_000, Unit::Ps))),
    ("ddr2c", "tZQCL", None, Some((1_000_000, Unit::Ps))),
    ("ddr2c", "tZQCS", None, Some((400_000, Unit::Ps))),
];

/// NV-DDR nominal clock period of timing mode `m`, ps (Table 4-74 header row: 50 30 20 15 12 10 ns).
pub const NVDDR_TCK_PS: [Ps; 6] = [50_000, 30_000, 20_000, 15_000, 12_000, 10_000];

/// The resolved limits of one `(interface, timing mode)`.
#[derive(Clone, Debug)]
pub struct Timing {
    pub iface: Iface,
    pub mode: u32,
    /// Nominal period of the mode: tCK(avg) (NV-DDR), tDSC(avg) = tRC(avg) (NV-DDR2/3), tRC (SDR), ps.
    pub period: Ps,
    map: BTreeMap<&'static str, (Option<(i64, Unit)>, Option<(i64, Unit)>)>,
    /// Test-only mutation hook: `(name, is_max, ps)` offsets the minimum (or maximum) of one named limit by `ps` picoseconds.
    pub tweak: Option<(&'static str, bool, i64)>,
}

fn to_fs(c: (i64, Unit), period: Ps) -> Fs {
    match c.1 {
        Unit::Ps => c.0 * 1000,
        Unit::Tck | Unit::Tdsc | Unit::Trc => c.0 * period as i64 / 1000,
        Unit::Ui => c.0 * (period as i64 / 2) / 1000,
    }
}

impl Timing {
    pub fn new(iface: Iface, mode: u32) -> Timing {
        assert!(mode < iface.modes(), "{iface:?} has no timing mode {mode}");
        let tabs = iface.tables();
        let find = |name: &str| {
            crate::generated::ROWS.iter().find(|r| tabs.contains(&r.iface) && (r.mode == mode as i32 || r.mode == -1) && r.name == name)
        };
        let period: Ps = match iface {
            Iface::Sdr => find("tRC").and_then(|r| r.min).map(|c| c.0 as Ps).expect("tRC"),
            Iface::NvDdr => NVDDR_TCK_PS[mode as usize],
            _ => find("tRC(avg) or tRC").and_then(|r| r.min).map(|c| c.0 as Ps).expect("tRC(avg)"),
        };
        let mut map = BTreeMap::new();
        for r in crate::generated::ROWS.iter().filter(|r| tabs.contains(&r.iface) && (r.mode == mode as i32 || r.mode == -1)) {
            map.insert(r.name, (r.min, r.max));
        }
        for (t, name, mn, mx) in MANUAL {
            if tabs.contains(t) {
                map.insert(name, (*mn, *mx));
            }
        }
        if matches!(iface, Iface::NvDdr2 | Iface::NvDdr3) && mode <= 12 {
            // Table 4-79: tQH 0.37 tRC (TM0-TM12 only)
            map.insert("tQH", (Some((370_000, Unit::Trc)), None));
        }
        Timing { iface, mode, period, map, tweak: None }
    }

    /// Resolve every relative limit (`0.43 tRC`, `0.4 tCK` ...) against the host's ACTUAL average period instead of the mode's
    /// nominal one. The caller keeps the period inside the window of Table 4-74 / 4-75 text: slower than mode n-1, not slower than n.
    pub fn at_period(mut self, period: Ps) -> Timing {
        self.period = period;
        self
    }

    fn tw(&self, name: &str, max: bool) -> i64 {
        match self.tweak {
            Some((n, m, d)) if n == name && m == max => d,
            _ => 0,
        }
    }

    /// Minimum of `name` in fs, if the table gives one.
    pub fn min_fs(&self, name: &str) -> Option<Fs> {
        self.map.get(name).and_then(|v| v.0).map(|c| to_fs(c, self.period) + self.tw(name, false) * 1000)
    }

    pub fn max_fs(&self, name: &str) -> Option<Fs> {
        self.map.get(name).and_then(|v| v.1).map(|c| to_fs(c, self.period) + self.tw(name, true) * 1000)
    }

    /// tDSC(abs) minimum: tDSC(avg) min + tJITper(DQS) min (Table 4-77), fs.
    pub fn tdsc_abs_min_fs(&self) -> Fs {
        self.min_fs("tDSC(avg) or tDSC").unwrap_or(0) + self.min_fs("tJITper(DQS)").unwrap_or(0)
    }

    /// tRC(abs) minimum: tRC(avg) min + tJITper(RE_n) min (Table 4-79), fs.
    pub fn trc_abs_min_fs(&self) -> Fs {
        self.min_fs("tRC(avg) or tRC").unwrap_or(0) + self.min_fs("tJITper(RE_n)").unwrap_or(0)
    }

    /// Name of the DQ setup / hold limit of the data input burst for this mode: the relaxed value where the table gives two, the
    /// single value otherwise; None where the table gives none (modes 13-22: only the training window).
    pub fn ds_name(&self) -> Option<&'static str> {
        ["tDS_relaxed (no training)", "tDS_relaxed", "tDS (no training)", "tDS"].into_iter().find(|n| self.has_min(n))
    }

    /// Width (fs) of the DQ-stable window a data input DQS edge needs where the table has no tDS / tDH (ONFI-D10): tDS+tDH (with
    /// training) in modes 13..15, tDIVW1 (the DQ Rx mask window, 0.48 UI) in modes 16..22.
    pub fn dq_window_fs(&self) -> Option<Fs> {
        if !matches!(self.iface, Iface::NvDdr2 | Iface::NvDdr3) || self.ds_name().is_some() {
            return None;
        }
        self.min_fs("tDS+tDH (with training)").or_else(|| self.max_fs("tDIVW1"))
    }

    pub fn dh_name(&self) -> Option<&'static str> {
        ["tDH_relaxed (no training)", "tDH_relaxed", "tDH (no training)", "tDH"].into_iter().find(|n| self.has_min(n))
    }

    /// Minimum rounded UP to whole ps (the smallest legal gap in a ps simulation).
    pub fn min(&self, name: &str) -> Ps {
        let v = self.min_fs(name).unwrap_or_else(|| panic!("{:?} mode {}: no minimum for {name}", self.iface, self.mode));
        ((v.max(0) + 999) / 1000) as Ps
    }

    /// Maximum rounded DOWN to whole ps.
    pub fn max(&self, name: &str) -> Ps {
        let v = self.max_fs(name).unwrap_or_else(|| panic!("{:?} mode {}: no maximum for {name}", self.iface, self.mode));
        v.max(0).div_euclid(1000) as Ps
    }

    pub fn has_min(&self, name: &str) -> bool {
        self.min_fs(name).is_some()
    }

    pub fn has_max(&self, name: &str) -> bool {
        self.max_fs(name).is_some()
    }

    /// Does a gap of `d` ps violate the minimum of `name`?
    pub fn below_min(&self, name: &str, d: Ps) -> bool {
        match self.min_fs(name) {
            Some(m) => (d as i64) * 1000 < m,
            None => false,
        }
    }

    pub fn above_max(&self, name: &str, d: Ps) -> bool {
        match self.max_fs(name) {
            Some(m) => (d as i64) * 1000 > m,
            None => false,
        }
    }
}

/// Does any (interface, mode) of the tables give `name` a minimum (`max` = false) or a maximum? (the mutation driver skips the
/// sides a limit does not have: such a mutant changes nothing)
pub fn limit_exists(name: &str, max: bool) -> bool {
    [(Iface::Sdr, 6u32), (Iface::NvDdr, 6), (Iface::NvDdr2, 11), (Iface::NvDdr3, 23)].iter().any(|&(i, n)| {
        (0..n).any(|m| {
            let t = Timing::new(i, m);
            if max { t.has_max(name) } else { t.has_min(name) }
        })
    })
}
