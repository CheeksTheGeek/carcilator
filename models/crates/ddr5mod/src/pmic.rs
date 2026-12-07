// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PMIC5100 (JESD301-2, RDIMM) with the PMIC5000 / PMIC5010 client deltas (JESD301-A.03): the sideband register file, the VR enable /
//! disable command (R32[7]) and the power-on / power-off timeline of the output regulators, PWR_GOOD, the status / clear / mask registers
//! and the automatic shut-down on an output over-voltage.
//!
//! The timeline is a function of recorded event times (`Pmic::vin_stable`, the enable / disable command times); `outputs(t)` gives the
//! state at any time. Limits are from the spec's timing table; the values the model takes inside those limits and the PWR_GOOD delay
//! (Figure 25 gives it in ms without a number in the text) are "defined here".

use crate::mutation::limu;
use crate::rules;
use crate::sb::{SbDev, ccc};
use periph::Ps;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

rules! { PmicRule;
    I1 => ("PMIC-I1", "VR Enable (R32[7] = 1 or VR_EN) before VIN_Bulk was stable for tVIN_Bulk_to_VR_Enable (6.5 ms)", "JESD301-2 timing table (tVIN_Bulk_to_VR_Enable min 6.5 ms), 6.2.1"),
    I2 => ("PMIC-I2", "VR Enable while no switch regulator is selected in R40[6,4:3] (power-on sequence configuration 0)", "JESD301-2 Table 138 note 2"),
    O1 => ("PMIC-O1", "power on: VOUT_1.8V good within t1.8V_Ready of VIN_Bulk (2.5 ms; 3.5 ms for PMIC5000 / 5010), VOUT_1.0V within 1.0 ms of it, management ready within 3 ms; after VR Enable the selected switch regulators and then PWR_GOOD follow", "JESD301-2 timing table; JESD301-A.03 timing table; JESD301-2 6.2.1 Figure 25"),
    O2 => ("PMIC-O2", "VR Disable (R32[7] = 0): PWR_GOOD low and the output regulators off within tPMIC_Output_Off", "JESD301-2 6.3~6.5, timing table (tPMIC_Output_Off)"),
    O3 => ("PMIC-O3", "a write of 1 to a clear bit of R10..R14 clears the corresponding status bit and the clear bit reads 0", "JESD301-2 Tables 104~108 (1O)"),
    O4 => ("PMIC-O4", "writes to read-only status registers (R04..R0F) and to reserved registers are ignored; reserved registers read 0", "JESD301-2 7.2.6 Table 90 (RO / RV)"),
    O5 => ("PMIC-O5", "an output over-voltage disables the regulators within tOutput_OV_VR_Disable (20 us), sets the status bit R0A[7] and drops PWR_GOOD", "JESD301-2 timing table (tOutput_OV_VR_Disable), Table 98"),
    O6 => ("PMIC-O6", "with R32[5] = 1 (PWR_GOOD input and output) a LOW on the PWR_GOOD input disables the regulators", "JESD301-2 6.7.2, Table 138 (R32[5])"),
    O7 => ("PMIC-O7", "the PMIC answers at 1001 HID (LID 1001, HID of the hub) on the sideband bus", "JESD300-5B 2.6.2 Table 3"),
    O8 => ("PMIC-O8", "the management interface is not ready before tManagement_Ready and a VR enable is ignored without a selected regulator (R40[6,4:3] = 0)", "JESD301-2 7.2 (host region), Table 138 note 2"),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmicKind {
    P5100,
    P5000,
    P5010,
}

impl PmicKind {
    pub fn name(self) -> &'static str {
        ["PMIC5100", "PMIC5000", "PMIC5010"][self as usize]
    }
    pub fn spec(self) -> &'static str {
        if self == PmicKind::P5100 { "JESD301-2" } else { "JESD301-A.03" }
    }
    /// Number of step-down switching regulators (SWA..SWC for the server PMIC, SWA..SWD for the client PMICs).
    pub fn switches(self) -> usize {
        if self == PmicKind::P5100 { 3 } else { 4 }
    }
    /// t1.8V_Ready maximum.
    pub fn t18_max(self) -> Ps {
        if self == PmicKind::P5100 { 2_500 * US } else { 3_500 * US }
    }
    /// Last (highest) 7-bit device address bit pattern: LID 1001 merged with the HID.
    pub fn addr7(self, hid: u8) -> u8 {
        0x48 | (hid & 7)
    }
}

pub const T10_MAX: Ps = 1_000 * US;
pub const TMGMT_MAX: Ps = 3_000 * US;
pub const TVIN_TO_EN_MIN: Ps = 6_500 * US;
pub const TOV_DISABLE_MAX: Ps = 20 * US;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PmicFault {
    /// O1: VOUT_1.8V comes later than the limit
    Slow18,
    /// O2: PWR_GOOD stays high after VR Disable
    PgStuck,
    /// O3: clear bits do not clear
    NoClear,
    /// O4: status registers writable
    StatusWritable,
    /// O5: no automatic shut-down on over-voltage
    NoOvShutdown,
    /// O6: PWR_GOOD input ignored
    PgInIgnored,
    /// O7: wrong HID bits in the address
    BadAddr,
    /// O8: management answers before it is ready
    EarlyMgmt,
}

impl PmicFault {
    pub const ALL: [(PmicFault, &'static str, PmicRule); 8] = [
        (PmicFault::Slow18, "slow_18", PmicRule::O1),
        (PmicFault::PgStuck, "pg_stuck", PmicRule::O2),
        (PmicFault::NoClear, "no_clear", PmicRule::O3),
        (PmicFault::StatusWritable, "status_writable", PmicRule::O4),
        (PmicFault::NoOvShutdown, "no_ov_shutdown", PmicRule::O5),
        (PmicFault::PgInIgnored, "pg_in_ignored", PmicRule::O6),
        (PmicFault::BadAddr, "bad_addr", PmicRule::O7),
        (PmicFault::EarlyMgmt, "early_mgmt", PmicRule::O8),
    ];
    pub fn by_name(n: &str) -> Option<PmicFault> {
        PmicFault::ALL.iter().find(|f| f.1 == n).map(|f| f.0)
    }
}

/// State of the outputs at one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outputs {
    pub v18: bool,
    pub v10: bool,
    pub mgmt_ready: bool,
    /// switch regulator i is on (bit i)
    pub sw: u8,
    pub pwr_good: bool,
}

pub struct Pmic {
    pub kind: PmicKind,
    pub hid: u8,
    pub fault: Option<PmicFault>,
    r: [u8; 256],
    vin_t: Option<Ps>,
    en_t: Option<Ps>,
    dis_t: Option<Ps>,
    ov_t: Option<Ps>,
    pg_in_low_t: Option<Ps>,
    /// model values inside the spec limits (settable so tests can sit exactly on a limit)
    pub t18: Ps,
    pub t10: Ps,
    pub tmgmt: Ps,
    /// step between switch regulators in the power-on sequence and PWR_GOOD delay (defined here)
    pub t_step: Ps,
    pub t_pg: Ps,
    pub t_off: Ps,
    pub findings: Vec<(PmicRule, Ps, String)>,
    ptr: usize,
    got_ptr: bool,
    cleared: [std::cell::Cell<u8>; 3],
    stim_prev: u64,
    /// I3C Basic mode (SETAASA), JESD301-2 6.15.2
    i3c: bool,
}

impl Pmic {
    pub fn new(kind: PmicKind, hid: u8) -> Pmic {
        Pmic {
            kind,
            hid: hid & 7,
            fault: None,
            r: [0; 256],
            vin_t: None,
            en_t: None,
            dis_t: None,
            ov_t: None,
            pg_in_low_t: None,
            t18: kind.t18_max() - 500 * US,
            t10: 500 * US,
            tmgmt: 2_500 * US,
            t_step: 1_000 * US,
            t_pg: 4_000 * US,
            t_off: 1_000 * US,
            findings: Vec::new(),
            ptr: 0,
            got_ptr: false,
            cleared: Default::default(),
            stim_prev: 0,
            i3c: false,
        }
    }

    /// VIN_Bulk became stable at `t`.
    pub fn vin_stable(&mut self, t: Ps) {
        self.vin_t = Some(t);
    }
    /// The VR_EN pin / the sensed output over-voltage / PWR_GOOD input as model inputs.
    pub fn output_ov(&mut self, t: Ps) {
        self.ov_t = Some(t);
    }
    pub fn pwr_good_in(&mut self, t: Ps, high: bool) {
        self.pg_in_low_t = if high { None } else { Some(t) };
    }

    fn t18_eff(&self) -> Ps {
        if self.fault == Some(PmicFault::Slow18) { self.t18.max(self.kind.t18_max()) + 100 * US } else { self.t18 }
    }

    fn mgmt_ready_at(&self) -> Option<Ps> {
        self.vin_t.map(|v| v + self.t18_eff() + self.tmgmt)
    }

    /// The time the regulators were switched off after the enable (VR Disable, output over-voltage, PWR_GOOD input low), if any.
    fn off_time(&self) -> Option<Ps> {
        let en = self.en_t?;
        let mut off: Option<Ps> = self.dis_t.filter(|&d| d >= en);
        let ov = self.ov_t.filter(|_| self.fault != Some(PmicFault::NoOvShutdown)).map(|t| t + TOV_DISABLE_MAX / 2);
        let pg = self.pg_in_low_t.filter(|_| self.r[0x32] & 0x20 != 0 && self.fault != Some(PmicFault::PgInIgnored));
        for e in [ov, pg].into_iter().flatten().filter(|&e| e >= en) {
            off = Some(off.map_or(e, |o| o.min(e)));
        }
        off
    }

    fn enabled(&self, t: Ps) -> bool {
        self.en_t.is_some_and(|e| t >= e) && self.off_time().is_none_or(|o| t < o)
    }

    /// The output state at time `t`.
    pub fn outputs(&self, t: Ps) -> Outputs {
        let Some(v) = self.vin_t else { return Outputs { v18: false, v10: false, mgmt_ready: false, sw: 0, pwr_good: false } };
        let v18 = t >= v + self.t18_eff();
        let v10 = t >= v + self.t18_eff() + self.t10;
        let mgmt = t >= v + self.t18_eff() + self.tmgmt;
        let mut sw = 0u8;
        let mut pg = false;
        if let Some(e) = self.en_t {
            let off = self.off_time();
            let n = self.kind.switches();
            for i in 0..n {
                let on = e + (i as Ps + 1) * self.t_step;
                let gone = off.is_some_and(|o| t >= o + self.t_off);
                if t >= on && !gone {
                    sw |= 1 << i;
                }
            }
            let pg_at = (e + self.t_pg).max(e + n as Ps * self.t_step);
            pg = t >= pg_at && (off.is_none_or(|o| t < o) || (self.fault == Some(PmicFault::PgStuck) && self.dis_t.is_some()));
        }
        Outputs { v18, v10, mgmt_ready: mgmt, sw, pwr_good: pg }
    }

    /// Live status bits of R08, R09, R0A.
    fn live(&self, t: Ps) -> [u8; 3] {
        let o = self.outputs(t);
        let r08 = (u8::from(o.sw & 1 != 0) << 5) | (u8::from(o.sw & 2 != 0) << 3) | (u8::from(o.sw & 4 != 0) << 2);
        let r09 = u8::from(o.v18) << 5;
        let ov = self.ov_t.is_some_and(|x| t >= x);
        [r08, r09, u8::from(ov) << 7]
    }

    fn reg(&self, t: Ps, a: usize) -> u8 {
        match a {
            0x08..=0x0A => {
                let live = self.live(t)[a - 8];
                // a cleared bit stays cleared until its live condition ends (defined here)
                self.cleared[a - 8].set(self.cleared[a - 8].get() & live);
                let mut v = live & !self.cleared[a - 8].get() & !self.r[0x15 + (a - 8)];
                if self.fault == Some(PmicFault::StatusWritable) {
                    v |= self.r[a];
                }
                v
            }
            0x10..=0x14 => 0,
            0x32 => (self.r[0x32] & 0x20) | (u8::from(self.enabled(t)) << 7),
            0..=3 | 0x04..=0x07 | 0x0B..=0x0F => 0,
            _ => self.r[a],
        }
    }

    fn write_reg(&mut self, t: Ps, a: usize, b: u8) {
        match a {
            0x04..=0x0F => {
                if self.fault == Some(PmicFault::StatusWritable) {
                    self.r[a] = b;
                }
            }
            0x10..=0x12 => {
                if self.fault != Some(PmicFault::NoClear) {
                    let i = a - 0x10;
                    self.cleared[i].set(self.cleared[i].get() | b);
                }
            }
            0x32 => {
                let new_en = b & 0x80 != 0;
                let was_en = self.enabled(t);
                self.r[0x32] = b & 0x20;
                if new_en && !was_en {
                    self.enable(t);
                } else if !new_en && was_en {
                    self.dis_t = Some(t);
                }
            }
            0x15..=0x31 | 0x40..=0x42 => self.r[a] = b,
            _ => {}
        }
    }

    fn enable(&mut self, t: Ps) {
        if !self.vin_t.is_some_and(|v| t >= v + limu("pmic_tvin_en", TVIN_TO_EN_MIN)) {
            self.findings.push((PmicRule::I1, t, "VR Enable before tVIN_Bulk_to_VR_Enable".to_string()));
            return;
        }
        if self.r[0x40] & 0x58 == 0 {
            self.findings.push((PmicRule::I2, t, "VR Enable with no regulator selected in R40[6,4:3]".to_string()));
            return;
        }
        self.en_t = Some(t);
        self.dis_t = None;
    }

    pub fn pwr_good(&self, t: Ps) -> bool {
        self.outputs(t).pwr_good
    }
}

impl SbDev for Pmic {
    fn name(&self) -> &'static str {
        self.kind.name()
    }
    fn addr7(&self) -> Option<u8> {
        let a = self.kind.addr7(self.hid);
        Some(if self.fault == Some(PmicFault::BadAddr) { a ^ 0x10 } else { a })
    }
    fn select(&mut self, t: Ps, read: bool) -> bool {
        let ready = self.mgmt_ready_at().is_some_and(|m| t >= m);
        if !ready && self.fault != Some(PmicFault::EarlyMgmt) {
            return false;
        }
        if !read {
            self.got_ptr = false;
        }
        true
    }
    fn wr(&mut self, t: Ps, b: u8) -> bool {
        if !self.got_ptr {
            self.ptr = usize::from(b);
            self.got_ptr = true;
            return true;
        }
        let a = self.ptr;
        self.write_reg(t, a, b);
        self.ptr = (self.ptr + 1) & 0xff;
        true
    }
    fn rd(&mut self, t: Ps) -> u8 {
        let v = self.reg(t, self.ptr);
        self.ptr = (self.ptr + 1) & 0xff;
        v
    }
    fn stop(&mut self, _t: Ps) {}
    fn ccc(&mut self, _t: Ps, code: u8, payload: &[u8]) -> Vec<u8> {
        match code {
            ccc::SETHID => {
                if let Some(&b) = payload.first() {
                    self.hid = b & 7;
                }
            }
            ccc::SETAASA => self.i3c = true,
            ccc::RSTDAA => self.i3c = false,
            _ => {}
        }
        vec![]
    }
    fn i3c(&self) -> bool {
        self.i3c
    }
    fn bus_reset(&mut self, _t: Ps) {
        self.i3c = false;
    }
    fn stim(&mut self, t: Ps, v: u64) {
        let prev = self.stim_prev;
        let rose = |bit: u64| v & bit != 0 && prev & bit == 0;
        if rose(1) {
            self.vin_stable(t);
        }
        if rose(2) {
            self.output_ov(t);
        }
        if rose(4) {
            self.pwr_good_in(t, false);
        }
        if v & 4 == 0 && prev & 4 != 0 {
            self.pwr_good_in(t, true);
        }
        self.stim_prev = v;
    }
    fn pins(&self, t: Ps) -> u64 {
        let o = self.outputs(t);
        u64::from(o.v18) | u64::from(o.v10) << 1 | u64::from(o.mgmt_ready) << 2 | u64::from(o.sw) << 3 | u64::from(o.pwr_good) << 7
    }
    fn take_findings(&mut self) -> Vec<(&'static str, Ps, String)> {
        std::mem::take(&mut self.findings).into_iter().map(|(r, t, m)| (r.id(), t, m)).collect()
    }
}

