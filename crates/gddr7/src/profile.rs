// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration, the DEFINED-HERE device profile and the resolution of every limit to nCK4 (docs/ref/gddr7/README.md).
//!
//! JESD239F Table 150 note 3 (p.304): blank values are vendor specific. The specification therefore gives no number for tRCD, tRP, tRAS,
//! RL, WL, ... . [`Profile`] supplies ONE self-consistent set of such numbers (a "device datasheet" for the model), documented as
//! defined here; the numbers that the specification does print (tREFI = 1.9 us, tRRF = 60 ns, tINIT*, ...) and every formula (tRC = tRAS +
//! tRP, tCCD = BL/8, tRTW, ...) are used exactly as printed. A different device is a different `Profile`.

use crate::generated::RATES;

/// How violations are handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckMode {
    /// Record every violation (readable with `take_violations`).
    #[default]
    Report,
    /// Record and make the first one available through `fatal()` (the Carcilator shell stops on it).
    Strict,
}

/// Contents of never-written array locations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Uninit {
    /// Unknown: a read returns unknown symbols (X) on the wire.
    #[default]
    X,
    Zero,
    Pattern(u32),
}

/// Channel density (Gb per channel, Table 2); rows per bank follow from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Gb4,
    Gb6,
    Gb8,
    Gb12,
    Gb16,
    Gb24,
    Gb32,
}

impl Density {
    pub fn gb(self) -> u32 {
        match self {
            Density::Gb4 => 4,
            Density::Gb6 => 6,
            Density::Gb8 => 8,
            Density::Gb12 => 12,
            Density::Gb16 => 16,
            Density::Gb24 => 24,
            Density::Gb32 => 32,
        }
    }
    /// Rows per bank (Table 2): 16384 x gb / 4 -> 16K, 24K, 32K, 48K, 64K, 96K, 128K.
    pub fn rows(self) -> u32 {
        self.gb() * 4096
    }
    /// Highest row address bit + 1.
    pub fn row_bits(self) -> u32 {
        32 - (self.rows() - 1).leading_zeros()
    }
    /// A row address range with the two top row bits both 1 does not exist at 6 / 12 / 24 Gb per channel (Table 2 notes 3, 4; §6.7.1).
    pub fn row_exists(self, row: u32) -> bool {
        if row >= 1 << self.row_bits() {
            return false;
        }
        let top2 = row >> (self.row_bits() - 2);
        !(matches!(self, Density::Gb6 | Density::Gb12 | Density::Gb24) && top2 == 3)
    }
}

/// Simulation-friendly initialisation waits (0 = the specification's value of Table 16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InitWaits {
    pub tinit1_ps: u64,
    pub tinit2_ps: u64,
}

/// Run-time options of the model (all "defined here" selections of what the specification leaves to the vendor).
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    pub init: InitWaits,
    /// Phase of the internal CK4 against the WCK rising edges after reset / CATX / sleep exit (0..=3), before the CSP command resolves it.
    pub ck4_phase: u8,
    /// IRA 43 DQ3 = 0: the extended WRCRC2ERR coding (OP[11:6]).
    pub ext_wrcrc2err: bool,
    /// IRA 43 DQ2 = 0: the extended RTPSB coding.
    pub ext_rtpsb: bool,
    /// IRA 43 DQ1: Sleep during Refresh supported.
    pub sleep_during_refresh: bool,
    /// IRA 3 DQ[3:2]: true = explicit CAPARBLK_LAT, false = implicit.
    pub explicit_caparblk: bool,
    /// Optional features supported (Info Read advertises them): SEV2ERR, DQE_HZ, CSP feedback, 32-bit scramble code.
    pub opt_sev2err: bool,
    pub opt_csp_fb: bool,
    pub opt_scramble32: bool,
    /// Initial junction temperature in degrees C (Info Read, temperature controlled self refresh).
    pub temp_c: i32,
    /// Info Read IRA 0 (Vendor ID1): revision ID [7:4] and manufacturer ID [3:0] (a generic device: the reserved code 0000B, defined here).
    pub revision_id: u8,
    pub manufacturer_id: u8,
    /// Channels of the chip in use (4 or 2): the device density of IRA 1 is channels x channel density.
    pub channels: u8,
    /// Info Read IRA 32-39 (Serial ID-1..8, vendor specific): byte n = bits [8n+7:8n].
    pub serial_id: u64,
    /// Test hook: a device whose RCK waveform is off by one step from a limit (see `rck::RckDefect`); None = the nominal device.
    pub rck_defect: Option<(crate::rck::RckDefect, i64)>,
    /// Optional management features and their test-scale knobs (ECS logging support, ECS address range, injected array errors, ...).
    pub feat: crate::mgmt::Feat,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            init: InitWaits::default(),
            ck4_phase: 0,
            ext_wrcrc2err: false,
            ext_rtpsb: false,
            sleep_during_refresh: false,
            explicit_caparblk: false,
            opt_sev2err: true,
            opt_csp_fb: true,
            opt_scramble32: true,
            temp_c: 40,
            revision_id: 0,
            manufacturer_id: 0,
            channels: 4,
            serial_id: 0,
            rck_defect: None,
            feat: crate::mgmt::Feat::default(),
        }
    }
}

/// The device profile: every value Table 150 / 151-154 leave blank. DEFINED HERE; none of these numbers is a JEDEC value.
#[derive(Clone, Debug)]
pub struct Profile {
    pub name: &'static str,
    // row access (ns)
    pub trcdrd: f64,
    pub trcdwr: f64,
    pub trcdtr: f64,
    pub tras: f64,
    pub trp: f64,
    pub trrd: f64,
    pub trrefd: f64,
    pub trtpsb: f64,
    pub twr: f64,
    pub twtr: f64,
    pub twtrsb: f64,
    // refresh (ns)
    pub trfcab_base: f64,
    pub trfcab_per_gb: f64,
    pub trfcpb: f64,
    pub tko: f64,
    pub trfmab: f64,
    pub trfmpb: f64,
    pub traasrf: f64,
    // modes (nCK4 unless ns)
    pub tmrd: i64,
    pub tmod: i64,
    pub txp: i64,
    pub tltltr: i64,
    pub tltrtr: i64,
    pub tird2ird: i64,
    pub tsr: f64,
    /// Self Refresh entry to LDFF / RDTR / WRTR (Table 150, blank vendor cells, ns, defined here; each above tCPDED and distinct).
    pub tsre2ldff: f64,
    pub tsre2rdtr: f64,
    pub tsre2wrtr: f64,
    pub tsleep: f64,
    pub tslx: f64,
    pub tslx_ecs: f64,
    /// CSP to the IRD of the ECS logs after an ECS enabled Self Refresh Sleep exit (vendor cell, ns).
    pub tcsp2ird_ecs: f64,
    /// CSP feedback (Table 125): CATX / sleep exit to ERR = 0, CSP to ERR = +1 (vendor cells, ns).
    pub tcsp_ack_pre: f64,
    /// The free running CA interval oscillator of CAOSC (§5.5.2): its period (ps; vendor specific, defined here).
    pub caosc_period_ps: u64,
    /// Hibernate Self Refresh Sleep (Table 150, vendor cells): entry to exit (us), Self Refresh Sleep entry to exit (ns), extra pause after a WCK frequency change (ns).
    pub thsleep_us: f64,
    pub tsrfslp: f64,
    pub tslxfc: f64,
    pub tcsp_ack_post: f64,
    pub tcsp_pre: f64,
    pub tcsp_post: f64,
    pub tre2: f64,
    pub tvrefca: f64,
    pub tvrefd: f64,
    pub tvs: f64,
    pub tadr_nck: i64,
    pub tdcc: i64,
    pub tref_ecs_pde: i64,
    pub tprecsp_nop2: i64,
    // latency centres (ns): the legal minimum of the programmed MR value at a rate is RU(ns / tCK4), clipped to the legal MR range
    pub rl_ns: f64,
    pub wl_ns: f64,
    pub wrcrc2err_ns: f64,
    pub capar2err_min: u32,
    pub rcken_min: u32,
    /// tRCK_HS(min) in nCK4 (the high-speed preamble length the RCK needs)
    pub rck_hs_min: i64,
    /// tRCK2LZ (ns), tRCK2HZ(max) (ns) and tMODRCK (nCK4): blank cells of Table 150 / Table 88, defined here.
    pub rck2lz_ns: f64,
    pub rck2hz_ns: f64,
    pub tmodrck: i64,
    /// tCATE (CA training entry to first sampling, ns) and tSLX_CAT (sleep exit to CA training, ns): vendor cells, defined here.
    pub tcate_ns: f64,
    pub tslx_cat_ns: f64,
}

impl Profile {
    /// The profile used by the tests and the shell unless another is given.
    pub fn defined_here() -> Profile {
        Profile {
            name: "defined-here-v1",
            trcdrd: 14.0,
            trcdwr: 10.0,
            trcdtr: 14.0,
            tras: 28.0,
            trp: 14.0,
            trrd: 4.0,
            trrefd: 8.0,
            trtpsb: 6.0,
            twr: 12.0,
            twtr: 5.0,
            twtrsb: 8.0,
            trfcab_base: 120.0,
            trfcab_per_gb: 6.0,
            trfcpb: 70.0,
            tko: 30.0,
            trfmab: 200.0,
            trfmpb: 100.0,
            traasrf: 100.0,
            tmrd: 4,
            tmod: 8,
            txp: 4,
            tltltr: 4,
            tltrtr: 6,
            tird2ird: 4,
            tsr: 100.0,
            tsre2ldff: 50.0,
            tsre2rdtr: 60.0,
            tsre2wrtr: 70.0,
            tsleep: 100.0,
            tslx: 20.0,
            tslx_ecs: 100.0,
            tcsp2ird_ecs: 200.0,
            tcsp_ack_pre: 20.0,
            caosc_period_ps: 250,
            thsleep_us: 100.0,
            tsrfslp: 200.0,
            tslxfc: 100.0,
            tcsp_ack_post: 20.0,
            tcsp_pre: 20.0,
            tcsp_post: 30.0,
            tre2: 2.0,
            tvrefca: 100.0,
            tvrefd: 100.0,
            tvs: 10_000.0,
            tadr_nck: 4,
            tdcc: 20,
            tref_ecs_pde: 8,
            tprecsp_nop2: 4,
            rl_ns: 16.0,
            wl_ns: 8.0,
            wrcrc2err_ns: 12.0,
            capar2err_min: 2,
            rcken_min: 6,
            rck_hs_min: 2,
            rck2lz_ns: 2.0,
            rck2hz_ns: 2.0,
            tmodrck: 16,
            tcate_ns: 10.0,
            tslx_cat_ns: 20.0,
        }
    }
}

/// Chip configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// WCK period in integer picoseconds (see docs/design/gddr7.md GD3 for the rounding of non-integer periods).
    pub twck_ps: u32,
    pub density: Density,
    pub profile: Profile,
    pub options: Options,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// WCK frequency outside the 200 MHz .. 12 GHz range of Table 150 / Table 33.
    Frequency(u32),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Frequency(p) => write!(f, "tWCK {p} ps is outside the supported fWCK range (200 MHz .. 12 GHz)"),
        }
    }
}

impl Config {
    pub fn new(twck_ps: u32, density: Density) -> Result<Config, ConfigError> {
        if !(83..=5000).contains(&twck_ps) {
            return Err(ConfigError::Frequency(twck_ps));
        }
        Ok(Config { twck_ps, density, profile: Profile::defined_here(), options: Options::default() })
    }
    pub fn tck4_ps(&self) -> u64 {
        4 * self.twck_ps as u64
    }
    /// MR12 OP[8:4] code of the configured fWCK (code n covers (n-1) x 0.5 GHz <= fWCK < n x 0.5 GHz; 0 = at or below fWCKNRZ is the
    /// power-up default and is the code of any fWCK <= 2 GHz only before the host programs the real one).
    pub fn mr12_code(&self) -> u8 {
        mr12_code_of(self.twck_ps)
    }
    /// fWCK in MHz.
    pub fn fwck_mhz(&self) -> f64 {
        1_000_000.0 / self.twck_ps as f64
    }
    /// The Table 151-154 row of the configured data rate (code, upper bound in MHz).
    pub fn rate_row(&self) -> (u8, u32) {
        let c = self.mr12_code();
        *RATES.iter().find(|r| r.0 == c).unwrap()
    }
}

/// The MR12 OP[8:4] code of a WCK period (ps): code n covers (n-1) x 0.5 GHz <= fWCK < n x 0.5 GHz, capped at 24.
pub fn mr12_code_of(twck_ps: u32) -> u8 {
    let f_mhz = 1_000_000 / twck_ps.max(1) as u64; // truncated
    ((f_mhz / 500 + 1) as u8).min(24)
}

/// Round up ns to nCK4 (RU, integer picoseconds so that exact multiples do not round up).
pub fn ru_ns(ns: f64, tck4_ps: u64) -> i64 {
    let ps = (ns * 1000.0).round() as u64;
    ps.div_ceil(tck4_ps) as i64
}

/// Every limit of the checker in nCK4 for one configuration; MR-programmed values (RL, WL, RAS, WR, RTPSB, WRCRC2ERR, ...) are read from
/// the mode registers at check time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Timings {
    pub tck4_ps: u64,
    pub trcdrd: i64,
    pub trcdwr: i64,
    pub trcdtr: i64,
    pub tras_min: i64,
    pub tras_max: i64,
    pub trp: i64,
    pub trrd: i64,
    pub trrefd: i64,
    pub trtpsb: i64,
    pub twr: i64,
    pub twtr: i64,
    pub twtrsb: i64,
    pub trfcab: i64,
    pub trfcpb: i64,
    pub tko: i64,
    pub trfmab: i64,
    pub trfmpb: i64,
    pub tref_i: i64,
    pub tmrd: i64,
    pub tmod: i64,
    pub txp: i64,
    pub tpd_max: i64,
    pub tsr: i64,
    pub tsre2ldff: i64,
    pub tsre2rdtr: i64,
    pub tsre2wrtr: i64,
    pub tsleep: i64,
    pub tslx: i64,
    pub tcsp_pre: i64,
    pub tcsp_post: i64,
    pub tcatx: i64,
    pub tdrfm_per_brc: i64,
    pub tltltr: i64,
    pub tltrtr: i64,
    pub tird2ird: i64,
    pub rck_hs_min: i64,
    pub rck2lz: i64,
    pub rck2hz: i64,
    pub tmodrck: i64,
    /// RCK waveform limits in ps: tRCK2LZ (max), tRCK2HZ (max), tCATE + tADR - tCK4, tSLX_CAT + tADR - tCK4, tCATX + tCSP_POST,
    /// tSLX + tCSP_PRE + tCSP_POST, tCATX.
    /// tDCC (DCC start to hold MRS delay, nCK4), tDQE_POST = MAX(10 ns, 10 nCK4) (ps), tCATE / tSLX_CAT (ps): the first CA sample echoed on DQ in CA training.
    pub tdcc: i64,
    pub tdqe_post_ps: i64,
    pub tcate_ps: i64,
    pub tslx_cat_ps: i64,
    pub rck_lz_ps: i64,
    pub rck_hz_ps: i64,
    pub cate2rck_ps: i64,
    pub slxcat2rck_ps: i64,
    pub aon_catx_ps: i64,
    pub aon_slx_ps: i64,
    pub catx_stop_ps: i64,
    pub rl_min: u32,
    pub wl_min: u32,
    pub wrcrc2err_min: u32,
    pub tpgm_ns: u64,
    /// Auto ECS (Table 112, ps), tSLX_ECS and tCSP2IRD_ECS (ps), tREF_ECS_PDE (nCK4).
    pub tecsint_ps: i64,
    pub tslx_ecs_ps: i64,
    pub tcsp2ird_ecs_ps: i64,
    pub tcsp_ack_pre_ps: i64,
    /// tCAOSCO = tCAOSCINT = MAX(40 ns, 8 nCK4) (Table 71), ps; the oscillator period.
    pub tcaosc_ps: i64,
    pub caosc_period_ps: u64,
    /// Hibernate / sleep exit refinements (ps): tHSLEEP, tSRFSLP, tSLXFC, tVS; tXHP = 10 ns, tXSH = 500 us (Table 150).
    pub thsleep_ps: i64,
    pub tsrfslp_ps: i64,
    pub tslxfc_ps: i64,
    pub tvs_ps: i64,
    pub txhp_ps: i64,
    pub txsh_ps: i64,
    pub tcsp_ack_post_ps: i64,
    pub tref_ecs_pde: i64,
    /// hPPR (Table 128): tPGM, tPGM_Exit (nCK4 = tRP), tPGMPST (ps).
    pub tpgm_ps: u64,
    pub tpgmpst_ps: u64,
    /// tRP in ps (for rules stated in time at a clock rate that is not the operating one: tPGM_Exit during hPPR).
    pub trp_ps: u64,
}

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let p = &cfg.profile;
        let t = cfg.tck4_ps();
        let r = |ns: f64| ru_ns(ns, t);
        let gb = cfg.density.gb() as f64;
        // tCATX = MAX(10 ns, 10 x tCK4) (Table 150): in nCK4 the larger of RU(10 ns) and 10
        let tcatx = r(10.0).max(10);
        let tdrfm_one = r(60.0); // tRRF = 60 ns (Table 150), per row; tDRFM = 2 x BRC x tRRF
        Timings {
            tck4_ps: t,
            trcdrd: r(p.trcdrd),
            trcdwr: r(p.trcdwr),
            trcdtr: r(p.trcdtr),
            tras_min: r(p.tras),
            // tRAS max = 9 x tREFI(max) (Table 150)
            tras_max: (9.0 * 1900.0 * 1000.0 / t as f64).floor() as i64,
            trp: r(p.trp),
            trrd: r(p.trrd),
            trrefd: r(p.trrefd),
            trtpsb: r(p.trtpsb),
            twr: r(p.twr),
            twtr: r(p.twtr),
            twtrsb: r(p.twtrsb),
            trfcab: r(p.trfcab_base + p.trfcab_per_gb * gb),
            trfcpb: r(p.trfcpb),
            tko: r(p.tko),
            trfmab: r(p.trfmab),
            trfmpb: r(p.trfmpb),
            // tREFI max 1.9 us (Table 150); the checker works in nCK4 floor so an interval is never judged longer than allowed
            tref_i: (1_900_000u64 / t) as i64,
            tmrd: p.tmrd,
            tmod: p.tmod,
            txp: p.txp,
            tpd_max: (9 * 1_900_000u64 / t) as i64,
            tsr: r(p.tsr),
            tsre2ldff: r(p.tsre2ldff),
            tsre2rdtr: r(p.tsre2rdtr),
            tsre2wrtr: r(p.tsre2wrtr),
            tsleep: r(p.tsleep),
            tslx: r(p.tslx),
            tcsp_pre: r(p.tcsp_pre),
            tcsp_post: r(p.tcsp_post),
            tcatx,
            tdrfm_per_brc: 2 * tdrfm_one,
            tltltr: p.tltltr,
            tltrtr: p.tltrtr,
            tird2ird: p.tird2ird,
            rck_hs_min: p.rck_hs_min,
            rck2lz: r(p.rck2lz_ns),
            rck2hz: r(p.rck2hz_ns),
            tmodrck: p.tmodrck,
            tdcc: p.tdcc,
            tdqe_post_ps: (10_000i64).max(10 * t as i64),
            tcate_ps: (p.tcate_ns * 1000.0).round() as i64,
            tslx_cat_ps: (p.tslx_cat_ns * 1000.0).round() as i64,
            rck_lz_ps: (p.rck2lz_ns * 1000.0).round() as i64,
            rck_hz_ps: (p.rck2hz_ns * 1000.0).round() as i64,
            cate2rck_ps: (p.tcate_ns * 1000.0).round() as i64 + (p.tadr_nck - 1) * t as i64,
            slxcat2rck_ps: (p.tslx_cat_ns * 1000.0).round() as i64 + (p.tadr_nck - 1) * t as i64,
            aon_catx_ps: (tcatx + r(p.tcsp_post)) * t as i64,
            aon_slx_ps: (r(p.tslx) + r(p.tcsp_pre) + r(p.tcsp_post)) * t as i64,
            catx_stop_ps: tcatx * t as i64,
            rl_min: r(p.rl_ns).clamp(10, 47) as u32,
            wl_min: r(p.wl_ns).clamp(6, 31) as u32,
            wrcrc2err_min: r(p.wrcrc2err_ns).clamp(10, 31) as u32,
            tpgm_ns: 2_000_000_000,
            tecsint_ps: if cfg.options.feat.ecs_interval_ps != 0 { cfg.options.feat.ecs_interval_ps as i64 } else { match cfg.density {
                Density::Gb4 => 5_150_000_000,
                Density::Gb6 => 3_430_000_000,
                Density::Gb8 => 2_570_000_000,
                Density::Gb12 => 1_720_000_000,
                Density::Gb16 => 1_290_000_000,
                Density::Gb24 => 860_000_000,
                Density::Gb32 => 640_000_000,
            } },
            tslx_ecs_ps: (p.tslx_ecs * 1000.0).round() as i64,
            tcsp2ird_ecs_ps: (p.tcsp2ird_ecs * 1000.0).round() as i64,
            tcsp_ack_pre_ps: (p.tcsp_ack_pre * 1000.0).round() as i64,
            tcaosc_ps: 40_000i64.max(8 * t as i64),
            caosc_period_ps: p.caosc_period_ps,
            thsleep_ps: (p.thsleep_us * 1_000_000.0).round() as i64,
            tsrfslp_ps: (p.tsrfslp * 1000.0).round() as i64,
            tslxfc_ps: (p.tslxfc * 1000.0).round() as i64,
            tvs_ps: (p.tvs * 1000.0).round() as i64,
            txhp_ps: 10_000,
            txsh_ps: 500_000_000,
            tcsp_ack_post_ps: (p.tcsp_ack_post * 1000.0).round() as i64,
            tref_ecs_pde: p.tref_ecs_pde,
            tpgm_ps: if cfg.options.feat.hppr_tpgm_ps != 0 { cfg.options.feat.hppr_tpgm_ps } else { 2_000_000_000_000 },
            tpgmpst_ps: 500_000_000,
            trp_ps: (p.trp * 1000.0).round() as u64,
        }
    }
}
