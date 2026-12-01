// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The WDQS duty cycle adjuster and monitor (JESD238B.01 §6.11, Tables 23, 64, 65, §10 Table 134 notes 36 / 37).
//!
//! DCA: MR11 OP[3:0] (WDQS0, PC0) and OP[7:4] (WDQS1, PC1) hold a code of -7 .. +7 steps (0000 = 0, 0001 - 0111 = -1 .. -7, 1001 - 1111 = +1 .. +7, 1000 reserved): a positive
//! step lengthens the effective WDQS high time, a negative one shortens it. The step is 5 ps in the middle of Table 64 (2 - 5 ps): **defined here** as 0.5 % of the duty cycle.
//! DCM: MR8 OP1 starts a measurement of the WDQS duty cycle of each DWORD; after tDCMM (1 us, Table 134 note 37: from the enabling MRS until the result is valid) DERR0 / DERR1 carry
//! the result (Table 65: < 50 % LOW, >= 50 % HIGH) until the monitor is disabled. The monitor sees the controller's WDQS pulses plus the DCA step. While the monitor is on only REFab,
//! REFpb, RFMab, RFMpb, RNOP, CNOP and MRS are allowed (rule `DCM(mode)`). fCKDCA (1200 MHz): a DCA code other than 0000 or an enabled monitor needs tCK <= 833 ps (rule `fCKDCA`).
//! Defined here: the disabling MRS must come at least tDCMM after the enabling one (the measurement cycle lasts until tDCMM has been met, §6.11.2: rule `tDCMM`).

use crate::device::Channel;
use crate::rules::Rule;

/// tDCMM (ps): Table 134 note 37.
pub const T_DCMM_PS: u64 = 1_000_000;
/// fCKDCA = 1200 MHz: the largest tCK (ps, rounded down from 833.33) at which a DCA code or the monitor may be used.
pub const T_CK_DCA_MAX_PS: u64 = 833;
/// One DCA step in tenths of a percent of the duty cycle: defined here.
pub const DCA_STEP_X10: i64 = 5;
/// The duty cycle (tenths of a percent) at and above which the monitor reports HIGH (Table 65).
pub const DCM_THRESHOLD_X10: i64 = 500;

/// Monitor state of one channel.
#[derive(Clone, Debug, Default)]
pub struct Dcm {
    /// Time of the MRS that enabled the monitor.
    pub since: Option<u64>,
    pub hi: [u64; 2],
    pub lo: [u64; 2],
    pub last_rise: [Option<u64>; 2],
    pub last_fall: [Option<u64>; 2],
}

/// The DCA code of MR11 as a signed step count (the reserved 1000 counts as 0).
pub fn dca_steps(code: u32) -> i64 {
    match code {
        1..=7 => -(code as i64),
        9..=15 => (code & 7) as i64,
        _ => 0,
    }
}

impl Channel {
    /// A WDQS edge of DWORD `d` at `t`: while the monitor is on, the pulse widths accumulate (pulses longer than two clocks are idle gaps).
    pub(crate) fn dcm_edge(&mut self, d: usize, t: u64, rising: bool) {
        if !self.mr.dcm() || self.dcm.since.is_none() {
            return;
        }
        let limit = 2 * self.cfg.tck_ps as u64;
        if rising {
            if let Some(f) = self.dcm.last_fall[d]
                && t - f < limit
            {
                self.dcm.lo[d] += t - f;
            }
            self.dcm.last_rise[d] = Some(t);
        } else {
            if let Some(r) = self.dcm.last_rise[d]
                && t - r < limit
            {
                self.dcm.hi[d] += t - r;
            }
            self.dcm.last_fall[d] = Some(t);
        }
    }

    /// The duty cycle of the WDQS of DWORD `d` seen by the monitor, in tenths of a percent, with the DCA step applied.
    pub fn dcm_duty_x10(&self, d: usize) -> i64 {
        let (hi, lo) = (self.dcm.hi[d], self.dcm.lo[d]);
        let raw = (hi * 1000).checked_div(hi + lo).map_or(500, |x| x as i64);
        raw + dca_steps(self.mr.dca(d)) * DCA_STEP_X10
    }

    /// DERR bits (bit per DWORD) the monitor drives now.
    pub(crate) fn dcm_derr(&self) -> u64 {
        let Some(s) = self.dcm.since else { return 0 };
        if !self.mr.dcm() || self.now < s + self.lit("tDCMM", T_DCMM_PS) {
            return 0;
        }
        let thr = self.lit("dcm_threshold_x10", DCM_THRESHOLD_X10 as u64) as i64;
        (0..2).filter(|&d| self.dcm_duty_x10(d) >= thr).fold(0, |a, d| a | 1 << d)
    }

    /// An MRS wrote MR8 or MR11 (`old` = the previous value of the register, `t` = the time of the command).
    pub(crate) fn dcm_mrs(&mut self, ma: u8, old: u8, t: u64) {
        let new = self.mr.r[ma as usize];
        let ck_ok = self.cfg.tck_ps as u64 <= self.lit("fCKDCA_tck_ps", T_CK_DCA_MAX_PS);
        if ma == 11 && new != old && new != 0 && !ck_ok {
            self.report(Rule::fCKDCA, Some("MRS"), None, format!("DCA code {new:#04x} with tCK = {} ps > {T_CK_DCA_MAX_PS} ps (fCKDCA = 1200 MHz)", self.cfg.tck_ps));
        }
        if ma == 8 {
            let (was, is) = (old >> 1 & 1 == 1, new >> 1 & 1 == 1);
            if is && !was {
                if !ck_ok {
                    self.report(Rule::fCKDCA, Some("MRS"), None, format!("DCM enabled with tCK = {} ps > {T_CK_DCA_MAX_PS} ps (fCKDCA = 1200 MHz)", self.cfg.tck_ps));
                }
                self.dcm = Dcm { since: Some(t), ..Dcm::default() };
            } else if was && !is {
                if let Some(s) = self.dcm.since {
                    let lim = self.lit("tDCMM", T_DCMM_PS);
                    if t - s < lim {
                        self.report(Rule::tDCMM, Some("MRS"), None, format!("DCM disabled {} ps after it was enabled, tDCMM = {lim} ps", t - s));
                    }
                }
                self.dcm = Dcm::default();
            }
        }
    }
}
