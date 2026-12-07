// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration of a quad channel and the resolution of timing.toml into the limits the checker uses (SD7).
//!
//! Time bases: the PHY works in femtoseconds and UI (one WCK edge = 1 UI = tWCK/2); the HBM channel core works in **ticks**
//! (one internal CK edge = half a CK period = 8 UI = tick); `nCK` = 2 ticks. Analog limits (ns) are converted with the
//! rounding of §6.3.2.4 (half-cycle for tRAS/tRTP/tWR/tRP, whole cycles for everything else).

use crate::generated::{SPEED_BINS, SpeedBin, TIMING_ROWS, TimingRow};
use std::collections::BTreeMap;

/// Stack height (number of DRAM dies): SIDs and banks per pseudo channel (Table 4 (p.7), Table 5 (p.8)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Height {
    H4,
    H8,
    H12,
    H16,
}
impl Height {
    pub fn sids(self) -> u32 {
        match self {
            Height::H4 => 1,
            Height::H8 => 2,
            Height::H12 => 3,
            Height::H16 => 4,
        }
    }
    pub fn banks_per_pc(self) -> u32 {
        16 * self.sids()
    }
}

/// Die density (Table 4): 24 Gb or 32 Gb per die.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Die {
    Gb24,
    Gb32,
}

/// Fixed configuration of one quad channel.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Index into [`SPEED_BINS`].
    pub bin: usize,
    /// WCK period in fs (even: a UI is half of it).
    pub wck_period_fs: u64,
    pub height: Height,
    pub die: Die,
    /// Quad channel a..h = 0..7 (choice M9).
    pub quad: u8,
    /// Command and address latency AW_L, 1 or 2 nCK (Table 7).
    pub aw_l: u32,
}

impl Config {
    /// A configuration at the bin's own maximum WCK frequency.
    pub fn new(bin: usize, height: Height, die: Die) -> Config {
        let b = &SPEED_BINS[bin];
        let period = (1.0e6 / b.fwck_max_ghz).ceil() as u64; // fs
        Config { bin, wck_period_fs: period + (period & 1), height, die, quad: 0, aw_l: 2 }
    }
    /// A configuration of a bin at an explicit WCK period.
    pub fn at_period(bin: usize, wck_period_fs: u64, height: Height, die: Die) -> Config {
        Config { bin, wck_period_fs, height, die, quad: 0, aw_l: 2 }
    }
    pub fn ui_fs(&self) -> u64 {
        self.wck_period_fs / 2
    }
    pub fn tck_fs(&self) -> u64 {
        self.wck_period_fs * 8
    }
    /// One tick = half an internal CK period.
    pub fn tick_fs(&self) -> u64 {
        self.wck_period_fs * 4
    }
    pub fn bin_info(&self) -> &'static SpeedBin {
        &SPEED_BINS[self.bin]
    }
    /// HBM channels of the quad (choice M9).
    pub fn channels(&self) -> [u8; 4] {
        let q = self.quad;
        let base = [0u8, 8, 1, 9, 2, 10, 3, 11][q as usize % 8];
        [base, base + 4, base + 16, base + 20]
    }
    /// Density code of DEVICE_ID[43:40] (Table 4 note 7).
    pub fn density_code(&self) -> u8 {
        let h = match self.height {
            Height::H4 => 0,
            Height::H8 => 1,
            Height::H12 => 2,
            Height::H16 => 3,
        };
        (h << 1) | matches!(self.die, Die::Gb32) as u8
    }
    /// tRFCab in ns (Table 90 / Table 81).
    pub fn trfcab_ns(&self) -> f64 {
        let h = match self.height {
            Height::H4 => 4,
            Height::H8 => 8,
            Height::H12 => 12,
            Height::H16 => 16,
        };
        let d = if self.die == Die::Gb24 { 24 } else { 32 };
        row_exact(&format!("tRFCab:{d}Gb/{h}H"), "*").and_then(|r| r.min).expect("tRFCab row")
    }
    pub fn trfcpb_ns(&self) -> f64 {
        let d = if self.die == Die::Gb24 { 24 } else { 32 };
        row_exact(&format!("tRFCpb:{d}Gb"), "*").and_then(|r| r.min).unwrap_or(240.0)
    }
}

/// How a violation is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Record and continue (default).
    Report,
    /// Panic on the first violation.
    Strict,
}

/// Value of never-written cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u32),
}

/// Model options.
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Scale of the power-up waits tINIT1, tINIT3, tPW_RESET, tRES (choice M11): 1.0 = the standard's values.
    pub init_scale: f64,
    /// DEVICE_ID RFM bit (refresh management required), ARFM bit, default RAAIMT code (000 = 32 ... 110 = 80), RAAMMT code, RAADEC bit.
    pub rfm: bool,
    pub arfm: bool,
    pub raaimt_code: u8,
    pub raammt_code: u8,
    pub raadec: bool,
    /// DEVICE_ID optional features.
    pub ecs_flag: bool,
    pub extended_mr: bool,
    pub per_pc_vrefd: bool,
    pub brc_max: u8,
    /// Error severity filter ERRTH (Table 60).
    pub errth: u32,
    /// Catastrophic trip point in degrees C.
    pub trip_c: i32,
    /// Overrides of timing.toml rows by id (value in the row's unit: ns, nCK, ps ...), e.g. `("tRRDL", 4.0)`.
    pub overrides: BTreeMap<String, f64>,
    /// Latency defaults programmed by `Quad::program_defaults` helpers in tests; not used by the model itself.
    pub serial_no: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            init_scale: 1.0,
            rfm: false,
            arfm: true,
            raaimt_code: 0,
            raammt_code: 0,
            raadec: false,
            ecs_flag: true,
            extended_mr: true,
            per_pc_vrefd: false,
            brc_max: 2,
            errth: 0,
            trip_c: 120,
            overrides: BTreeMap::new(),
            serial_no: 0x5B4D_0000_0000_0001,
        }
    }
}

pub fn row_exact(id: &str, bin: &str) -> Option<&'static TimingRow> {
    TIMING_ROWS.iter().find(|r| r.id == id && (r.bin == bin || r.bin == "*"))
}

/// The row of a parameter for a configuration's bin (bin-specific rows win over "*").
pub fn row(id: &str, bin: &str) -> Option<&'static TimingRow> {
    TIMING_ROWS.iter().find(|r| r.id == id && r.bin == bin).or_else(|| TIMING_ROWS.iter().find(|r| r.id == id && r.bin == "*"))
}

pub fn ceil_div(a: u128, b: u128) -> u64 {
    a.div_ceil(b) as u64
}

/// ns (f64) -> fs integer.
pub fn ns_fs(ns: f64) -> u128 {
    (ns * 1.0e6).round() as u128
}

/// Resolved analog limits in ticks (half CK periods), the base values of the checker. Programmed-latency-dependent limits are
/// computed by the channel from these and the mode registers.
#[derive(Clone, Debug)]
pub struct Limits {
    pub tick_fs: u64,
    pub trc: u64,
    pub tras: u64,
    pub tras_max: u64,
    pub trp: u64,
    pub trcdrd: u64,
    pub trcdwr: u64,
    pub trrds: u64,
    pub trrdl: u64,
    pub tfaw: u64,
    /// tRTP and tWR with half-cycle rounding (§6.3.2.4), in ticks.
    pub trtp: u64,
    pub twr: u64,
    /// RU(tWR/tCK) and RU(tRP/tCK), RU(tRAS/tCK), RU(tRTP/tCK) in nCK (for the MR minimums and WL/RL formulas).
    pub twr_ck: u32,
    pub trp_ck: u32,
    pub tras_ck: u32,
    pub trtp_ck: u32,
    pub tppd: u64,
    pub tccds: u64,
    pub tccdl: u64,
    pub tccdr: u64,
    pub twtrs: u64,
    pub twtrl: u64,
    pub trfcab: u64,
    pub trfcpb: u64,
    pub trrefd: u64,
    pub trefi: u64,
    pub tcpded: u64,
    pub tpd: u64,
    pub tpd_max: u64,
    pub txp: u64,
    pub tcksr: u64,
    pub txs: u64,
    pub txsmrs: u64,
    pub txsmrsf: u64,
    pub tmrd: u64,
    pub tmod: u64,
    pub tdrfm2pre: u64,
    pub trrf: u64,
    pub tras_extra: u64,
}

impl Limits {
    pub fn new(cfg: &Config, opts: &Options) -> Limits {
        let bin = cfg.bin_info().name;
        let tick = cfg.tick_fs() as u128;
        let tck = cfg.tck_fs() as u128;
        let ov = |id: &str, def: f64| -> f64 { opts.overrides.get(id).copied().unwrap_or(def) };
        let get = |id: &str| -> f64 {
            let r = row(id, bin).unwrap_or_else(|| panic!("timing.toml has no row {id}"));
            ov(id, r.min.unwrap_or(0.0))
        };
        // whole-cycle conversion of an ns value to nCK / ticks, half-cycle conversion to ticks
        let ck = |ns: f64| -> u64 { ceil_div(ns_fs(ns), tck) };
        let half = |ns: f64| -> u64 { ceil_div(ns_fs(ns), tick) };
        let maxck = |nck: u64, ns: f64| -> u64 { nck.max(ck(ns)) };
        let refi_us = ov("tREFI", row("tREFI", bin).and_then(|r| r.max).expect("tREFI row"));
        let refi_ns = refi_us * 1000.0;
        let trefi_ticks = (ns_fs(refi_ns) / tick) as u64;
        let trfcab_ns = ov("tRFCab", cfg.trfcab_ns());
        let trfcpb_ns = ov("tRFCpb", cfg.trfcpb_ns());
        let trc_ns = get("tRC");
        let tras_ns = get("tRAS");
        let trp_ns = get("tRP");
        let tras = half(tras_ns);
        let trp = half(trp_ns);
        let trc = (2 * ck(trc_ns)).max(tras + trp);
        let tcpded_ck = maxck(10, ov("tCPDED", 7.5));
        Limits {
            tick_fs: cfg.tick_fs(),
            trc,
            tras,
            tras_max: 9 * trefi_ticks,
            trp,
            trcdrd: 2 * ck(get("tRCDRD")),
            trcdwr: 2 * ck(get("tRCDWR")),
            trrds: 2 * ck(get("tRRDS")),
            trrdl: 2 * ck(get("tRRDL")),
            tfaw: 2 * ck(get("tFAW")),
            trtp: half(get("tRTP")),
            twr: half(get("tWR")),
            twr_ck: ck(get("tWR")) as u32,
            trp_ck: ck(trp_ns) as u32,
            tras_ck: ck(tras_ns) as u32,
            trtp_ck: ck(get("tRTP")) as u32,
            tppd: 2 * get("tPPD") as u64,
            tccds: 2 * get("tCCDS") as u64,
            tccdl: 2 * maxck(4, 2.5),
            tccdr: 2 * get("tCCDR") as u64,
            twtrs: 2 * ck(get("tWTRS")),
            twtrl: 2 * ck(get("tWTRL")),
            trfcab: 2 * ck(trfcab_ns),
            trfcpb: 2 * ck(trfcpb_ns),
            trrefd: 2 * maxck(3, 8.0),
            trefi: trefi_ticks,
            tcpded: 2 * tcpded_ck,
            tpd: 2 * (tcpded_ck + 6),
            tpd_max: 9 * trefi_ticks,
            txp: 2 * maxck(10, 7.5),
            tcksr: 2 * (tcpded_ck + 6),
            txs: 2 * maxck(10, trfcab_ns + 10.0),
            txsmrs: 2 * maxck(10, 15.0),
            txsmrsf: 2 * ck(get("tXSMRSF")),
            tmrd: 2 * get("tMRD") as u64,
            tmod: 2 * get("tMOD") as u64,
            tdrfm2pre: half(get("tDRFM2PRE")),
            trrf: half(get("tRRF")),
            tras_extra: 0,
        }
    }
}

/// Init waits of the standard in fs (Table 7), scaled by `init_scale` where choice M11 applies.
#[derive(Clone, Copy, Debug)]
pub struct InitLimits {
    pub tinit1_fs: u64,
    pub tinit2_fs: u64,
    pub tinit3_fs: u64,
    pub tinit5_fs: u64,
    pub tinit10_fs: u64,
    pub tpw_reset_fs: u64,
    /// tWCK maximum (Table 89), fs
    pub twck_max_fs: i64,
    /// tWCKH / tWCKL limits (Table 89 note 42) in thousandths of the period
    pub wck_pulse_min_milli: u64,
    pub wck_pulse_max_milli: u64,
    /// tCKSRX (Table 90), nCK
    pub tcksrx_ck: u64,
}

impl InitLimits {
    pub fn new(cfg: &Config, opts: &Options) -> InitLimits {
        let bin = cfg.bin_info().name;
        let g = |id: &str, mult: f64| -> u64 {
            let r = row(id, bin).unwrap();
            let v = opts.overrides.get(id).copied().unwrap_or(r.min.unwrap());
            let fs = match r.unit {
                "ms" => v * 1.0e12,
                "us" => v * 1.0e9,
                "ns" => v * 1.0e6,
                u => panic!("unit {u}"),
            };
            (fs * mult).round() as u64
        };
        let s = opts.init_scale;
        InitLimits {
            tinit1_fs: g("tINIT1", s),
            tinit2_fs: g("tINIT2", 1.0),
            tinit3_fs: g("tINIT3", s),
            tinit5_fs: g("tINIT5", 1.0),
            tinit10_fs: g("tINIT10", 1.0),
            tpw_reset_fs: g("tPW_RESET", s),
            twck_max_fs: (row("tWCK", bin).unwrap().max.unwrap() * 1000.0).round() as i64,
            wck_pulse_min_milli: (row("tWCKH", bin).unwrap().min.unwrap() * 1000.0).round() as u64,
            wck_pulse_max_milli: (row("tWCKH", bin).unwrap().max.unwrap() * 1000.0).round() as u64,
            tcksrx_ck: row("tCKSRX", bin).unwrap().min.unwrap().round() as u64,
        }
    }
}
