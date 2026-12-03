// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SPD5118 SPD hub with temperature sensor (JESD300-5B): the 1024-byte NVM in 16 write-protectable blocks, the volatile register file
//! (MR0..MR52), I2C legacy addressing (MR11), the hub address (HID) and the I2C / I3C Basic mode switch by CCC.
//!
//! The register addresses and bit meanings are from JESD300-5B.01 Table 102~134. "Defined here": the I3C Basic packet layout equals the
//! I2C one, the NVM page size for a write is 16 bytes, and the write recovery time is the MR6 value (5 ms).

use crate::mutation::limu;
use crate::rules;
use crate::sb::{SbDev, ccc};
use periph::Ps;

rules! { HubRule;
    O1 => ("SPD5118-O1", "a data byte written to a write-protected NVM block is NACKed, the block keeps its contents and MR52[6] is set", "JESD300-5B Table 113, 134 (MR12 / MR13 / MR52[6]); JESD400-5D 7 (blocks 0~8 are protected after programming)"),
    O2 => ("SPD5118-O2", "a write-protect bit once set (MR12 / MR13) cannot be cleared by the host; the attempt sets MR52[5]", "JESD300-5B Table 113 note 1, Table 134 (MR52[5])"),
    O3 => ("SPD5118-O3", "MR0 / MR1 identify the device (0x51 / 0x18 with temperature sensor), MR5 = 0x03 (hub + sensor), MR6 = write recovery time", "JESD300-5B Tables 105, 106, 110, 111 (MR6 = 0x52, 5 ms, encodes Table 111 and is defined here)"),
    O4 => ("SPD5118-O4", "I2C legacy addressing: MemReg bit 7 selects NVM / registers, MR11[3] = 0 uses MR11[2:0] as the 128-byte page, MR11[3] = 1 takes the block from a second address byte", "JESD300-5B 2.6.8 Tables 6~9, Table 112 (MR11)"),
    O5 => ("SPD5118-O5", "the temperature registers MR49 / MR50 hold the sensed temperature in the sign / 128..0.25 format of Table 103", "JESD300-5B 3.2.2 Tables 103, 104, 131, 132"),
    O6 => ("SPD5118-O6", "MR51 flags the limits MR28~MR35 (high, low, critical high, critical low); MR19 clears them", "JESD300-5B Tables 118, 122~129, 133"),
    O7 => ("SPD5118-O7", "SETAASA (broadcast 0x29) switches the device to I3C Basic mode (MR18[5] = 1), RSTDAA (0x06) back to I2C mode", "JESD300-5B Table 56, 2.6.3; JESD403-1C 3.5.2.3, 3.5.2.4"),
    O8 => ("SPD5118-O8", "SETHID updates the HID field of the hub address (1010 HID[2:0])", "JESD300-5B Table 2, Table 56 (SETHID); JESD403-1C 3.5.2.7"),
    O9 => ("SPD5118-O9", "an NVM byte written outside protection reads back unchanged after the write cycle; a write to the page boundary wraps inside the 16-byte block", "JESD300-5B 2.8.1 (NVM write and read)"),
    O10 => ("SPD5118-O10", "a byte whose I3C T (parity) bit is wrong is ignored and MR52[0] is set; with MR18[6] = 1 parity is not checked", "JESD403-1C 3.6.1; JESD300-5B Tables 117, 134"),
    O11 => ("SPD5118-O11", "an access while a write cycle runs (write recovery time not over) is NACKed and sets MR52[7]", "JESD300-5B Table 111, Table 134 (MR52[7]), Table 130 (MR48[3])"),
    O12 => ("SPD5118-O12", "GETSTATUS / DEVCAP return the status / capability bytes defined for the hub", "JESD403-1C 3.5.2.5, 3.5.2.6, JESD300-5B Table 56 (CCC codes 0x90 / 0xE0); the returned bytes are defined here"),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubFault {
    /// O1: protected blocks accept writes
    NoWp,
    /// O2: protect bits can be cleared
    WpClearable,
    /// O3: MR1 returns the wrong device type
    BadId,
    /// O4: MR11 page ignored
    PageIgnored,
    /// O5: the sign bit of the temperature is lost
    TsSign,
    /// O6: the high-limit status never sets
    NoHighFlag,
    /// O7: SETAASA ignored
    NoSetaasa,
    /// O8: SETHID ignored
    NoSethid,
    /// O9: NVM reads flip bit 0
    NvmFlip,
    /// O10: parity errors accepted
    NoParity,
    /// O11: no busy NACK
    NoBusy,
    /// O12: DEVCAP returns zero
    BadDevcap,
}

impl HubFault {
    pub const ALL: [(HubFault, &'static str, HubRule); 12] = [
        (HubFault::NoWp, "no_wp", HubRule::O1),
        (HubFault::WpClearable, "wp_clearable", HubRule::O2),
        (HubFault::BadId, "bad_id", HubRule::O3),
        (HubFault::PageIgnored, "page_ignored", HubRule::O4),
        (HubFault::TsSign, "ts_sign", HubRule::O5),
        (HubFault::NoHighFlag, "no_high_flag", HubRule::O6),
        (HubFault::NoSetaasa, "no_setaasa", HubRule::O7),
        (HubFault::NoSethid, "no_sethid", HubRule::O8),
        (HubFault::NvmFlip, "nvm_flip", HubRule::O9),
        (HubFault::NoParity, "no_parity", HubRule::O10),
        (HubFault::NoBusy, "no_busy", HubRule::O11),
        (HubFault::BadDevcap, "bad_devcap", HubRule::O12),
    ];
    pub fn by_name(n: &str) -> Option<HubFault> {
        HubFault::ALL.iter().find(|f| f.1 == n).map(|f| f.0)
    }
}

/// Write recovery time (ps): MR6 = 0x52 = 5 ms.
pub const TWC_PS: Ps = 5_000_000_000;
pub const NVM_LEN: usize = 1024;
const WRITE_PAGE: usize = 16;

pub struct Hub {
    pub hid: u8,
    pub mem: Vec<u8>,
    /// write-protect bits, bit i = block i (MR12 low, MR13 high)
    pub wp: u16,
    mr: [u8; 128],
    /// sensed temperature in 0.25 degree units (11-bit signed)
    pub temp_q: i16,
    flags: u8,
    pub fault: Option<HubFault>,
    i3c: bool,
    ibi_en: bool,
    /// address state of the current write
    state: Ws,
    ptr_reg: bool,
    ptr: usize,
    busy_until: Ps,
    pend: Vec<(usize, u8)>,
    pub nacked_busy: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ws {
    Idle,
    /// waiting for the first (MemReg / block / address) byte
    First,
    /// waiting for the second address byte (MR11[3] = 1)
    Second(bool, usize),
    Data,
}

impl Hub {
    pub fn new(hid: u8) -> Hub {
        let mut mr = [0u8; 128];
        mr[0] = 0x51;
        mr[1] = 0x18;
        mr[2] = 0x00;
        mr[5] = 0x03;
        mr[6] = 0x52;
        // power-on limits (defined here): high / critical high +125 C, low / critical low -40 C
        for (a, v) in [(0x1C, [0xD0, 0x07]), (0x1E, [0x80, 0x1D]), (0x20, [0xD0, 0x07]), (0x22, [0x80, 0x1D])] {
            mr[a] = v[0];
            mr[a + 1] = v[1];
        }
        Hub { hid: hid & 7, mem: vec![0; NVM_LEN], wp: 0, mr, temp_q: 25 * 4, flags: 0, fault: None, i3c: false, ibi_en: false, state: Ws::Idle, ptr_reg: true, ptr: 0, busy_until: 0, pend: Vec::new(), nacked_busy: 0 }
    }

    pub fn with_nvm(mut self, img: &[u8]) -> Hub {
        self.mem[..img.len().min(NVM_LEN)].copy_from_slice(&img[..img.len().min(NVM_LEN)]);
        self
    }

    pub fn set_temp_c(&mut self, c: f64) {
        self.set_temp_q((c * 4.0).round() as i16);
    }

    pub fn set_temp_q(&mut self, q: i16) {
        self.temp_q = q;
        self.flags |= self.eval_flags();
    }

    /// Register file read (the temperature registers and status are computed).
    pub fn reg(&self, a: usize) -> u8 {
        let v = self.temp_q & 0x7ff;
        match a {
            0x01 if self.fault == Some(HubFault::BadId) => 0x10,
            0x0C => (self.wp & 0xff) as u8,
            0x0D => (self.wp >> 8) as u8,
            0x12 => (self.mr[0x12] & !0x20) | (u8::from(self.i3c) << 5),
            0x13 | 0x14 => 0,
            0x31 => (((v & 0x3f) << 2) as u8) & 0xfc,
            0x32 => {
                let hi = ((v >> 6) & 0x1f) as u8;
                if self.fault == Some(HubFault::TsSign) { hi & 0x0f } else { hi }
            }
            0x33 => self.flags,
            _ => self.mr[a & 0x7f],
        }
    }

    fn lim(&self, a: usize) -> i16 {
        let raw = (u16::from(self.mr[a + 1] & 0x1f) << 8) | u16::from(self.mr[a]);
        // 11-bit field: low byte [7:2] -> bits 5:0, high byte [4:0] -> bits 10:6
        let q = ((raw >> 2) & 0x3f) | ((raw >> 8) << 6);
        ((q << 5) as i16) >> 5
    }

    fn eval_flags(&self) -> u8 {
        if self.mr[0x1a] & 1 == 1 {
            return 0;
        }
        let t = ((self.temp_q & 0x7ff) << 5) >> 5;
        let mut s = 0u8;
        if t >= self.lim(0x1c) && self.fault != Some(HubFault::NoHighFlag) {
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

    fn nvm_addr(&self, mem_reg: bool, blk0: bool, a: usize, blk_hi: Option<usize>) -> usize {
        let _ = mem_reg;
        match blk_hi {
            Some(h) => (((h << 1) | usize::from(blk0)) & 0xf) * 64 + a,
            None => {
                let page = if self.fault == Some(HubFault::PageIgnored) { 0 } else { usize::from(self.mr[0x0b] & 7) };
                page * 128 + usize::from(blk0) * 64 + a
            }
        }
    }

    fn write_reg(&mut self, a: usize, b: u8) {
        match a {
            0x0B => self.mr[0x0b] = b & 0x0f,
            0x0C | 0x0D => {
                let sh = if a == 0x0C { 0 } else { 8 };
                let old = self.wp;
                let new_bits = u16::from(b) << sh;
                let mask = 0xffu16 << sh;
                let merged = if self.fault == Some(HubFault::WpClearable) { (old & !mask) | new_bits } else { old | new_bits };
                if (old & mask) & !new_bits != 0 {
                    self.mr[0x34] |= 0x20;
                }
                self.wp = merged;
            }
            0x12 => self.mr[0x12] = (self.mr[0x12] & 0x20) | (b & 0xde),
            0x13 => self.flags &= !(b & 0x0f),
            0x14 => self.mr[0x34] &= !(b & 0xc0),
            0x1A => self.mr[0x1a] = b & 1,
            0x1C..=0x23 => {
                self.mr[a] = b;
                self.flags |= self.eval_flags();
            }
            _ => {}
        }
    }

    fn blk_of(a: usize) -> u16 {
        1 << (a / 64)
    }

    /// Release the held status mask once the temperature condition ends (clears latch); the model recomputes flags live.
    fn flush_write(&mut self, t: Ps) {
        if self.pend.is_empty() {
            return;
        }
        for (a, b) in std::mem::take(&mut self.pend) {
            self.mem[a % NVM_LEN] = b;
        }
        self.busy_until = t + limu("hub_twc", TWC_PS);
    }
}

impl SbDev for Hub {
    fn name(&self) -> &'static str {
        "SPD5118"
    }
    fn addr7(&self) -> Option<u8> {
        Some(0x50 | self.hid)
    }
    fn select(&mut self, t: Ps, read: bool) -> bool {
        if t < self.busy_until && self.fault != Some(HubFault::NoBusy) {
            self.mr[0x34] |= 0x80;
            self.nacked_busy += 1;
            return false;
        }
        if read {
            self.state = Ws::Idle;
        } else {
            self.state = Ws::First;
        }
        true
    }
    fn wr(&mut self, t: Ps, b: u8) -> bool {
        match self.state {
            Ws::First => {
                let mem = b & 0x80 != 0;
                let blk0 = b & 0x40 != 0;
                let a = usize::from(b & 0x3f);
                if self.mr[0x0b] & 8 != 0 {
                    self.state = Ws::Second(mem, usize::from(blk0) * 64 + a);
                    self.ptr_reg = !mem;
                    self.ptr = a; // provisional
                    self.mr[0x7e] = u8::from(blk0);
                } else {
                    self.ptr_reg = !mem;
                    self.ptr = if mem { self.nvm_addr(true, blk0, a, None) } else { usize::from(blk0) * 64 + a };
                    self.state = Ws::Data;
                }
                true
            }
            Ws::Second(mem, base) => {
                let hi = usize::from(b & 0x0f);
                let blk0 = base >= 64 && (base / 64) & 1 == 1;
                let a = base % 64;
                self.ptr = if mem { self.nvm_addr(true, blk0, a, Some(hi)) } else { base };
                self.state = Ws::Data;
                true
            }
            Ws::Data => {
                if self.ptr_reg {
                    let a = self.ptr & 0x7f;
                    self.write_reg(a, b);
                    self.ptr = (self.ptr + 1) & 0x7f;
                    true
                } else {
                    let a = self.ptr % NVM_LEN;
                    if self.wp & Hub::blk_of(a) != 0 && self.fault != Some(HubFault::NoWp) {
                        self.mr[0x34] |= 0x40;
                        return false;
                    }
                    self.pend.push((a, b));
                    // wrap inside the 16-byte block
                    self.ptr = (a & !(WRITE_PAGE - 1)) | ((a + 1) & (WRITE_PAGE - 1));
                    let _ = t;
                    true
                }
            }
            Ws::Idle => false,
        }
    }
    fn rd(&mut self, _t: Ps) -> u8 {
        if self.ptr_reg {
            let v = self.reg(self.ptr & 0x7f);
            self.ptr = (self.ptr + 1) & 0x7f;
            v
        } else {
            let mut v = self.mem[self.ptr % NVM_LEN];
            if self.fault == Some(HubFault::NvmFlip) {
                v ^= 1;
            }
            self.ptr = (self.ptr + 1) % NVM_LEN;
            v
        }
    }
    fn stop(&mut self, t: Ps) {
        self.flush_write(t);
        self.state = Ws::Idle;
    }
    fn ccc(&mut self, _t: Ps, code: u8, payload: &[u8]) -> Vec<u8> {
        match code {
            ccc::SETAASA => {
                if self.fault != Some(HubFault::NoSetaasa) {
                    self.i3c = true;
                }
                vec![]
            }
            ccc::RSTDAA => {
                self.i3c = false;
                self.ibi_en = false;
                self.mr[0x12] &= 0x1f;
                vec![]
            }
            ccc::ENEC_B | ccc::ENEC_D => {
                self.ibi_en = payload.first().is_some_and(|b| b & 1 == 1);
                vec![]
            }
            ccc::DISEC_B | ccc::DISEC_D => {
                if payload.first().is_some_and(|b| b & 1 == 1) {
                    self.ibi_en = false;
                }
                vec![]
            }
            ccc::SETHID => {
                if self.fault != Some(HubFault::NoSethid)
                    && let Some(&b) = payload.first()
                {
                    self.hid = b & 7;
                }
                vec![]
            }
            ccc::GETSTATUS => vec![0x00, u8::from(self.mr[0x34] != 0) << 1],
            ccc::DEVCAP => {
                if self.fault == Some(HubFault::BadDevcap) {
                    vec![0, 0]
                } else {
                    // byte 0: hub + temperature sensor capability (MR5), byte 1: I3C Basic supported
                    vec![self.mr[5], 0x01]
                }
            }
            _ => vec![],
        }
    }
    fn parity_error(&mut self, _t: Ps) -> bool {
        if self.mr[0x12] & 0x40 != 0 || self.fault == Some(HubFault::NoParity) {
            return false;
        }
        self.mr[0x34] |= 0x01;
        true
    }
    fn set_temp_c(&mut self, c: f64) {
        Hub::set_temp_c(self, c);
    }
    fn i3c(&self) -> bool {
        self.i3c
    }
    fn pec_en(&self) -> Option<bool> {
        Some(self.mr[0x12] & 0x80 != 0)
    }
    fn devctrl(&mut self, pec: bool, par_dis: bool) {
        self.mr[0x12] = (self.mr[0x12] & 0x3f) | (u8::from(pec) << 7) | (u8::from(par_dis) << 6);
    }
    fn pec_read_len(&self) -> usize {
        if self.mr[0x12] & 2 != 0 { 4 } else { 2 }
    }
    fn bus_reset(&mut self, _t: Ps) {
        // JESD300-5B: the device returns to I2C mode; MR18[7:5] reset to 000; the error status is cleared
        self.i3c = false;
        self.ibi_en = false;
        self.mr[0x12] &= 0x1f;
        self.mr[0x34] &= 0xc0;
    }
    fn ibi_payload(&self, _t: Ps) -> Option<Vec<u8>> {
        if self.ibi_en && self.flags != 0 { Some(vec![self.reg(0x33)]) } else { None }
    }
}

impl Hub {
    /// MR52 bit 0 is the parity status: used by the scoreboard to see the ignored byte.
    pub fn error_status(&self) -> u8 {
        self.mr[0x34]
    }
    /// I3C mode accepts T-bit parity-bad bytes only when parity checking is disabled (MR18[6]).
    pub fn parity_disabled(&self) -> bool {
        self.mr[0x12] & 0x40 != 0
    }
}
