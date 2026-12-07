// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TS5111 thermal sensor (JESD302-1A, TS511X grade A): MR0 / MR1 identification, MR7 HID, the temperature registers MR49 / MR50 and the
//! limit / status registers of the sensor register map (the same format as the SPD5118 hub's sensor), the SA-pin dependent address
//! (LID 0010 / 0110) and the tSense_SA power-up window.

use crate::mutation::limu;
use crate::rules;
use crate::sb::{SbDev, ccc};
use periph::Ps;

rules! { TsRule;
    O1 => ("TS5111-O1", "MR0 = 0x51 (temperature sensor without serial number), MR1 = 0x11 (grade A)", "JESD302-1A Tables 71, 72"),
    O2 => ("TS5111-O2", "the 7-bit address is LID 0010 (SA low) or 0110 (SA high) merged with HID = MR7[3:1] (default 111); a write of MR7 moves the address", "JESD302-1A 6.1 Table 2, Table 76 (MR7)"),
    O3 => ("TS5111-O3", "MR49 / MR50 hold the temperature in the sign / 128..0.25 degree format", "JESD302-1A Tables 91, 92 (format of JESD300-5B Table 103)"),
    O4 => ("TS5111-O4", "the device does not answer before tSense_SA (5 ms) after the supply is valid", "JESD302-1A 6.1, timing table (tSense_SA 5 ms: time to sense SA); using it as the answer gate is defined here"),
    O5 => ("TS5111-O5", "MR51 flags the high / low / critical high / critical low limits (MR28~MR35) and MR19 clears them; a write to a read-only register is ignored", "JESD302-1A Tables 82~89, 93, 78"),
}

pub const TSENSE_SA_PS: Ps = 5_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsFault {
    BadId,
    BadLid,
    TsSign,
    NoGate,
    NoClear,
}

impl TsFault {
    pub const ALL: [(TsFault, &'static str, TsRule); 5] = [
        (TsFault::BadId, "bad_id", TsRule::O1),
        (TsFault::BadLid, "bad_lid", TsRule::O2),
        (TsFault::TsSign, "ts_sign", TsRule::O3),
        (TsFault::NoGate, "no_gate", TsRule::O4),
        (TsFault::NoClear, "no_clear", TsRule::O5),
    ];
    pub fn by_name(n: &str) -> Option<TsFault> {
        TsFault::ALL.iter().find(|f| f.1 == n).map(|f| f.0)
    }
}

pub struct Ts5111 {
    /// SA pin high (LID 0110) or low (LID 0010)
    pub sa_high: bool,
    mr: [u8; 128],
    pub temp_q: i16,
    flags: u8,
    pub powered_at: Ps,
    pub fault: Option<TsFault>,
    ptr: usize,
    got_ptr: bool,
    i3c: bool,
    stim_prev: Option<u64>,
}

impl Ts5111 {
    pub fn new(sa_high: bool) -> Ts5111 {
        let mut mr = [0u8; 128];
        mr[0] = 0x51;
        mr[1] = 0x11;
        mr[7] = 0x0E; // HID = 111 in MR7[3:1]
        // power-on limits (defined here): high / critical high +125 C, low / critical low -40 C
        for (a, v) in [(0x1C, [0xD0, 0x07]), (0x1E, [0x80, 0x1D]), (0x20, [0xD0, 0x07]), (0x22, [0x80, 0x1D])] {
            mr[a] = v[0];
            mr[a + 1] = v[1];
        }
        Ts5111 { sa_high, mr, temp_q: 100, flags: 0, powered_at: 0, fault: None, ptr: 0, got_ptr: false, i3c: false, stim_prev: None }
    }

    fn lim(&self, a: usize) -> i16 {
        let raw = (u16::from(self.mr[a + 1] & 0x1f) << 8) | u16::from(self.mr[a]);
        let q = ((raw >> 2) & 0x3f) | ((raw >> 8) << 6);
        ((q << 5) as i16) >> 5
    }

    fn eval_flags(&self) -> u8 {
        let t = ((self.temp_q & 0x7ff) << 5) >> 5;
        let mut s = 0;
        if t >= self.lim(0x1c) {
            s |= 1;
        }
        if t < self.lim(0x1e) {
            s |= 2;
        }
        if t >= self.lim(0x20) {
            s |= 4;
        }
        if t < self.lim(0x22) {
            s |= 8;
        }
        s
    }

    fn reg(&self, a: usize) -> u8 {
        let v = self.temp_q & 0x7ff;
        match a {
            0x01 if self.fault == Some(TsFault::BadId) => 0x10,
            0x31 => ((v & 0x3f) << 2) as u8,
            0x32 => {
                let hi = ((v >> 6) & 0x1f) as u8;
                if self.fault == Some(TsFault::TsSign) { hi & 0x0f } else { hi }
            }
            0x33 => self.flags,
            0x13 => 0,
            _ => self.mr[a & 0x7f],
        }
    }

    pub fn hid(&self) -> u8 {
        (self.mr[7] >> 1) & 7
    }
}

impl SbDev for Ts5111 {
    fn name(&self) -> &'static str {
        "TS5111"
    }
    fn addr7(&self) -> Option<u8> {
        let lid = if self.sa_high { 0b0110 } else { 0b0010 };
        let lid = if self.fault == Some(TsFault::BadLid) { lid ^ 0b0100 } else { lid };
        Some((lid << 3) | self.hid())
    }
    fn select(&mut self, t: Ps, read: bool) -> bool {
        if t < self.powered_at + limu("ts_tsense", TSENSE_SA_PS) && self.fault != Some(TsFault::NoGate) {
            return false;
        }
        if !read {
            self.got_ptr = false;
        }
        true
    }
    fn wr(&mut self, _t: Ps, b: u8) -> bool {
        if !self.got_ptr {
            self.ptr = usize::from(b & 0x7f);
            self.got_ptr = true;
            return true;
        }
        let a = self.ptr;
        match a {
            0x07 => self.mr[7] = b & 0x0e,
            0x13 => {
                if self.fault != Some(TsFault::NoClear) {
                    self.flags &= !(b & 0x0f);
                }
            }
            0x1a | 0x1c..=0x23 => {
                self.mr[a] = b;
            }
            _ => {} // read-only / reserved: ignored
        }
        self.ptr = (self.ptr + 1) & 0x7f;
        true
    }
    fn rd(&mut self, _t: Ps) -> u8 {
        let v = self.reg(self.ptr);
        self.ptr = (self.ptr + 1) & 0x7f;
        v
    }
    fn stop(&mut self, _t: Ps) {}
    fn ccc(&mut self, _t: Ps, code: u8, payload: &[u8]) -> Vec<u8> {
        match code {
            ccc::SETHID => {
                if let Some(&b) = payload.first() {
                    self.mr[7] = (b & 7) << 1;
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
    fn stim(&mut self, _t: Ps, v: u64) {
        if self.stim_prev != Some(v) && (self.stim_prev.is_some() || v != 0) {
            let q = ((v as i16) << 5) >> 5;
            self.set_temp_c(f64::from(q) / 4.0);
        }
        self.stim_prev = Some(v);
    }
    fn set_temp_c(&mut self, c: f64) {
        self.temp_q = (c * 4.0).round() as i16;
        self.flags |= self.eval_flags();
    }
}
