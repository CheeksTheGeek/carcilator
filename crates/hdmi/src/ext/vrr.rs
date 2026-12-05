// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Variable Refresh Rate and Fast Vactive (HDMI 2.1 section 7.6): the vertical timing of Table 7-12, FVA_FactorMAX (Table 7-13), MMAX / MMIN / VRRLIM / MDelta,Limit
//! (7.6.3, Tables 7-14 and 7-15) in integer arithmetic, the Video Timing Extended Metadata of Table 10-31 and the checker of [`VrrRule`].

use super::emp::VtemSeen;
use super::rules::VrrRule;
use crate::hf_vsdb::HfVsdb;
use crate::mutation::{enabled, lim};
use crate::rev::Rev;
use crate::{Ps, Violation};

/// The base video timing (before VRR / FVA), CTA-861 lines and pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Base {
    pub htotal: u32,
    pub vactive: u32,
    pub vfront: u32,
    pub vsync: u32,
    pub vback: u32,
    /// fPixelClock,Base in Hz.
    pub pclk_hz: u64,
    /// The timing uses Reduced Blanking (IT timings only).
    pub rb: bool,
}

impl Base {
    pub fn vtotal(&self) -> u64 {
        (self.vactive + self.vfront + self.vsync + self.vback) as u64
    }
    pub fn vblank(&self) -> u32 {
        self.vfront + self.vsync + self.vback
    }
    /// 1080p60 (VIC 16): 148.5 MHz, 2200 x 1125.
    pub fn p1080_60() -> Base {
        Base { htotal: 2200, vactive: 1080, vfront: 4, vsync: 5, vback: 36, pclk_hz: 148_500_000, rb: false }
    }
    /// 1080p120 (VIC 63): 297 MHz, 2200 x 1125.
    pub fn p1080_120() -> Base {
        Base { pclk_hz: 297_000_000, ..Base::p1080_60() }
    }
    /// 720p60: 74.25 MHz, 1650 x 750.
    pub fn p720_60() -> Base {
        Base { htotal: 1650, vactive: 720, vfront: 5, vsync: 5, vback: 20, pclk_hz: 74_250_000, rb: false }
    }
    /// Base refresh rate x 1000 (rounded down).
    pub fn rate_mhz(&self) -> u64 {
        (self.pclk_hz as u128 * 1000 / (self.htotal as u128 * self.vtotal() as u128)) as u64
    }
    /// Vfront with FVA applied (Table 7-12).
    pub fn vfront_fva(&self, f: u32) -> i64 {
        (self.vfront * f + self.vactive * (f - 1)) as i64
    }
    pub fn vtotal_fva(&self, f: u32) -> i64 {
        (self.vactive + self.vsync * f + self.vback * f) as i64 + self.vfront_fva(f)
    }
}

fn ceil_div(a: i128, b: i128) -> i128 {
    -((-a).div_euclid(b))
}

/// MMAX = CEILING(fPixelClock / (Htotal x VRRMIN x 0.994) - Vtotal x FVA_Factor) (7.6.3).
pub fn mmax(b: &Base, f: u32, vrrmin: u32) -> i64 {
    let fpix = b.pclk_hz as i128 * f as i128;
    (ceil_div(fpix * 1000, b.htotal as i128 * vrrmin as i128 * 994) - b.vtotal() as i128 * f as i128) as i64
}

/// MMAX with the lowest frame rate replaced by `rate_mhz / 1000` Hz (used for the CinemaVRR floor 24/1.001 Hz).
pub fn mmax_at(b: &Base, f: u32, rate_mhz: u64) -> i64 {
    let fpix = b.pclk_hz as i128 * f as i128;
    (ceil_div(fpix * 1_000_000, b.htotal as i128 * rate_mhz as i128 * 994) - b.vtotal() as i128 * f as i128) as i64
}

/// MMIN of Table 7-15 (`f` is FVA_Factor, 1 when FVA is off; `vrrmax` the HF-VSDB value, `cnmvrr` its CNMVRR bit).
pub fn mmin(b: &Base, f: u32, vrrmax: u32, cnmvrr: bool) -> i64 {
    if vrrmax < 100 {
        return 0; // "If VRRMAX<100 ... VRRMAX=BRR": MMIN = 0
    }
    let fpix = b.pclk_hz as i128 * f as i128;
    let h = b.htotal as i128;
    // compare BRR with VRRMAX: BRR = fbase / (H x Vtotal)
    let brr_vs = (b.pclk_hz as i128).cmp(&(vrrmax as i128 * h * b.vtotal() as i128));
    let vtfva = b.vtotal_fva(f) as i128;
    use std::cmp::Ordering::*;
    match brr_vs {
        Equal => 0,
        Greater => {
            let m = ceil_div(fpix, h * vrrmax as i128) - b.vtotal() as i128 * f as i128;
            m.max(0) as i64
        }
        Less => {
            if f == 1 || !cnmvrr {
                0
            } else {
                // VRRLIM = MIN(VRRMAX, fPixelClock / (Htotal x (VtotalFVA - Vactive x (F - 1))))
                let d = vtfva - b.vactive as i128 * (f as i128 - 1);
                if vrrmax as i128 * h * d <= fpix {
                    (ceil_div(fpix, h * vrrmax as i128) - vtfva) as i64
                } else {
                    (d - vtfva) as i64
                }
            }
        }
    }
}

/// MDelta,Limit (7.6.3): with MDelta = 1 FLOOR((fPixelClock / Htotal) x (0.5 / MIN(BRR, 120))), else MMAX - MMIN.
pub fn mdelta_limit(b: &Base, f: u32, mdelta: bool, mmax_v: i64, mmin_v: i64) -> i64 {
    if !mdelta {
        return mmax_v - mmin_v;
    }
    let (fpix, h, vt) = (b.pclk_hz as i128 * f as i128, b.htotal as i128, b.vtotal() as i128);
    // BRR <= 120 <=> fbase <= 120 H Vtotal: the limit is F x Vtotal / 2, else fPixelClock / (240 H)
    if b.pclk_hz as i128 <= 120 * h * vt { (f as i128 * vt / 2) as i64 } else { (fpix / (240 * h)) as i64 }
}

/// FVA_FactorMAX (Table 7-13 step 4) from fPixelClock,Base, bppMin and the available unencoded bit rate.
pub fn fva_factor_max(pclk_base_hz: u64, bpp_min: u32, bps_available: u128) -> u32 {
    let need = pclk_base_hz as u128 * bpp_min as u128;
    (bps_available / need).clamp(1, 16) as u32
}

/// bpsAvailable,unencoded of TMDS (Table 7-13 step 3): 3 x 8 x 5 MHz x Max_TMDS_Character_Rate, or Max_TMDS_Clock when the former is zero.
pub fn bps_tmds(max_tmds_clock_5mhz: u32, max_char_rate_5mhz: u32) -> u128 {
    let v = if max_char_rate_5mhz != 0 { max_char_rate_5mhz } else { max_tmds_clock_5mhz };
    3 * 8 * 5_000_000u128 * v as u128
}

/// bpsAvailable,unencoded of FRL (step 3c): (1 - OverheadMax) x Lanes x Rbit x 16/18; the overhead is given in parts per million (Table 6-41 belongs to the FRL slice).
pub fn bps_frl(overhead_max_ppm: u32, lanes: u32, rbit_bps: u64) -> u128 {
    (1_000_000 - overhead_max_ppm as u128) * lanes as u128 * rbit_bps as u128 * 16 / 18 / 1_000_000
}

/// RMRR of 7.6.3.2: the maximum refresh rate with VfrontVRRFVA reduced to Vfront x FVA_Factor, in mHz.
pub fn rmrr_mhz(b: &Base, f: u32) -> u64 {
    let d = b.vtotal_fva(f) - (b.vactive * (f - 1)) as i64;
    (b.pclk_hz as u128 * f as u128 * 1000 / (b.htotal as u128 * d as u128)) as u64
}

/// The Video Timing Extended Metadata payload (Table 10-31).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vtem {
    pub vrr_en: bool,
    pub m_const: bool,
    /// FVA_Factor_M1 (4 bits).
    pub fva_m1: u8,
    pub base_vfront: u8,
    pub rb: bool,
    /// Base_Refresh_Rate (10 bits).
    pub base_rate: u16,
    /// Reserved bits MD0[3:2] and MD2[7:3] (tests).
    pub res0: u8,
    pub res2: u8,
}

impl Vtem {
    pub const LEN: usize = 4;

    pub fn data(&self) -> [u8; 4] {
        [
            (self.fva_m1 & 0xF) << 4 | (self.res0 & 3) << 2 | u8::from(self.m_const) << 1 | u8::from(self.vrr_en),
            self.base_vfront,
            (self.res2 & 0x1F) << 3 | u8::from(self.rb) << 2 | (self.base_rate >> 8) as u8 & 3,
            self.base_rate as u8,
        ]
    }

    pub fn parse(d: &[u8]) -> Vtem {
        let g = |i: usize| d.get(i).copied().unwrap_or(0);
        Vtem {
            vrr_en: g(0) & 1 != 0,
            m_const: g(0) & 2 != 0,
            res0: g(0) >> 2 & 3,
            fva_m1: g(0) >> 4,
            base_vfront: g(1),
            res2: g(2) >> 3,
            rb: g(2) & 4 != 0,
            base_rate: (g(2) as u16 & 3) << 8 | g(3) as u16,
        }
    }

    /// The Video Timing data set of 10.10.2.4.
    pub fn data_set(&self) -> super::emp::DataSet {
        let mut ds = super::emp::DataSet::new(1, 1, 0, &self.data());
        ds.vfr = true;
        ds.new = true;
        ds
    }

    pub fn fva_factor(&self) -> u32 {
        self.fva_m1 as u32 + 1
    }
}

/// The transmitted vertical timing of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Vfront as transmitted (VfrontVRRFVA of Table 7-12).
    pub vfront: i64,
    pub vsync: u32,
    pub vback: u32,
    pub period_ps: Ps,
}

impl Frame {
    /// The frame of `base` with FVA factor `f` and MVRR `m` (Table 7-12) and the frame period of that timing.
    pub fn of(base: &Base, f: u32, m: i64) -> Frame {
        let vfront = base.vfront_fva(f) + m;
        let lines = (base.vactive + base.vsync * f + base.vback * f) as i64 + vfront;
        let period = lines as u128 * base.htotal as u128 * 1_000_000_000_000 / (base.pclk_hz as u128 * f as u128);
        Frame { vfront, vsync: base.vsync * f, vback: base.vback * f, period_ps: period as Ps }
    }
}

/// HF-VSDB VRR field rules of V19 (10.3.2).
pub fn check_edid(caps: &HfVsdb, rev: Rev) -> Vec<Violation<VrrRule>> {
    let mut v = Vec::new();
    if !rev.applies(Rev::V21) || !enabled(VrrRule::VrrEdid.id()) {
        return v;
    }
    let mut bad = Vec::new();
    if caps.vrrmin as i64 > lim("V21.vrrmin.max", 48) {
        bad.push(format!("VRRMIN {}", caps.vrrmin));
    }
    if caps.vrrmax != 0 && (caps.vrrmax as i64) < lim("V21.vrrmax.min", 100) {
        bad.push(format!("VRRMAX {}", caps.vrrmax));
    }
    if caps.vrrmin == 0 && caps.vrrmax != 0 {
        bad.push("VRRMAX set with VRRMIN 0".into());
    }
    if caps.cnmvrr && (!caps.fva || caps.vrrmin == 0) {
        bad.push("CNMVRR without FVA or VRRMIN".into());
    }
    if !bad.is_empty() {
        v.push(Violation { rule: VrrRule::VrrEdid, t: 0, msg: bad.join(", ") });
    }
    v
}

/// The VRR / FVA checker: one call per frame (per MTW).
#[derive(Clone, Debug)]
pub struct VrrChecker {
    pub violations: Vec<Violation<VrrRule>>,
    rev: Rev,
    caps: HfVsdb,
    pub base: Base,
    /// bppMin of Table 7-13 and the sink's available unencoded bit rate (None: FVA_FactorMAX is not checked).
    pub bpp_min: u32,
    pub bps_available: Option<u128>,
    /// The M_CONST target frame period (None: the error is not checked).
    pub target_ps: Option<Ps>,
    last_f: Option<u32>,
    prev_m: Option<i64>,
    run: Vec<i64>,
    cum_ps: i128,
    over: u32,
    t: Ps,
}

impl VrrChecker {
    pub fn new(rev: Rev, caps: &HfVsdb, base: Base) -> VrrChecker {
        VrrChecker { violations: Vec::new(), rev, caps: caps.clone(), base, bpp_min: 24, bps_available: None, target_ps: None, last_f: None, prev_m: None, run: Vec::new(), cum_ps: 0, over: 0, t: 0 }
    }

    pub fn rules(&self) -> Vec<VrrRule> {
        let mut v: Vec<VrrRule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: VrrRule, msg: String) {
        if self.rev.applies(Rev::V21) && enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// A context or configuration change (new video format, link retrain): FVA_Factor may change.
    pub fn reconfigure(&mut self) {
        self.last_f = None;
        self.prev_m = None;
        self.run.clear();
    }

    /// Judge the frame that ended at `t` (its MTW carried `vtem`) with the AVI InfoFrame VIC `vic`.
    pub fn frame(&mut self, t: Ps, vtem: &VtemSeen, fr: &Frame, vic: u8) {
        self.t = t;
        let b = self.base;
        let f_obs = if fr.vsync.is_multiple_of(b.vsync) && fr.vback.is_multiple_of(b.vback) && fr.vsync / b.vsync == fr.vback / b.vback { fr.vsync / b.vsync } else { 0 };
        let fo = f_obs.max(1);
        let m = fr.vfront - b.vfront_fva(fo);
        let active = f_obs > 1 || m != 0;
        let v = match vtem {
            VtemSeen::Vtem(v) => Some(*v),
            _ => None,
        };
        if active && v.is_none_or(|v| !v.vrr_en && m != 0) {
            self.flag(VrrRule::VtemMissing, format!("frame timing: FVA_Factor {f_obs}, MVRR {m}, no enabling Video Timing EMP"));
        }
        let Some(v) = v else {
            self.run.clear();
            self.prev_m = None;
            self.cum_ps = 0;
            self.over = 0;
            return;
        };
        if v.res0 != 0 || v.res2 != 0 {
            self.flag(VrrRule::VtemReserved, format!("reserved bits {:#x} {:#x}", v.res0, v.res2));
        }
        if !v.vrr_en && (v.m_const || v.base_vfront != 0 || v.base_rate != 0 || v.rb) {
            self.flag(VrrRule::VtemDisabled, "VRR_EN = 0 with M_CONST / Base_* / RB set".into());
        }
        if vic != 0 && v.vrr_en && (v.base_vfront != 0 || v.base_rate != 0 || v.rb) {
            self.flag(VrrRule::VtemVic, format!("VIC {vic} with Base_Vfront {} Base_Refresh_Rate {} RB {}", v.base_vfront, v.base_rate, v.rb));
        }
        if vic == 0 && v.vrr_en {
            if (v.base_rate as i64) < lim("V21.brr.min", 50) {
                self.flag(VrrRule::VtemBaseRate, format!("Base_Refresh_Rate {}", v.base_rate));
            } else if v.base_vfront as u32 != b.vfront || v.rb != b.rb || v.base_rate as u64 != (b.rate_mhz() + 500) / 1000 {
                self.flag(VrrRule::VtemAccurate, format!("Base_Vfront {} RB {} Base_Refresh_Rate {} against the base timing", v.base_vfront, v.rb, v.base_rate));
            }
        }
        let ff = v.fva_factor();
        if ff != f_obs.max(1) {
            self.flag(VrrRule::FvaAccurate, format!("FVA_Factor_M1 says {ff}, the timing has {f_obs}"));
        }
        if v.vrr_en && self.caps.vrrmin == 0 || ff > 1 && !self.caps.fva {
            self.flag(VrrRule::VrrCapability, "VRR / FVA enabled for a sink without the capability".into());
        }
        if let Some(bps) = self.bps_available
            && ff as i64 > lim("V21.fva_factor_max", fva_factor_max(b.pclk_hz, self.bpp_min, bps) as i64)
        {
            self.flag(VrrRule::FvaFactorMax, format!("FVA_Factor {ff} above FVA_FactorMAX {}", fva_factor_max(b.pclk_hz, self.bpp_min, bps)));
        }
        if let Some(lf) = self.last_f
            && lf != ff
        {
            self.flag(VrrRule::FvaConstant, format!("FVA_Factor changed {lf} -> {ff}"));
        }
        self.last_f = Some(ff);
        if !v.vrr_en {
            self.run.clear();
            self.prev_m = None;
            self.cum_ps = 0;
            self.over = 0;
            return;
        }
        // VRR enabled
        if (b.pclk_hz as i128) < lim("V21.vrr_base_hz.min", 50) as i128 * b.htotal as i128 * b.vtotal() as i128 {
            self.flag(VrrRule::VrrBaseRate, format!("base timing below 50 Hz ({} mHz)", b.rate_mhz()));
        }
        let (vrrmin, vrrmax) = (self.caps.vrrmin as u32, self.caps.vrrmax as u32);
        let cinema_m = v.m_const && self.caps.cinema_vrr;
        let mmax_v = if vrrmin > 0 { mmax(&b, fo, vrrmin) } else { i64::MAX };
        let mmin_v = mmin(&b, fo, vrrmax, self.caps.cnmvrr);
        if vrrmin > 0 && m > lim("V21.mvrr_max", mmax_v) && !cinema_m {
            self.flag(VrrRule::MvrrMax, format!("MVRR {m} above MMAX {mmax_v}"));
        }
        let neg_ok = self.caps.cnmvrr && fo > 1;
        if m < lim("V21.mvrr_neg", 0) && !neg_ok {
            self.flag(VrrRule::MvrrNegative, format!("MVRR {m} without CNMVRR and FVA"));
        } else if m < lim("V21.mvrr_min", mmin_v) {
            self.flag(VrrRule::MvrrMin, format!("MVRR {m} below MMIN {mmin_v}"));
        }
        if self.caps.mdelta
            && let Some(pm) = self.prev_m
        {
            let lm = mdelta_limit(&b, fo, true, mmax_v, mmin_v);
            if (m - pm).abs() > lim("V21.mdelta_limit.max", lm) {
                self.flag(VrrRule::MDelta, format!("MVRR {pm} -> {m}, limit {lm}"));
            }
        }
        self.prev_m = Some(m);
        if v.m_const {
            self.run.push(m);
            let (lo, hi) = (*self.run.iter().min().unwrap(), *self.run.iter().max().unwrap());
            if hi - lo > lim("V21.mconst_span.max", 1) {
                self.flag(VrrRule::MConstPair, format!("MVRR values {lo}..{hi} while M_CONST = 1"));
                self.run = vec![m];
            }
            if let Some(tt) = self.target_ps {
                self.cum_ps += fr.period_ps as i128 - tt as i128;
                let over = self.cum_ps.abs() * 1_000_000 > tt as i128 * lim("V21.mconst_err_ppm.max", 1000) as i128;
                self.over = if over { self.over + 1 } else { 0 };
                if self.over as i64 > lim("V21.mconst_err_frames.max", 1) {
                    self.flag(VrrRule::MConstError, format!("accumulated error {} ps over {} frames in a row", self.cum_ps, self.over));
                    self.over = 0;
                }
                if cinema_m && tt as i128 > lim("V21.cinema_period_ps.max", 41_708_333_333) as i128 {
                    self.flag(VrrRule::CinemaVrr, format!("target frame period {tt} ps is below 24/1.001 Hz"));
                }
            }
        } else {
            self.run.clear();
            self.cum_ps = 0;
            self.over = 0;
        }
    }
}
