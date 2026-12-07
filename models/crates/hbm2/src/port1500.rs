// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The IEEE 1500 wrapper serial port of one channel (JESD235D §13.2): 12-bit WIR (channel select + instruction), the wrapper data registers of Table 84
//! (behavioural: BYPASS, DEVICE_ID, TEMPERATURE, MODE_REGISTER_DUMP_SET, HBM_RESET, SOFT/HARD_LANE_REPAIR, MISR_MASK, AWORD_MISR_CONFIG, CHANNEL_ID,
//! EXTEST_RX/TX; the MISR read-back registers hold their preset; MBIST, SOFT_REPAIR, HARD_REPAIR, INTEST_* are stubs with a defined-here length).

use crate::config::{Config, Mode, Variant};
use crate::device::Channel;
use crate::pins::{Bits, PinsIn};
use crate::remap::LaneRepair;
use crate::rules::Rule;

/// Instruction opcodes (Table 84).
pub mod op {
    pub const BYPASS: u8 = 0x00;
    pub const EXTEST_RX: u8 = 0x01;
    pub const EXTEST_TX: u8 = 0x02;
    pub const INTEST_RX: u8 = 0x03;
    pub const INTEST_TX: u8 = 0x04;
    pub const HBM_RESET: u8 = 0x05;
    pub const MBIST: u8 = 0x06;
    pub const SOFT_REPAIR: u8 = 0x07;
    pub const HARD_REPAIR: u8 = 0x08;
    pub const DWORD_MISR: u8 = 0x09;
    pub const AWORD_MISR: u8 = 0x0a;
    pub const CHANNEL_ID: u8 = 0x0b;
    pub const MISR_MASK: u8 = 0x0c;
    pub const AWORD_MISR_CONFIG: u8 = 0x0d;
    pub const DEVICE_ID: u8 = 0x0e;
    pub const TEMPERATURE: u8 = 0x0f;
    pub const MODE_REGISTER_DUMP_SET: u8 = 0x10;
    pub const READ_LFSR_COMPARE_STICKY: u8 = 0x11;
    pub const MODE_REGISTER_DUMP_SET_UNUSED: u8 = 0xff;
    pub const SOFT_LANE_REPAIR: u8 = 0x12;
    pub const HARD_LANE_REPAIR: u8 = 0x13;
}

/// A wrapper data register: shift stage as a bit vector (index 0 = LSB, shifted out first).
#[derive(Clone, Debug, Default)]
pub struct Wdr {
    pub bits: Vec<bool>,
}

impl Wdr {
    pub fn from_u128(v: u128, len: usize) -> Wdr {
        Wdr { bits: (0..len).map(|i| i < 128 && v >> i & 1 == 1).collect() }
    }
    pub fn to_u128(&self) -> u128 {
        self.bits.iter().take(128).enumerate().fold(0u128, |a, (i, b)| a | (*b as u128) << i)
    }
}

/// Actions a WDR update asks the channel to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// MODE_REGISTER_DUMP_SET update: the 16 registers.
    SetMrs([u8; 16]),
    SoftLane(LaneRepair),
    HardLane(LaneRepair),
    /// HBM_RESET WDR bit.
    HbmReset(bool),
}

/// The port of one channel.
#[derive(Clone, Debug)]
pub struct Wsp {
    pub channel: u8,
    pub channels_available: u8,
    pub wir_s: u16,
    pub wir: u16,
    pub wdr: Wdr,
    pub misr_mask: u128,
    pub aword_cfg: u8,
    pub channel_id_on: bool,
    pub extest_on: bool,
    wso: bool,
    prev_wrck: Option<bool>,
    prev_wrst: Option<bool>,
    pub last_wrck_rise: Option<u64>,
    pub period: Option<u64>,
    pub last_wrck_fall: Option<u64>,
    pub wrst_fall_ps: Option<u64>,
    pub wrst_rise_ps: Option<u64>,
    pub soft_lane_ps: Option<u64>,
    pub hbm_reset_bit: bool,
    pub hbm_reset_ps: u64,
    has_r6: bool,
    pub tracing: bool,
}

impl Wsp {
    pub fn new(cfg: &Config) -> Wsp {
        Wsp {
            channel: cfg.opts.channel,
            channels_available: cfg.opts.channels_available,
            wir_s: 0,
            wir: 0,
            wdr: Wdr { bits: vec![false] },
            misr_mask: u128::MAX >> (128 - 72),
            aword_cfg: 0,
            channel_id_on: false,
            extest_on: false,
            wso: false,
            prev_wrck: None,
            prev_wrst: None,
            last_wrck_rise: None,
            period: None,
            last_wrck_fall: None,
            wrst_fall_ps: None,
            wrst_rise_ps: None,
            soft_lane_ps: None,
            hbm_reset_bit: false,
            hbm_reset_ps: 0,
            has_r6: cfg.org.has_r6() && cfg.variant == Variant::Hbm2,
            tracing: false,
        }
    }

    pub fn wso(&self) -> Bits {
        Bits::bit(self.wso)
    }

    pub fn opcode(&self) -> u8 {
        (self.wir & 0xff) as u8
    }

    /// The instruction in effect (unimplemented encodings default to BYPASS, §13.2.3).
    pub fn instruction(&self) -> u8 {
        let o = self.opcode();
        if o <= op::HARD_LANE_REPAIR { o } else { op::BYPASS }
    }

    fn global_instr(i: u8) -> bool {
        matches!(i, op::BYPASS | op::HBM_RESET | op::TEMPERATURE)
    }

    /// Is this channel addressed by the current WIR (Table 83)?
    pub fn selected(&self) -> bool {
        let code = (self.wir >> 8 & 15) as u8;
        Self::global_instr(self.instruction()) || code == 0xf || code == self.channel
    }

    /// WDR length of an instruction (Table 84; vendor specific ones are defined here).
    pub fn has_r6(&self) -> bool {
        self.has_r6
    }

    pub fn wdr_len(&self, instr: u8) -> usize {
        match instr {
            op::BYPASS | op::HBM_RESET | op::CHANNEL_ID => 1,
            op::EXTEST_RX | op::EXTEST_TX | op::INTEST_RX | op::INTEST_TX => {
                if self.has_r6 { 217 } else { 215 }
            }
            op::DWORD_MISR => 320,
            op::AWORD_MISR => 30,
            op::MISR_MASK | op::SOFT_LANE_REPAIR | op::HARD_LANE_REPAIR => 72,
            op::AWORD_MISR_CONFIG => 8,
            op::DEVICE_ID => 82,
            op::TEMPERATURE => 8,
            op::MODE_REGISTER_DUMP_SET => 128,
            op::READ_LFSR_COMPARE_STICKY => 175,
            // MBIST, SOFT_REPAIR, HARD_REPAIR, INTEST_RX/TX: vendor specific
            _ => 32,
        }
    }

    /// Asynchronous WRST_n LOW (§13.2.2.2.4).
    pub fn reset(&mut self) {
        self.wir_s = 0;
        self.wir = 0;
        self.wdr = Wdr { bits: vec![false] };
        self.misr_mask = u128::MAX >> (128 - 72);
        self.aword_cfg &= !0x08;
        self.channel_id_on = false;
        self.extest_on = false;
    }
}

impl Channel {
    pub(crate) fn watch_wsp(&mut self, p: &PinsIn) {
        let now = self.now;
        // WRST_n
        let wrst = p.wrst_n.level();
        if let Some(w) = wrst {
            let prev = self.wsp.prev_wrst;
            if prev != Some(w) {
                if !w {
                    self.wsp.wrst_fall_ps = Some(now);
                    self.wsp.reset();
                    self.lb_wrst();
                } else {
                    if let Some(f) = self.wsp.wrst_fall_ps {
                        let width = now as i64 - f as i64;
                        let lim = self.t.ps("tWRSTL");
                        if prev.is_some() && width < self.need(Rule::tWRSTL, lim) {
                            self.viol(Rule::tWRSTL, format!("WRST_n low {width} ps (tWRSTL {lim} ps)"));
                        }
                    }
                    self.wsp.wrst_rise_ps = Some(now);
                }
                self.wsp.prev_wrst = Some(w);
            }
        }
        let wrck = p.wrck.level();
        let Some(ck) = wrck else { return };
        let prev = self.wsp.prev_wrck;
        self.wsp.prev_wrck = Some(ck);
        if prev.is_none() || prev == Some(ck) {
            return;
        }
        if p.wrst_n.level() != Some(true) {
            return;
        }
        if ck {
            self.wrck_rise(p, now);
        } else {
            self.wrck_fall(p, now);
        }
    }

    fn wrck_rise(&mut self, p: &PinsIn, now: u64) {
        // port timing: WRCK period, 3 tCKTP after WRST_n high
        let tcktp = self.t.ps("tCKTP");
        if let Some(r) = self.wsp.last_wrck_rise {
            let per = now as i64 - r as i64;
            self.wsp.period = Some(per as u64);
            if per < self.need(Rule::tCKTP, tcktp) {
                self.viol(Rule::tCKTP, format!("WRCK period {per} ps (tCKTP {tcktp} ps)"));
            }
            if let Some(f) = self.wsp.last_wrck_fall {
                let low = now as i64 - f as i64;
                let lim = crate::timing::frac_min(450_000, tcktp);
                if low < self.need(Rule::tCKTPL, lim) {
                    self.viol(Rule::tCKTPL, format!("WRCK low {low} ps < {lim} ps"));
                }
            }
        }
        if let Some(rs) = self.wsp.wrst_rise_ps {
            let since = now as i64 - rs as i64;
            let lim = self.t.ps("tWINIT1");
            if since < self.need(Rule::tWINIT1, lim) && self.wsp.last_wrck_rise.is_none_or(|r| r < rs) {
                self.viol(Rule::tWINIT1, format!("WRCK edge {since} ps after WRST_n high (tWINIT1 {lim} ps)"));
            }
        }
        self.wsp.last_wrck_rise = Some(now);
        let (sel_wir, cap, shift) = (p.select_wir.level() == Some(true), p.capture_wr.level() == Some(true), p.shift_wr.level() == Some(true));
        if cap && shift {
            self.viol(Rule::wsp_protocol, "CaptureWR and ShiftWR asserted together");
        }
        if sel_wir {
            if shift {
                let wsi = p.wsi.level() == Some(true);
                self.wsp.wir_s = (self.wsp.wir_s >> 1) | (wsi as u16) << 11;
            }
            return;
        }
        if !self.wsp.selected() {
            return;
        }
        let instr = self.wsp.instruction();
        if cap {
            self.wdr_capture(instr, p);
        }
        if shift {
            let wsi = p.wsi.level() == Some(true);
            let b = &mut self.wsp.wdr.bits;
            if !b.is_empty() {
                b.remove(0);
                b.push(wsi);
            }
        }
    }

    fn wrck_fall(&mut self, p: &PinsIn, now: u64) {
        if let Some(r) = self.wsp.last_wrck_rise {
            // the unit of the pulse width is the parameter tCKTP (Table 105), not the instantaneous period
            let high = now as i64 - r as i64;
            let lim = crate::timing::frac_min(450_000, self.t.ps("tCKTP"));
            if high < self.need(Rule::tCKTPH, lim) {
                self.viol(Rule::tCKTPH, format!("WRCK high {high} ps < {lim} ps"));
            }
        }
        self.wsp.last_wrck_fall = Some(now);
        let sel_wir = p.select_wir.level() == Some(true);
        let upd = p.update_wr.level() == Some(true);
        if upd {
            if sel_wir {
                self.wir_update();
            } else if self.wsp.selected() {
                self.wdr_update(p);
            }
        }
        // WSO follows the LSB of the active shift stage after the falling edge
        self.wsp.wso = if sel_wir { self.wsp.wir_s & 1 == 1 } else if self.wsp.selected() { self.wsp.wdr.bits.first().copied().unwrap_or(false) } else { self.wsp.wso };
    }

    fn wir_update(&mut self) {
        let code = (self.wsp.wir_s >> 8 & 15) as u8;
        if (8..=14).contains(&code) {
            self.viol(Rule::wsp_protocol, format!("WIR channel select {code:#x} is reserved"));
        }
        if let Some(s) = self.wsp.soft_lane_ps.take() {
            let lim = self.t.ps("tSLREP");
            let el = self.now as i64 - s as i64;
            if el < self.need(Rule::tSLREP, lim) {
                self.viol(Rule::tSLREP, format!("instruction changed {el} ps after SOFT_LANE_REPAIR (tSLREP {lim} ps)"));
            }
        }
        self.wsp.wir = self.wsp.wir_s;
        let instr = self.wsp.instruction();
        let len = self.wsp.wdr_len(instr);
        // a new instruction connects its WDR (its content is undefined until captured): clear
        self.wsp.wdr = Wdr { bits: vec![false; len] };
        if instr != op::EXTEST_RX && instr != op::EXTEST_TX && self.wsp.selected() {
            self.wsp.extest_on = false;
        }
        if (instr == op::EXTEST_TX || instr == op::EXTEST_RX) && self.wsp.selected() {
            self.wsp.extest_on = true;
        }
        if instr != op::CHANNEL_ID {
            self.wsp.channel_id_on = false;
            self.tr.chan_id = false;
        }
        if !(instr == op::EXTEST_TX && self.wsp.extest_on) {
            self.tr.tx_vec = None;
        }
        // HBM_RESET without a WDR: the instruction itself holds the reset (we model the WDR form)
        if instr != op::HBM_RESET && self.wsp.hbm_reset_bit {
            self.wsp.hbm_reset_bit = false;
            self.set_hbm_reset(false);
        }
    }

    fn wdr_capture(&mut self, instr: u8, p: &PinsIn) {
        if self.lb_active() && self.lb_len(instr).is_some() {
            self.wsp.wdr = Wdr { bits: self.lb_capture(instr) };
            return;
        }
        let len = self.wsp.wdr_len(instr);
        if let Some(b) = self.capture_ext(instr, p) {
            self.wsp.wdr = Wdr { bits: b };
            return;
        }
        let v: u128 = match instr {
            op::DEVICE_ID => self.device_id(),
            op::TEMPERATURE => (self.temp_c.clamp(0, 127) as u128) & 0x7f,
            op::MODE_REGISTER_DUMP_SET => self.mr_dump_value(),
            op::MODE_REGISTER_DUMP_SET_UNUSED => self.mr.v.iter().enumerate().fold(0u128, |a, (i, m)| a | (*m as u128) << (8 * i)),
            op::SOFT_LANE_REPAIR | op::HARD_LANE_REPAIR => self.remap.regs.to_wdr(),
            op::MISR_MASK => self.wsp.misr_mask,
            _ => {
                // BYPASS: capture has no effect; other registers keep their state (MISR read-back: the preset pattern)
                return;
            }
        };
        self.wsp.wdr = Wdr::from_u128(v, len);
    }

    fn mr_dump_value(&mut self) -> u128 {
        // the last MRS must be tMOD old before the capture (Table 105 note 15)
        if let Some(m) = self.last_mrs_cyc {
            let need = self.c.tmod;
            self.gap(Rule::tMRSS, m, need, "MRS to MODE_REGISTER_DUMP_SET capture");
        }
        self.mr.v.iter().enumerate().fold(0u128, |a, (i, m)| a | (*m as u128) << (8 * i))
    }

    pub(crate) fn device_id(&self) -> u128 {
        let o = &self.cfg.org;
        let c = &self.cfg.opts;
        let gen2 = (self.cfg.variant == Variant::Hbm2) as u128;
        let addressing: u128 = if self.cfg.mode == Mode::PseudoChannel { 0b01 } else { 0b10 };
        gen2 << 81
            | (c.ecc_supported as u128) << 80
            | (o.code as u128) << 76
            | (c.manufacturer as u128 & 15) << 72
            | 10u128 << 60 // year 2021 = 10 after 2011
            | 1u128 << 52
            | (c.serial as u128 & ((1 << 34) - 1)) << 18
            | addressing << 16
            | (c.channels_available as u128) << 8
            | ((o.stack_height >= 8) as u128) << 7
    }

    fn wdr_update(&mut self, _p: &PinsIn) {
        let instr = self.wsp.instruction();
        let v = self.wsp.wdr.to_u128();
        match instr {
            op::MODE_REGISTER_DUMP_SET => {
                let mut mrs = [0u8; 16];
                for (i, m) in mrs.iter_mut().enumerate() {
                    *m = (v >> (8 * i)) as u8;
                }
                self.apply_action(Action::SetMrs(mrs));
            }
            op::SOFT_LANE_REPAIR => {
                self.wsp.soft_lane_ps = Some(self.now);
                self.apply_action(Action::SoftLane(LaneRepair::from_wdr(v)));
            }
            op::HARD_LANE_REPAIR => self.apply_action(Action::HardLane(LaneRepair::from_wdr(v))),
            op::MISR_MASK => self.wsp.misr_mask = v & (u128::MAX >> (128 - 72)),
            op::AWORD_MISR_CONFIG => {
                self.wsp.aword_cfg = v as u8;
                if self.lb_active() {
                    let bits = self.wsp.wdr.bits.clone();
                    self.lb_update(instr, &bits);
                }
            }
            op::DWORD_MISR if self.lb_active() => {
                let bits = self.wsp.wdr.bits.clone();
                self.lb_update(instr, &bits);
            }
            op::CHANNEL_ID => {
                self.wsp.channel_id_on = v & 1 == 1;
                self.update_ext(instr);
            }
            op::EXTEST_TX | op::INTEST_RX | op::MBIST | op::SOFT_REPAIR | op::HARD_REPAIR => self.update_ext(instr),
            op::HBM_RESET => {
                let bit = v & 1 == 1;
                self.wsp.hbm_reset_bit = bit;
                self.apply_action(Action::HbmReset(bit));
            }
            _ => {}
        }
    }

    pub(crate) fn apply_action(&mut self, a: Action) {
        match a {
            Action::SetMrs(mrs) => {
                let n = self.cyc;
                for (i, m) in mrs.iter().enumerate() {
                    // MR8 (DA28 lockout) cannot be set or cleared through the instruction (Table 19 note 1)
                    if i == 8 {
                        continue;
                    }
                    if self.mr.v[i] != *m {
                        self.apply_mr(i, *m, n);
                    }
                }
                // commands are allowed tUPDMRS after the update
                let t = self.t.ps("tUPDMRS");
                let ck = crate::timing::nck_ru(t, self.t.tck) as u64;
                self.gate_upd = n + ck;
            }
            Action::SoftLane(r) => self.remap = crate::remap::Remap::new(r),
            Action::HardLane(r) => self.lane_hard = r,
            Action::HbmReset(on) => self.set_hbm_reset(on),
        }
    }
}
