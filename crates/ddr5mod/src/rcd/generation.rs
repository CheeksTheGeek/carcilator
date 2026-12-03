// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The six registering clock driver generations and their per-speed-band limits.
//!
//! Source: Table "Input Timing requirements" (tMRD, tMRD_L, tMRD_L2, tMRC, tMRD2N*, tMRC2N, fCLOCK) and "Output timing requirements"
//! (tPDM, tPDM2N) of JESD82-511 (DDR5RCD01) .. JESD82-516 (DDR5RCD06). The columns of each table are speed bands; the bands are
//! numbered here by the fCLOCK maximum of the column (`BAND_FMAX_MHZ`). RCD01 has one more column (4400) than bands: bands 0 and 1
//! carry the same limits (RCD01: 3200~4000 and 4400, 4800 share every limit; RCD02..06: the 2436 MHz band repeats the 2030 limits).

use crate::mutation::lim;

/// fCLOCK maximum (MHz) of each speed band: Table 190 (JESD82-511) `Application frequency` and its continuation in 512..516.
pub const BAND_FMAX_MHZ: [i64; 7] = [2030, 2436, 2842, 3248, 3654, 4060, 4669];
/// Application fCLOCK minimum (MHz), Table 190.
pub const FCLOCK_MIN_MHZ: i64 = 1400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gen {
    R01,
    R02,
    R03,
    R04,
    R05,
    R06,
}

impl Gen {
    pub const ALL: [Gen; 6] = [Gen::R01, Gen::R02, Gen::R03, Gen::R04, Gen::R05, Gen::R06];
    pub fn name(self) -> &'static str {
        ["DDR5RCD01", "DDR5RCD02", "DDR5RCD03", "DDR5RCD04", "DDR5RCD05", "DDR5RCD06"][self as usize]
    }
    pub fn spec(self) -> &'static str {
        ["JESD82-511", "JESD82-512", "JESD82-513", "JESD82-514", "JESD82-515", "JESD82-516"][self as usize]
    }
    pub fn from_index(i: i64) -> Option<Gen> {
        Gen::ALL.get(usize::try_from(i).ok()?).copied()
    }
    /// Highest speed band the generation covers (its last Application-frequency column).
    pub fn max_band(self) -> usize {
        [1, 2, 3, 4, 5, 6][self as usize]
    }
    /// Highest data rate (MT/s) of the generation: twice fCLOCK max of the last column, rounded to the standard grade (4800, 5600, ...).
    pub fn max_rate(self) -> i64 {
        [4800, 5600, 6400, 7200, 8000, 9200][self as usize]
    }
    /// tPDM / tPDM2N window in ps (Table 191): 0.95~1.25 ns for RCD01 and RCD02, 0.9~1.2 ns from RCD03.
    pub fn tpdm_ps(self) -> (i64, i64) {
        let (lo, hi) = if self <= Gen::R02 { (950, 1250) } else { (900, 1200) };
        (lim("tpdm_min", lo), lim("tpdm_max", hi))
    }
}

/// Speed band of a clock period (ps): the first band whose fCLOCK maximum covers `1e6 / tck_ps` MHz; `None` above the last band.
pub fn band_of(tck_ps: i64) -> Option<usize> {
    let f = 1_000_000 / tck_ps.max(1);
    BAND_FMAX_MHZ.iter().position(|&m| f <= m)
}

/// Control-word spacing limits (nCK) of one band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CwTimes {
    pub tmrd: i64,
    pub tmrd_l: i64,
    pub tmrd_l2: i64,
    pub tmrc: i64,
}

const MRD: [i64; 7] = [8, 8, 10, 12, 14, 16, 18];
const MRD_L: [i64; 7] = [16, 16, 20, 24, 28, 32, 36];
const MRD_L2: [i64; 7] = [32, 32, 40, 48, 56, 64, 72];
const MRC: [i64; 7] = [32, 32, 40, 48, 56, 64, 72];
const MRD2N: [i64; 7] = [16, 16, 20, 24, 28, 32, 36];
const MRD2N_L: [i64; 7] = [24, 24, 30, 36, 42, 48, 54];
const MRD2N_L2: [i64; 7] = [50, 50, 65, 75, 85, 95, 105];
const MRC2N: [i64; 7] = [40, 40, 50, 60, 70, 80, 90];

/// tMRD family of a band for DDR (`sdr = false`) or SDR/2N (`sdr = true`) host operation. The legible columns of every generation's table
/// follow these arrays; the last two bands of tMRC (RCD06: the 4060 / 4669 columns of tMRC) and tMRC2N follow the legible progression
/// (+8 per band, +10 per band for 2N): "defined here" where the text row is not legible.
pub fn cw_times(band: usize, sdr: bool) -> CwTimes {
    let b = band.min(6);
    if sdr {
        CwTimes {
            tmrd: lim("tmrd2n", MRD2N[b]),
            tmrd_l: lim("tmrd2n_l", MRD2N_L[b]),
            tmrd_l2: lim("tmrd2n_l2", MRD2N_L2[b]),
            tmrc: lim("tmrc2n", MRC2N[b]),
        }
    } else {
        CwTimes { tmrd: lim("tmrd", MRD[b]), tmrd_l: lim("tmrd_l", MRD_L[b]), tmrd_l2: lim("tmrd_l2", MRD_L2[b]), tmrc: lim("tmrc", MRC[b]) }
    }
}

/// ALERT_n pulse width for a parity error (Tables 100~103 of 511..516): min = 0.03 x data rate (nCK) (96 at DDR5-3200 ... 276 at
/// DDR5-9200 in the legible tables), max = 2 x min.
pub fn alert_pulse_nck(rate_mts: i64) -> (i64, i64) {
    (lim("alert_pw_min", rate_mts * 3 / 100), lim("alert_pw_max", rate_mts * 6 / 100))
}
