// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The IEEE 1500 wrapper serial port of one channel (JESD270-4A §13.2, §13.4 Tables 118 / 119, §13.5 Table 120, §13.7 Table 146): the 14-bit WIR (WIR[13:8] channel select,
//! WIR[7:0] instruction) and the wrapper data registers of the implemented instructions: BYPASS, HBM_RESET (no WDR effect: defined here), DEVICE_ID, TEMPERATURE,
//! MODE_REGISTER_DUMP_SET, SOFT_LANE_REPAIR and HARD_LANE_REPAIR. Unsupported instruction codes default to BYPASS when the WIR is updated (Table 120 note 1).
//!
//! The serial protocol: WSI is shifted in LSB first and the LSB is shifted out first (Table 120 note 3); SelectWIR directs shift / update to the WIR (a CaptureWR does not
//! load the WIR); CaptureWR loads the shift stage, ShiftWR shifts it on the WRCK rising edge, UpdateWR transfers it on the falling edge; WSO follows the shift stage LSB after the
//! falling edge. A channel that is not addressed ignores capture, shift and update (note 2); global instructions (BYPASS, HBM_RESET, TEMPERATURE, `Xh`) are executed by every channel.
//!
//! Limits (Table 146): tCKTP >= 20 ns, tCKTPH / tCKTPL >= 0.45 tCKTP, tWRSTL >= 100 ns, tWINIT1 >= 3 tCKTP; tSLREP is blank in the table (note 17): 1 us **defined here**.
//! WDR lengths: DEVICE_ID 182, TEMPERATURE 9, MODE_REGISTER_DUMP_SET 1607 (the layout beyond the 20 mode registers is vendor specific: the registers MR0..MR19 are the first 160 bits,
//! the rest is zero, **defined here**), LANE_REPAIR 40 bits (45 bits in channels 1 and 17, which carry the WSO[4:0] field; the WSO remap has no pin effect in this one-WSO model).

use crate::device::Device;
use crate::pins::{Bits, PinsIn};
use crate::remap::{LaneRepair, Remap};
use crate::rules::Rule;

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

/// Limits in femtoseconds (the time base of this model).
pub const T_CKTP_FS: u64 = 20_000_000;
pub const T_WRSTL_FS: u64 = 100_000_000;
pub const T_SLREP_FS: u64 = 1_000_000_000;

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
    soft_fs: Option<u64>,
}

impl Wsp {
    pub fn new(channel: u8) -> Wsp {
        Wsp { channel, wir_s: 0, wir: 0, wdr: vec![false], wso: false, prev_wrck: None, prev_wrst: None, last_rise: None, last_fall: None, wrst_fall: None, wrst_rise: None, soft_fs: None }
    }
    pub fn wso(&self) -> Bits {
        Bits::bit(self.wso)
    }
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
        matches!(i, op::BYPASS | op::HBM_RESET | op::TEMPERATURE | op::WOSC_RUN | op::WOSC_COUNT)
    }
    /// Table 118 / 119: 00h-1Fh channel 0-31, 3Fh and 3Eh all channels; the group codes 38h-3Dh select vendor-specific groups (every channel answers, defined here).
    pub fn selected(&self) -> bool {
        let code = (self.wir >> 8 & 0x3f) as u8;
        Self::global(self.instruction()) || code >= 0x38 || code == self.channel
    }
    pub fn wdr_len(&self, instr: u8) -> usize {
        match instr {
            op::DEVICE_ID => 182,
            op::DWORD_MISR => 320,
            op::AWORD_MISR => 38,
            op::AWORD_MISR_CONFIG => 8,
            op::READ_LFSR_COMPARE_STICKY => 99,
            op::TEMPERATURE => 9,
            op::MODE_REGISTER_DUMP_SET => 1607,
            op::SOFT_LANE_REPAIR | op::HARD_LANE_REPAIR => {
                if self.channel == 1 || self.channel == 17 { 45 } else { 40 }
            }
            op::EXTEST_RX | op::EXTEST_TX => crate::bscan::WBR_LEN,
            op::MBIST => crate::testregs::MBIST_LEN,
            op::SOFT_REPAIR | op::HARD_REPAIR => 25,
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
}

fn bits_of(v: u128, n: usize) -> Vec<bool> {
    (0..n).map(|i| i < 128 && v >> i & 1 == 1).collect()
}
fn value_of(b: &[bool]) -> u128 {
    b.iter().take(128).enumerate().fold(0u128, |a, (i, x)| a | (*x as u128) << i)
}

impl Device {
    /// The 182-bit DEVICE_ID (Table 132): the feature bits, the RFM / ARFM / DRFM fields and the RAA thresholds of the default level and of the levels A - C from `DeviceId` (the
    /// values the RFM logic uses), the density code of the stack (3.2), CHANNEL_AVAILABLE and the production data of `DeviceId`. Defined here: the production data (year, week, serial,
    /// manufacturer, part number) and PPR_RA = 0.
    pub(crate) fn device_id_bits(&self) -> Vec<bool> {
        let id = &self.cfg.options.dev_id;
        let mut b = vec![false; 182];
        let mut put = |lo: usize, n: usize, v: u64| {
            for i in 0..n {
                b[lo + i] = v >> i & 1 == 1;
            }
        };
        put(181, 1, id.prog_rdqs_pst as u64);
        put(180, 1, id.sre_ecs_flag as u64);
        put(179, 1, id.extended_mr as u64);
        put(178, 1, id.read_dca as u64);
        put(177, 1, id.rxoffc as u64);
        put(176, 1, id.low_temp as u64);
        put(173, 3, id.opt_features as u64);
        put(172, 1, id.per_pc_vrefd as u64);
        put(171, 1, id.shared_rep_res as u64);
        put(170, 1, id.ppr_rsvd as u64);
        put(156, 14, id.ppr_ra as u64);
        // levels C, B, A at [155:138] (RAADEC, RAAMMT[1:0], RAAIMT[2:0] each); `level[0]` is level A (MR8 OP[5:4] = 01)
        for (k, base) in [(2usize, 150usize), (1, 144), (0, 138)] {
            let (imt, mmt, dec) = id.level[k];
            put(base, 3, imt as u64);
            put(base + 3, 2, mmt as u64);
            put(base + 5, 1, dec as u64);
        }
        put(132, 3, id.raaimt as u64);
        put(135, 2, id.raammt as u64);
        put(137, 1, id.raadec as u64);
        put(130, 2, id.drfm_brc as u64);
        put(129, 1, id.arfm as u64);
        put(128, 1, id.rfm as u64);
        put(120, 8, id.year as u64);
        put(112, 8, id.week as u64);
        put(48, 64, id.serial);
        put(44, 4, id.manufacturer as u64);
        put(40, 4, self.cfg.stack.density_code() as u64);
        put(8, 32, id.channels as u64);
        put(0, 8, id.part as u64);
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
                    let lim = self.lit_fs("tWRSTL", T_WRSTL_FS);
                    if self.wsp.prev_wrst.is_some() && width < lim {
                        self.report(Rule::tWRSTL, None, format!("WRST_n low {width} fs, tWRSTL = {lim} fs"));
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
        let tcktp = self.lit_fs("tCKTP", T_CKTP_FS);
        if let Some(r) = self.wsp.last_rise {
            let per = now - r;
            if per < tcktp {
                self.report(Rule::tCKTP, None, format!("WRCK period {per} fs, tCKTP = {tcktp} fs"));
            }
            if let Some(f) = self.wsp.last_fall {
                let low = now - f;
                let lim = self.lit_fs("tCKTPL", T_CKTP_FS * 45 / 100);
                if low < lim {
                    self.report(Rule::tCKTPL, None, format!("WRCK low {low} fs, tCKTPL = {lim} fs"));
                }
            }
        }
        if let Some(rs) = self.wsp.wrst_rise {
            let since = now - rs;
            let lim = self.lit_fs("tWINIT1", 3 * T_CKTP_FS);
            if since < lim && self.wsp.last_rise.is_none_or(|r| r < rs) {
                self.report(Rule::tWINIT1, None, format!("WRCK edge {since} fs after WRST_n high, tWINIT1 = {lim} fs"));
            }
        }
        self.wsp.last_rise = Some(now);
        let (sel, cap, shift) = (p.select_wir.level() == Some(true), p.capture_wr.level() == Some(true), p.shift_wr.level() == Some(true));
        if cap && shift {
            self.report(Rule::wsp_protocol, None, "CaptureWR and ShiftWR asserted together".into());
        }
        let wsi = p.wsi.level() == Some(true);
        if sel {
            if shift {
                self.wsp.wir_s = (self.wsp.wir_s >> 1) | (wsi as u16) << 13;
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
            let lim = self.lit_fs("tCKTPH", T_CKTP_FS * 45 / 100);
            if high < lim {
                self.report(Rule::tCKTPH, None, format!("WRCK high {high} fs, tCKTPH = {lim} fs"));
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
        if let Some(s) = self.wsp.soft_fs.take() {
            let lim = self.lit_fs("tSLREP", T_SLREP_FS);
            let el = self.now - s;
            if el < lim {
                self.report(Rule::tSLREP, None, format!("instruction changed {el} fs after SOFT_LANE_REPAIR, tSLREP = {lim} fs"));
            }
        }
        self.wsp.wir = self.wsp.wir_s;
        let n = self.wsp.wdr_len(self.wsp.instruction());
        self.wsp.wdr = vec![false; n];
        let i = self.wsp.instruction();
        let sel = self.wsp.selected();
        if !matches!(i, op::BYPASS | op::DEVICE_ID | op::CHANNEL_DISABLE) && sel {
            self.tr.other_instr = true;
        }
        self.tr.bscan_rx = i == op::EXTEST_RX && sel && !self.disabled;
        self.tr.bscan_tx = i == op::EXTEST_TX && sel && !self.disabled;
        if i != op::CHANNEL_ID {
            self.tr.chan_id = false;
        }
    }

    fn wdr_capture(&mut self, p: &PinsIn) {
        let i = self.wsp.instruction();
        let n = self.wsp.wdr_len(i);
        if Device::lb_len(i).is_some() {
            self.wsp.wdr = self.lb_capture(i);
            return;
        }
        if let Some(b) = self.capture_ext(i, p) {
            self.wsp.wdr = b;
            return;
        }
        self.wsp.wdr = match i {
            op::DEVICE_ID => self.device_id_bits(),
            op::TEMPERATURE => bits_of(self.temperature_c.clamp(0, 511) as u128, n),
            op::MODE_REGISTER_DUMP_SET => {
                let mut b = vec![false; n];
                for (k, m) in self.mr.raw.iter().enumerate() {
                    for j in 0..8 {
                        b[8 * k + j] = m >> j & 1 == 1;
                    }
                }
                b
            }
            op::SOFT_LANE_REPAIR => bits_of(self.remap.regs.to_wdr() as u128 | (self.wsp_wso_field as u128) << 40, n),
            op::HARD_LANE_REPAIR => bits_of(self.lane_hard.to_wdr() as u128 | (self.hard_wso_field as u128) << 40, n),
            _ => return,
        };
    }

    fn wdr_update(&mut self) {
        let i = self.wsp.instruction();
        match i {
            op::SOFT_LANE_REPAIR => {
                let v = value_of(&self.wsp.wdr);
                self.remap = Remap::new(LaneRepair::from_wdr(v as u64));
                self.wsp_wso_field = if self.wsp.wdr.len() > 40 { (v >> 40 & 0x1f) as u8 } else { 0x1f };
                self.wsp.soft_fs = Some(self.now);
            }
            op::HARD_LANE_REPAIR => {
                let v = value_of(&self.wsp.wdr);
                self.lane_hard = LaneRepair::from_wdr(v as u64);
                self.hard_wso_field = if self.wsp.wdr.len() > 40 { (v >> 40 & 0x1f) as u8 } else { 0x1f };
            }
            op::DWORD_MISR | op::AWORD_MISR_CONFIG => self.lb_update(i),
            op::MBIST | op::SOFT_REPAIR | op::HARD_REPAIR | op::CHANNEL_ID | op::CHANNEL_DISABLE | op::WOSC_RUN | op::SELF_REP => self.update_ext(i),
            op::MODE_REGISTER_DUMP_SET => {
                for k in 0..self.mr.raw.len() {
                    let mut m = 0u8;
                    for j in 0..8 {
                        m |= (self.wsp.wdr.get(8 * k + j).copied().unwrap_or(false) as u8) << j;
                    }
                    if self.mr.raw[k] != m {
                        self.mr.raw[k] = m;
                        self.mr.written[k] = true;
                        if k == 7 {
                            self.lb_mr7_written();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
