// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JESD209-4E tables as data: the timing rows (generated, `generated.rs`), the latency bands (Tables 100/101/167), the nWR tables
//! (MR1 Table 17) and the density geometry (Tables 3-6, 118). All values are checked against docs/ref/lpddr4 by `tests/kat_tables.rs`.

use crate::generated::PARAMS;

/// How the `ns`, `nck` and `tck` terms of a row combine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comb {
    /// max(ns, nck x tCK)
    Max,
    /// min(ns, nck x tCK)
    Min,
    Ns,
    Nck,
    Tck,
}

/// One row of `timing.toml` (generated): `ns` is in ps (milli-ns), `tck` in millionths of tCK, -1 = absent.
#[derive(Clone, Copy, Debug)]
pub struct P {
    pub name: &'static str,
    pub max: bool,
    pub ns: i64,
    pub nck: i64,
    pub tck: i64,
    pub comb: Comb,
    pub rates: &'static [u32],
    pub width: u32,
    pub density: u32,
    pub src: &'static str,
}

impl P {
    /// The row resolved at clock period `tck_ps`, in ps.
    pub fn ps(&self, tck_ps: i64) -> i64 {
        let ns = if self.ns >= 0 { Some(self.ns) } else { None };
        let ck = if self.nck >= 0 { Some(self.nck * tck_ps) } else { None };
        match self.comb {
            Comb::Max => ns.into_iter().chain(ck).max().unwrap_or(0),
            Comb::Min => ns.into_iter().chain(ck).min().unwrap_or(0),
            Comb::Ns => ns.unwrap_or(0),
            Comb::Nck => ck.unwrap_or(0),
            Comb::Tck => ((self.tck as i128 * tck_ps as i128 + 999_999) / 1_000_000) as i64,
        }
    }
}

/// Data rate classes of the speed bins (MT/s).
pub const RATES: [u32; 8] = [533, 1066, 1600, 2133, 2667, 3200, 3733, 4267];

/// The shortest clock period a data rate class guarantees (tCK(avg)min, ps): 1 / (rate / 2).
pub fn tck_min_ps(rate: u32) -> i64 {
    match rate {
        533 => 3750,
        1066 => 1875,
        1600 => 1250,
        2133 => 938,
        2667 => 750,
        3200 => 625,
        3733 => 536,
        4267 => 468,
        r => (2_000_000 / r as i64).max(1),
    }
}

/// Resolved timing rows for one (data rate, byte-mode width, density per channel) configuration.
#[derive(Clone, Copy, Debug)]
pub struct Timings {
    pub rate: u32,
    /// 16 (x16 channel) or 8 (byte mode).
    pub width: u32,
    /// Density per channel in Gb.
    pub density: u32,
}

impl Timings {
    pub fn new(rate: u32, width: u32, density: u32) -> Timings {
        Timings { rate, width, density }
    }

    /// The row `name` (min or max side) that applies to this configuration.
    pub fn row(&self, name: &str, max: bool) -> Option<&'static P> {
        PARAMS.iter().find(|p| {
            p.name == name
                && p.max == max
                && (p.rates.is_empty() || p.rates.contains(&self.rate))
                && (p.width == 0 || p.width == self.width)
                && (p.density == 0 || p.density == self.density)
        })
    }

    /// The limit `name` at clock period `tck_ps` (ps; panics for an unknown name: the registry test pins every name).
    pub fn ps(&self, name: &str, max: bool, tck_ps: i64) -> i64 {
        let p = self.row(name, max).unwrap_or_else(|| panic!("lpddr4: no timing row {name} (max = {max}) for {self:?}"));
        p.ps(tck_ps)
    }

    pub fn min_ps(&self, name: &str, tck_ps: i64) -> i64 {
        self.ps(name, false, tck_ps)
    }
    pub fn max_ps(&self, name: &str, tck_ps: i64) -> i64 {
        self.ps(name, true, tck_ps)
    }
}

/// Number of rows of `timing.toml` (generated).
pub const PARAMS_COUNT: usize = PARAMS.len();

/// Names of every timing row (for the registry tests).
pub fn param_names() -> Vec<&'static str> {
    let mut v: Vec<&str> = PARAMS.iter().map(|p| p.name).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// One latency band: valid for `lower < f <= upper` (MHz). Tables 100/101.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lat {
    pub lower: u32,
    pub upper: u32,
    pub rl: u32,
    pub rl_dbi: u32,
    pub wl_a: u32,
    pub wl_b: u32,
    pub nwr: u32,
    pub nrtp: u32,
}

#[allow(clippy::too_many_arguments)] // a row of Tables 100/101 has eight columns; a struct literal per row would obscure the table
const fn l(lower: u32, upper: u32, rl: u32, rl_dbi: u32, wl_a: u32, wl_b: u32, nwr: u32, nrtp: u32) -> Lat {
    Lat { lower, upper, rl, rl_dbi, wl_a, wl_b, nwr, nrtp }
}

/// Table 100 (x16 mode), p.97.
pub const LAT_X16: [Lat; 8] = [
    l(10, 266, 6, 6, 4, 4, 6, 8),
    l(266, 533, 10, 12, 6, 8, 10, 8),
    l(533, 800, 14, 16, 8, 12, 16, 8),
    l(800, 1066, 20, 22, 10, 18, 20, 8),
    l(1066, 1333, 24, 28, 12, 22, 24, 10),
    l(1333, 1600, 28, 32, 14, 26, 30, 12),
    l(1600, 1866, 32, 36, 16, 30, 34, 14),
    l(1866, 2133, 36, 40, 18, 34, 40, 16),
];

/// Table 101 (byte mode), p.97.
pub const LAT_X8: [Lat; 8] = [
    l(10, 266, 6, 6, 4, 4, 6, 8),
    l(266, 533, 10, 12, 6, 8, 12, 8),
    l(533, 800, 16, 18, 8, 12, 16, 8),
    l(800, 1066, 22, 24, 10, 18, 22, 8),
    l(1066, 1333, 26, 30, 12, 22, 28, 10),
    l(1333, 1600, 32, 36, 14, 26, 32, 12),
    l(1600, 1866, 36, 40, 16, 30, 38, 14),
    l(1866, 2133, 40, 44, 18, 34, 44, 16),
];

/// nWR per MR1 OP[6:4] code: [scaling level 0, scaling level 1] for x16 (Table 17 (p.45-46)).
pub const NWR_X16: [[u32; 8]; 2] = [[6, 10, 16, 20, 24, 30, 34, 40], [11, 19, 29, 38, 46, 56, 64, 75]];
/// nWR per code for byte mode.
pub const NWR_X8: [[u32; 8]; 2] = [[6, 12, 16, 22, 28, 32, 38, 44], [11, 21, 29, 40, 50, 58, 68, 79]];

/// ODT latencies (Table 167 (p.253)): (lower, upper, ODTLon A, ODTLon B, ODTLoff A, ODTLoff B), -1 = N/A.
pub const ODT_LAT: [(u32, u32, i32, i32, i32, i32); 8] = [
    (10, 266, -1, -1, -1, -1),
    (266, 533, -1, -1, -1, -1),
    (533, 800, -1, 6, -1, 22),
    (800, 1066, 4, 12, 20, 28),
    (1066, 1333, 4, 14, 22, 32),
    (1333, 1600, 6, 18, 24, 36),
    (1600, 1866, 6, 20, 26, 40),
    (1866, 2133, 8, 24, 28, 44),
];

/// The latency band index of a clock period (ps): f = 1 / tCK in MHz, band `lower < f <= upper`.
pub fn band_of_tck(tck_ps: i64) -> Option<usize> {
    if tck_ps <= 0 {
        return None;
    }
    // The band limits are the nominal frequencies of the speed bins (533 = 533.33 MHz, 1066 = 1066.67 MHz, 2133 = 2133.33 MHz): the
    // clock frequency is compared as an integer number of MHz rounded down (defined here).
    let mut f = (1_000_000_f64 / tck_ps as f64 + 1e-6).floor() as u32;
    if (2134..=2137).contains(&f) {
        f = 2133; // tCK(avg)min of LPDDR4-4267 is printed as 468 ps (2136.8 MHz) for the 2133.33 MHz band (Table 218)
    }
    LAT_X16.iter().position(|b| b.lower < f && f <= b.upper)
}

/// Density geometry per channel (Tables 3-6, 118).
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// Density per channel in Gb.
    pub gb: u32,
    pub rows: u32,
    /// Row address bits on the CA bus (R0..R(n-1)).
    pub row_bits: u32,
    /// MR8 OP[5:2] density code of a dual channel die with this per-channel density (Table 33).
    pub mr8_dual: u32,
}

pub fn geometry(density_per_channel_gb: u32) -> Option<Geometry> {
    let (rows, bits, code) = match density_per_channel_gb {
        1 => (8192, 13, 0b1100),
        2 => (16384, 14, 0b0000),
        3 => (24576, 15, 0b0001),
        4 => (32768, 15, 0b0010),
        6 => (49152, 16, 0b0011),
        8 => (65536, 16, 0b0100),
        12 => (98304, 17, 0b0101),
        16 => (131072, 17, 0b0110),
        _ => return None,
    };
    Some(Geometry { gb: density_per_channel_gb, rows, row_bits: bits, mr8_dual: code })
}
