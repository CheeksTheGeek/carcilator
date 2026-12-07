// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The IEEE 1500 wrapper serial port of one channel (JESD238B.01 §13.2, §13.4, §13.5, §13.7 Table 134): the 13-bit WIR (WIR[12:8] channel select, WIR[7:0] instruction)
//! and the wrapper data registers of the instructions this model implements: BYPASS, HBM_RESET (no WDR effect: defined here), DEVICE_ID, TEMPERATURE,
//! MODE_REGISTER_DUMP_SET, SOFT_LANE_REPAIR and HARD_LANE_REPAIR. Every other encoding (EXTEST, MBIST, MISR, ...) is connected as BYPASS (unimplemented
//! instructions: §13.2.3 default). Capture and shift happen on the WRCK rising edge, update on the falling edge, WSO follows the shift stage LSB after the falling edge.
//!
//! Limits (Table 134): tCKTP >= 20 ns, tCKTPH / tCKTPL >= 0.45 tCKTP, tWRSTL >= 100 ns, tWINIT1 >= 3 tCKTP; tSLREP (SOFT_LANE_REPAIR minimum waiting time) is blank
//! in the table (note 17): **defined here** as 1 us.

use crate::device::Channel;
use crate::pins::{Bits, PinsIn};
use crate::remap::{LaneRepair, Remap};
use crate::rules::Rule;

/// Instruction opcodes (Table 108).
pub mod op {
    pub const BYPASS: u8 = 0x00;
    pub const EXTEST_RX: u8 = 0x01;
    pub const EXTEST_TX: u8 = 0x02;
    pub const HBM_RESET: u8 = 0x05;
    pub const DWORD_MISR: u8 = 0x09;
    pub const AWORD_MISR: u8 = 0x0a;
    pub const AWORD_MISR_CONFIG: u8 = 0x0d;
    pub const READ_LFSR_COMPARE_STICKY: u8 = 0x11;
    pub const MBIST: u8 = 0x06;
    pub const SOFT_REPAIR: u8 = 0x07;
    pub const HARD_REPAIR: u8 = 0x08;
    pub const CHANNEL_ID: u8 = 0x0b;
    pub const DEVICE_ID: u8 = 0x0e;
    pub const TEMPERATURE: u8 = 0x0f;
    pub const MODE_REGISTER_DUMP_SET: u8 = 0x10;
    pub const SOFT_LANE_REPAIR: u8 = 0x12;
    pub const HARD_LANE_REPAIR: u8 = 0x13;
    pub const CHANNEL_DISABLE: u8 = 0x14;
    pub const CHANNEL_TEMPERATURE: u8 = 0x15;
    pub const WOSC_RUN: u8 = 0x16;
    pub const WOSC_COUNT: u8 = 0x17;
    pub const ECS_ERROR_LOG: u8 = 0x18;
    pub const HS_REP_CAP: u8 = 0x19;
    pub const SELF_REP: u8 = 0x1a;
    pub const SELF_REP_RESULTS: u8 = 0x1b;
}

/// tCKTP minimum (ps) and the derived limits.
pub const T_CKTP_PS: u64 = 20_000;
pub const T_WRSTL_PS: u64 = 100_000;
pub const T_SLREP_PS: u64 = 1_000_000;

#[derive(Clone, Debug)]
pub struct Wsp {
    pub channel: u8,
    pub wir_s: u16,
    pub wir: u16,
    pub wdr: Vec<bool>,
    wso: bool,
    prev_wrck: Option<bool>,
    prev_wrst: Option<bool>,
    last_rise: Option<u64>,
    last_fall: Option<u64>,
    wrst_fall: Option<u64>,
    wrst_rise: Option<u64>,
    soft_ps: Option<u64>,
}

impl Wsp {
    pub fn new(channel: u8) -> Wsp {
        Wsp { channel, wir_s: 0, wir: 0, wdr: vec![false], wso: false, prev_wrck: None, prev_wrst: None, last_rise: None, last_fall: None, wrst_fall: None, wrst_rise: None, soft_ps: None }
    }
    pub fn wso(&self) -> Bits {
        Bits::bit(self.wso)
    }
    /// The instruction in effect (unimplemented encodings are BYPASS).
    pub fn instruction(&self) -> u8 {
        match (self.wir & 0xff) as u8 {
            o @ (op::BYPASS
            | op::EXTEST_RX
            | op::EXTEST_TX
            | op::HBM_RESET
            | op::DWORD_MISR
            | op::AWORD_MISR
            | op::AWORD_MISR_CONFIG
            | op::READ_LFSR_COMPARE_STICKY
            | op::MBIST
            | op::SOFT_REPAIR
            | op::HARD_REPAIR
            | op::CHANNEL_ID
            | op::DEVICE_ID
            | op::TEMPERATURE
            | op::MODE_REGISTER_DUMP_SET
            | op::SOFT_LANE_REPAIR
            | op::HARD_LANE_REPAIR
            | op::CHANNEL_DISABLE
            | op::CHANNEL_TEMPERATURE
            | op::WOSC_RUN
            | op::WOSC_COUNT
            | op::ECS_ERROR_LOG
            | op::HS_REP_CAP
            | op::SELF_REP
            | op::SELF_REP_RESULTS) => o,
            _ => op::BYPASS,
        }
    }
    fn global(i: u8) -> bool {
        matches!(i, op::BYPASS | op::HBM_RESET | op::TEMPERATURE)
    }
    /// Is this channel addressed (Table 107: 00h-0Fh channel a-p, 1Fh all, 1Ch / 1Dh vendor groups, global instructions ignore the field)?
    pub fn selected(&self) -> bool {
        let code = (self.wir >> 8 & 0x1f) as u8;
        Self::global(self.instruction()) || code == 0x1f || code == self.channel
    }
    pub fn wdr_len(instr: u8) -> usize {
        match instr {
            op::DEVICE_ID => 160,
            op::DWORD_MISR => 320,
            op::AWORD_MISR => 38,
            op::AWORD_MISR_CONFIG => 8,
            op::READ_LFSR_COMPARE_STICKY => 99,
            op::TEMPERATURE => 9,
            op::MODE_REGISTER_DUMP_SET => 128,
            op::SOFT_LANE_REPAIR | op::HARD_LANE_REPAIR => 40,
            op::EXTEST_RX | op::EXTEST_TX => crate::bscan::WBR_LEN,
            op::MBIST => crate::testregs::MBIST_LEN,
            op::SOFT_REPAIR | op::HARD_REPAIR => 26,
            op::CHANNEL_TEMPERATURE => 36,
            op::WOSC_COUNT => 25,
            op::ECS_ERROR_LOG => 216,
            op::HS_REP_CAP => 256,
            op::SELF_REP => 9,
            op::SELF_REP_RESULTS => 8,
            _ => 1,
        }
    }
    pub fn reset(&mut self) {
        self.wir_s = 0;
        self.wir = 0;
        self.wdr = vec![false];
    }
    /// The instruction that makes `ShiftWR` drive the boundary register outputs directly (no update stage, Table 110).
    pub fn is_extest_tx(&self) -> bool {
        self.instruction() == op::EXTEST_TX
    }
}

fn bits_of(v: u128, n: usize) -> Vec<bool> {
    (0..n).map(|i| i < 128 && v >> i & 1 == 1).collect()
}
fn value_of(b: &[bool]) -> u128 {
    b.iter().take(128).enumerate().fold(0u128, |a, (i, x)| a | (*x as u128) << i)
}

impl Channel {
    /// The 160-bit DEVICE_ID (Table 120): the density code from the die size and the stack height (§3 channel addressing), the RFM / ARFM bits and the RAA thresholds of the default
    /// level and of the levels A - C from the options the RFM logic uses, CHANNEL_AVAILABLE, the production data of `Options::id`. Defined here: OPT_FEATURES 0, PPR_RSVD 0, PPR_RA 0 (every
    /// row address bit is evaluated: a repair covers one row), the levels A - C reuse `rfm_levels[1..4]`.
    pub(crate) fn device_id_bits(&self) -> Vec<bool> {
        let mut b = vec![false; 160];
        let mut put = |lo: usize, n: usize, v: u64| {
            for i in 0..n {
                b[lo + i] = v >> i & 1 == 1;
            }
        };
        let o = &self.cfg.opts;
        let level = |l: &crate::config::RfmLevel| -> (u64, u64, u64) { (((l.raaimt - 32) / 8) as u64, (l.raammt / l.raaimt - 3) as u64, l.raadec_half as u64) };
        put(154, 1, o.id.shared_rep as u64);
        // levels C, B, A at [137:120] (RAADEC, RAAMMT[1:0], RAAIMT[2:0] each), the default level at [119:114]
        for (k, base) in [(3usize, 132usize), (2, 126), (1, 120)] {
            let (imt, mmt, dec) = level(&o.rfm_levels[k]);
            put(base, 3, imt);
            put(base + 3, 2, mmt);
            put(base + 5, 1, dec);
        }
        let (imt, mmt, dec) = level(&o.rfm_levels[0]);
        put(114, 3, imt);
        put(117, 2, mmt);
        put(119, 1, dec);
        put(113, 1, o.arfm as u64);
        put(112, 1, o.rfm_required as u64);
        put(104, 8, o.id.year as u64);
        put(96, 8, o.id.week as u64);
        put(32, 64, o.id.serial);
        put(28, 4, o.id.manufacturer as u64);
        let die = match self.cfg.die_gb {
            8 => 0u64,
            16 => 1,
            24 => 2,
            _ => 3,
        };
        put(24, 4, die << 2 | (self.cfg.stack_high / 4).saturating_sub(1).min(3) as u64);
        put(8, 16, o.id.channels as u64);
        put(0, 8, o.id.part as u64);
        b
    }

    /// Watch the port pins at the current `now` (called by `eval` with the raw pins).
    pub(crate) fn watch_wsp(&mut self, p: &PinsIn) {
        let now = self.now;
        if let Some(w) = p.wrst_n.level().filter(|&w| self.wsp.prev_wrst != Some(w)) {
            if !w {
                self.wsp.wrst_fall = Some(now);
                self.wsp.reset();
                self.lb_wrst();
                self.tr.bscan_tx = false;
                self.tr.bscan_rx = false;
                self.tr.chan_id = false;
                self.tr.other_instr = false;
                // a disabled channel is enabled again by RESET_n AND WRST_n LOW (§13.5.16)
                if p.reset_n.level() == Some(false) {
                    self.disabled = false;
                }
            } else {
                if let Some(f) = self.wsp.wrst_fall {
                    let width = now - f;
                    let lim = self.lit("tWRSTL", T_WRSTL_PS);
                    if self.wsp.prev_wrst.is_some() && width < lim {
                        self.report(Rule::tWRSTL, None, None, format!("WRST_n low {width} ps, tWRSTL = {lim} ps"));
                    }
                }
                self.wsp.wrst_rise = Some(now);
            }
            self.wsp.prev_wrst = Some(w);
        }
        let Some(ck) = p.wrck.level() else { return };
        let prev = self.wsp.prev_wrck;
        self.wsp.prev_wrck = Some(ck);
        if prev.is_none() || prev == Some(ck) || p.wrst_n.level() != Some(true) {
            return;
        }
        if ck {
            self.wrck_rise(p, now);
        } else {
            self.wrck_fall(p, now);
        }
    }

    fn wrck_rise(&mut self, p: &PinsIn, now: u64) {
        let tcktp = self.lit("tCKTP", T_CKTP_PS);
        if let Some(r) = self.wsp.last_rise {
            let per = now - r;
            if per < tcktp {
                self.report(Rule::tCKTP, None, None, format!("WRCK period {per} ps, tCKTP = {tcktp} ps"));
            }
            if let Some(f) = self.wsp.last_fall {
                let low = now - f;
                let lim = self.lit("tCKTPL", T_CKTP_PS * 45 / 100);
                if low < lim {
                    self.report(Rule::tCKTPL, None, None, format!("WRCK low {low} ps, tCKTPL = {lim} ps"));
                }
            }
        }
        if let Some(rs) = self.wsp.wrst_rise {
            let since = now - rs;
            let lim = self.lit("tWINIT1", 3 * T_CKTP_PS);
            if since < lim && self.wsp.last_rise.is_none_or(|r| r < rs) {
                self.report(Rule::tWINIT1, None, None, format!("WRCK edge {since} ps after WRST_n high, tWINIT1 = {lim} ps"));
            }
        }
        self.wsp.last_rise = Some(now);
        let (sel, cap, shift) = (p.select_wir.level() == Some(true), p.capture_wr.level() == Some(true), p.shift_wr.level() == Some(true));
        if cap && shift {
            self.report(Rule::wsp_protocol, None, None, "CaptureWR and ShiftWR asserted together".into());
        }
        let wsi = p.wsi.level() == Some(true);
        if sel {
            if shift {
                self.wsp.wir_s = (self.wsp.wir_s >> 1) | (wsi as u16) << 12;
            }
            return;
        }
        if !self.wsp.selected() {
            return;
        }
        if cap {
            self.wdr_capture(p);
        }
        if shift && !self.wsp.wdr.is_empty() {
            self.wsp.wdr.remove(0);
            self.wsp.wdr.push(wsi);
        }
    }

    fn wrck_fall(&mut self, p: &PinsIn, now: u64) {
        if let Some(r) = self.wsp.last_rise {
            let high = now - r;
            let lim = self.lit("tCKTPH", T_CKTP_PS * 45 / 100);
            if high < lim {
                self.report(Rule::tCKTPH, None, None, format!("WRCK high {high} ps, tCKTPH = {lim} ps"));
            }
        }
        self.wsp.last_fall = Some(now);
        let sel = p.select_wir.level() == Some(true);
        if p.update_wr.level() == Some(true) {
            if sel {
                self.wir_update();
            } else if self.wsp.selected() {
                self.wdr_update();
            }
        }
        self.wsp.wso = if sel { self.wsp.wir_s & 1 == 1 } else if self.wsp.selected() { self.wsp.wdr.first().copied().unwrap_or(false) } else { self.wsp.wso };
    }

    fn wir_update(&mut self) {
        if let Some(s) = self.wsp.soft_ps.take() {
            let lim = self.lit("tSLREP", T_SLREP_PS);
            let el = self.now - s;
            if el < lim {
                self.report(Rule::tSLREP, None, None, format!("instruction changed {el} ps after SOFT_LANE_REPAIR, tSLREP = {lim} ps"));
            }
        }
        self.wsp.wir = self.wsp.wir_s;
        self.wsp.wdr = vec![false; Wsp::wdr_len(self.wsp.instruction())];
        let i = self.wsp.instruction();
        let sel = self.wsp.selected();
        if !matches!(i, op::BYPASS | op::DEVICE_ID | op::CHANNEL_DISABLE) && sel {
            self.tr.other_instr = true;
        }
        // the boundary register takes the pins over as soon as EXTEST_x is the current instruction on a selected, enabled channel
        self.tr.bscan_rx = i == op::EXTEST_RX && sel && !self.disabled;
        self.tr.bscan_tx = i == op::EXTEST_TX && sel && !self.disabled;
        if i != op::CHANNEL_ID {
            self.tr.chan_id = false;
        }
    }

    fn wdr_capture(&mut self, p: &PinsIn) {
        let i = self.wsp.instruction();
        let n = Wsp::wdr_len(i);
        if Channel::lb_len(i).is_some() {
            self.wsp.wdr = self.lb_capture(i);
            return;
        }
        if let Some(b) = self.capture_ext(i, p) {
            self.wsp.wdr = b;
            return;
        }
        self.wsp.wdr = match i {
            op::DEVICE_ID => self.device_id_bits(),
            op::TEMPERATURE => bits_of(self.temp_c.clamp(0, 511) as u128, n),
            op::MODE_REGISTER_DUMP_SET => bits_of(self.mr.r.iter().enumerate().fold(0u128, |a, (k, m)| a | (*m as u128) << (8 * k)), n),
            op::SOFT_LANE_REPAIR => bits_of(self.remap.regs.to_wdr() as u128, n),
            op::HARD_LANE_REPAIR => bits_of(self.lane_hard.to_wdr() as u128, n),
            _ => return,
        };
    }

    fn wdr_update(&mut self) {
        let i = self.wsp.instruction();
        let v = value_of(&self.wsp.wdr);
        match i {
            op::SOFT_LANE_REPAIR => {
                self.remap = Remap::new(LaneRepair::from_wdr(v as u64));
                self.wsp.soft_ps = Some(self.now);
            }
            op::HARD_LANE_REPAIR => self.lane_hard = LaneRepair::from_wdr(v as u64),
            op::DWORD_MISR | op::AWORD_MISR_CONFIG => self.lb_update(i),
            op::MBIST | op::SOFT_REPAIR | op::HARD_REPAIR | op::CHANNEL_ID | op::CHANNEL_DISABLE | op::WOSC_RUN | op::SELF_REP => self.update_ext(i),
            op::MODE_REGISTER_DUMP_SET => {
                for k in 0..16usize {
                    let m = (v >> (8 * k)) as u8;
                    if self.mr.r[k] != m {
                        self.set_mode_register(k, m);
                    }
                }
            }
            _ => {}
        }
    }
}
