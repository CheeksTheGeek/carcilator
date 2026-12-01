// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration and the band / latency / timing resolution of JESD209-6 (Tables 49-72, 289, 414-423).

use crate::generated::{BANDS, CCD_SAME_BG, CORE_AC, LATENCY, TRFC_NS};

/// What a violation does: reported and counted (default) or fatal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    Report,
    Strict,
}

/// Value of a never-written cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u8),
}

/// Model options (everything not fixed by the specification).
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Shortened power-up waits for simulation (0 = the JESD209-6 values: tINIT1 200 us, tINIT3 4 ms): RESET_n low time, CS low time after RESET_n high. **Defined here.**
    pub fast_init: Option<(u64, u64)>,
    /// PRAC alert-back-off threshold (activations of one row before ALERT): BAT / the counter threshold are TBD in the spec. **Defined here.**
    pub prac_threshold: u32,
    /// ABO_Delay (activations between two alert back-offs per bank): TBD in the spec. **Defined here.**
    pub abo_delay_acts: u32,
    /// tABO_PW (alert pulse width, ns): TBD in the spec. **Defined here** as tABO_ACT + the RFMab recovery.
    pub abo_pw_ns: u32,
    /// Device supports only the static efficiency mode (MR0 OP[2]=1).
    pub static_eff: bool,
    /// This die is sub-channel 1 of a mixed package (MR0 OP[3]) for static-efficiency devices.
    pub sub_ch_id: u8,
    /// Case temperature in C reported through MR4 (refresh multiplier).
    pub temp_c: i32,
    /// tWCK2DQO the read data lags the WCK edge: 0 in the model (the shell may add delay). **Defined here.**
    pub wck2dqo_ps: u32,
    /// Clock stop windows (JESD209-6 Tables 303 / 306): a gap of more than eight clock periods between two CK_t rising edges is a clock stop; the stop and the restart are
    /// checked against tSRECK, tCSLCK and tCKSSR. Off by default (**defined here**): a bench that moves time without clocking would otherwise be read as stopping the clock.
    pub clock_stop: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            fast_init: None,
            prac_threshold: 1024,
            abo_delay_acts: 4,
            abo_pw_ns: 1000,
            static_eff: false,
            sub_ch_id: 0,
            temp_c: 25,
            wck2dqo_ps: 0,
            clock_stop: false,
        }
    }
}

/// Die density in Gb (4, 6, 8, 12, 16, 24, 32, 48, 64): 2 sub-channels, so a sub-channel holds half (Table 2/3).
#[derive(Clone, Debug)]
pub struct Config {
    pub tck_ps: u32,
    pub density_gb: u16,
    pub opt: Options,
}

#[derive(Debug)]
pub struct ConfigError(pub String);
impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Band index (MR1 OP[4:0] value) whose CK range contains `tck_ps` (lower exclusive, upper inclusive; Table 289).
pub fn band_of_tck(tck_ps: u32) -> Option<usize> {
    let f_khz = 1_000_000_000u64 / tck_ps as u64; // kHz
    BANDS.iter().position(|b| f_khz > b.ck_lo_mhz as u64 * 1000 && f_khz <= b.ck_hi_mhz as u64 * 1000 + 999)
}

impl Config {
    pub fn new(tck_ps: u32, density_gb: u16, opt: Options) -> Result<Config, ConfigError> {
        if ![4, 6, 8, 12, 16, 24, 32, 48, 64].contains(&density_gb) {
            return Err(ConfigError(format!("density {density_gb} Gb is not an LPDDR6 density")));
        }
        if tck_ps < 4 || !tck_ps.is_multiple_of(4) {
            return Err(ConfigError(format!("tCK {tck_ps} ps must be a multiple of 4 ps (WCK half period is tCK/4)")));
        }
        Ok(Config { tck_ps, density_gb, opt })
    }

    /// Rows per sub-channel bank (Table 2/3): 8192 for 4 Gb die, scaling with density.
    pub fn rows(&self) -> u32 {
        match self.density_gb {
            4 => 8192,
            6 => 12288,
            8 => 16384,
            12 => 24576,
            16 => 32768,
            24 => 49152,
            32 => 65536,
            48 => 98304,
            _ => 131072,
        }
    }
    pub fn trfc_ab_ns(&self) -> Option<u32> {
        TRFC_NS.iter().find(|r| r.0 as u16 == self.density_gb).map(|r| r.1 as u32).filter(|v| *v != 0)
    }
    pub fn trfc_db_ns(&self) -> Option<u32> {
        TRFC_NS.iter().find(|r| r.0 as u16 == self.density_gb).map(|r| r.2 as u32).filter(|v| *v != 0)
    }
    pub fn ps_to_nck(&self, ps: i64) -> i64 {
        if ps <= 0 { 0 } else { (ps + self.tck_ps as i64 - 1) / self.tck_ps as i64 }
    }
    pub fn ns_to_nck(&self, ns: f64) -> i64 {
        self.ps_to_nck((ns * 1000.0).round() as i64)
    }
    /// Max(ns, n nCK) in nCK.
    pub fn max_ns_nck(&self, ns: f64, n: i64) -> i64 {
        self.ns_to_nck(ns).max(n)
    }
}

/// The mode-dependent selection that picks a row of Tables 49-72 / 414-423.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Variant {
    pub rdbi: bool,
    pub eff: bool,
    pub dvfsl: bool,
    pub wlp: bool,
    pub rlp: bool,
    pub wls_b: bool,
}

/// RL, WL, nWTP, nRTP(BL24), nRTP(BL48), nACU for a band (Tables 49-72); `None` = TBD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    pub rl: i64,
    pub wl: i64,
    pub nwtp: i64,
    pub nrtp24: i64,
    pub nrtp48: i64,
    pub nacu: i64,
}

pub fn latency(v: Variant, band: usize) -> Option<Latency> {
    let key = (v.rdbi && !v.rlp) as u8 | (v.eff as u8) << 1 | (v.dvfsl as u8) << 2 | (v.wlp as u8) << 3 | (v.rlp as u8) << 4;
    let (_, rows) = LATENCY.iter().find(|(k, _)| *k == key)?;
    let r = rows.get(band)?;
    if r.iter().any(|x| *x < 0) {
        return None;
    }
    Some(Latency { rl: r[0] as i64, wl: if v.wls_b { r[2] } else { r[1] } as i64, nwtp: r[3] as i64, nrtp24: r[4] as i64, nrtp48: r[5] as i64, nacu: r[6] as i64 })
}

/// BL/n and BL/n_min / BL/n_max for a burst of `bl48` (Tables 381/382). Returns (bl_n_same_bg, bl_n_diff_bg, bl_n_min, bl_n_max).
pub fn bl_n(band: usize, bl48: bool) -> (i64, i64, i64, i64) {
    let base = if bl48 { 12 } else { 6 };
    let ccd = CCD_SAME_BG[band][bl48 as usize];
    let same = if ccd > 0 { ccd as i64 } else { base };
    let (mn, mx) = if BANDS[band].ck_hi_mhz <= 1600 {
        (base, base)
    } else if bl48 {
        (18, 24)
    } else {
        (6, 12)
    };
    (same, base, mn, mx)
}

/// Core AC (Tables 414-423) in ns for the variant; index per `CORE_AC`.
pub fn core_ac(v: Variant) -> [f64; 9] {
    CORE_AC[(v.dvfsl as usize) << 2 | (v.wlp as usize) << 1 | v.eff as usize]
}
