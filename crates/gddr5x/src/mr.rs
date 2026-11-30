// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0..MR8, MR11, MR15 (JESD232A.01 clause 6; docs/ref/gddr5x/mode_registers.toml): storage and field decode.

use crate::config::Options;

/// The mode register file. Op-code bits are A0..A11 (bit i of the value = Ai).
#[derive(Clone, Debug)]
pub struct ModeRegisters {
    pub reg: [u16; 16],
    /// Registers programmed since reset (the standard defines no default except ABI_n, ADD/CMD termination, EDC hold pattern).
    pub written: [bool; 16],
}

impl Default for ModeRegisters {
    fn default() -> Self {
        let mut m = ModeRegisters { reg: [0; 16], written: [false; 16] };
        m.reset();
        m
    }
}

fn bits(v: u16, hi: u32, lo: u32) -> u32 {
    ((v as u32) >> lo) & ((1u32 << (hi - lo + 1)) - 1)
}

impl ModeRegisters {
    /// Reset state (clause 6.2 MR1: A0-A1, A4-A6, A10 are initialized with 0; clause 6.5 MR4: A0-A3 with 1111).
    pub fn reset(&mut self) {
        self.reg = [0; 16];
        self.written = [false; 16];
        self.reg[4] = 0x0F;
        // MR15: both MRE bits enabled (0), ADT off.
    }
    pub fn bit(&self, mr: usize, a: u32) -> bool {
        (self.reg[mr] >> a) & 1 == 1
    }
    // ---- MR0
    /// Write latency WLmrs (A2..A0); 0 is RFU.
    pub fn wlmrs(&self) -> u32 {
        bits(self.reg[0], 2, 0)
    }
    /// CAS latency CLmrs: 5 + {MR8 A0, MR0 A6..A3} (clause 6.1: 5..20, with CLEHF 5..36).
    pub fn clmrs(&self) -> u32 {
        5 + bits(self.reg[0], 6, 3) + 16 * self.bit(8, 0) as u32
    }
    /// Write recovery WR: 4 + {MR8 A1, MR0 A11..A8} (4..19, with WREHF 4..35).
    pub fn wr(&self) -> u32 {
        4 + bits(self.reg[0], 11, 8) + 16 * self.bit(8, 1) as u32
    }
    pub fn test_mode(&self) -> bool {
        self.bit(0, 7)
    }
    // ---- MR1
    pub fn drv_auto(&self) -> bool {
        bits(self.reg[1], 1, 0) == 0
    }
    /// Data termination in ohms (clause 6.2): A3:A2 = 00 disabled, 01 ZQ/2 = 60, 10 ZQ = 120, 11 RFU.
    pub fn data_term(&self) -> u16 {
        [0, 60, 120, 0][bits(self.reg[1], 3, 2) as usize]
    }
    /// ADD/CMD termination (A5:A4): 00 = from CKE_n at RESET_n (given), 01 ZQ/2, 10 ZQ, 11 disabled.
    pub fn cmd_term(&self, from_cke: u16) -> u16 {
        match bits(self.reg[1], 5, 4) {
            0 => from_cke,
            1 => 60,
            2 => 120,
            _ => 0,
        }
    }
    pub fn pll_on(&self) -> bool {
        self.bit(1, 7)
    }
    pub fn rdbi(&self) -> bool {
        !self.bit(1, 8)
    }
    pub fn wdbi(&self) -> bool {
        !self.bit(1, 9)
    }
    pub fn abi(&self) -> bool {
        !self.bit(1, 10)
    }
    pub fn pll_reset(&self) -> bool {
        self.bit(1, 11)
    }
    // ---- MR3
    pub fn bank_groups(&self) -> bool {
        self.bit(3, 11)
    }
    /// tCCDL in clocks when bank groups are enabled (A10: 0 -> 4, 1 -> 3).
    pub fn tccdl_is_3(&self) -> bool {
        self.bit(3, 10)
    }
    pub fn wck01_inv(&self) -> bool {
        self.bit(3, 2)
    }
    pub fn wck23_inv(&self) -> bool {
        self.bit(3, 3)
    }
    pub fn wck2ck_training(&self) -> bool {
        self.bit(3, 4)
    }
    pub fn rdqs(&self) -> bool {
        self.bit(3, 5)
    }
    /// DRAM info field (A7:A6): 0 off, 1 vendor ID, 2 temperature readout, 3 vendor specific.
    pub fn info(&self) -> u32 {
        bits(self.reg[3], 7, 6)
    }
    pub fn wck_term(&self) -> u16 {
        [0, 60, 120, 0][bits(self.reg[3], 9, 8) as usize]
    }
    // ---- MR4
    pub fn edc_hold(&self) -> u32 {
        bits(self.reg[4], 3, 0)
    }
    /// CRC write latency (A6:A4): 7..14.
    pub fn crcwl(&self) -> u32 {
        7 + bits(self.reg[4], 6, 4)
    }
    /// CRC read latency (A8:A7): 00 = vendor (0 or 4), 01 = 1, 10 = 2, 11 = 3.
    pub fn crcrl(&self, o: &Options) -> u32 {
        match bits(self.reg[4], 8, 7) {
            0 => o.crcrl_00,
            n => n,
        }
    }
    pub fn rdcrc(&self) -> bool {
        !self.bit(4, 9)
    }
    pub fn wrcrc(&self) -> bool {
        !self.bit(4, 10)
    }
    pub fn edc13inv(&self) -> bool {
        self.bit(4, 11)
    }
    // ---- MR5
    pub fn lp1(&self) -> bool {
        self.bit(5, 0)
    }
    pub fn lp2(&self) -> bool {
        self.bit(5, 1)
    }
    pub fn lp3(&self) -> bool {
        self.bit(5, 2)
    }
    pub fn ras_clocks(&self) -> u32 {
        bits(self.reg[5], 11, 6)
    }
    // ---- MR6
    /// WCK2CK alignment point: false = at the phase detector, true = at the pins.
    pub fn wck_pin(&self) -> bool {
        self.bit(6, 0)
    }
    // ---- MR7
    pub fn dq_preamble(&self) -> bool {
        self.bit(7, 5)
    }
    pub fn temp_sensor(&self) -> bool {
        self.bit(7, 6)
    }
    pub fn autosync(&self) -> bool {
        self.bit(7, 4)
    }
    pub fn fast_lock(&self) -> bool {
        self.bit(7, 1)
    }
    // ---- MR8
    pub fn edc_hiz(&self) -> bool {
        self.bit(8, 2)
    }
    /// MR8 A3: hibernate self refresh with the next SELF REFRESH ENTRY (self clearing, clause 7.12.1).
    pub fn hibernate(&self) -> bool {
        self.bit(8, 3)
    }
    /// MR8 A9: operating mode, 0 = DDR (BL8), 1 = QDR (BL16) (clause 3.3).
    pub fn qdr(&self) -> bool {
        self.bit(8, 9)
    }
    /// MR8 A8: address compatibility mode (column address A[5:0] used as CAL and CAU, clause 3.4.1).
    pub fn addr_compat(&self) -> bool {
        self.bit(8, 8)
    }
    // ---- MR11
    /// PASR 2-bank mask (A7:A0) and row segment mask (A11:A8).
    pub fn pasr_banks(&self) -> u32 {
        bits(self.reg[11], 7, 0)
    }
    pub fn pasr_segments(&self) -> u32 {
        bits(self.reg[11], 11, 8)
    }
    // ---- MR15
    pub fn adt(&self) -> bool {
        self.bit(15, 10)
    }
    /// MR0-MR14 write enable for this device (MR15 A8 for MF = 0, A9 for MF = 1; 1 = disabled).
    pub fn mre(&self, mf: bool) -> bool {
        !self.bit(15, if mf { 9 } else { 8 })
    }
}

/// Reserved / out-of-range op-code check of a MODE REGISTER SET (clause 6: reserved states should not be used, RFU bits must be 0).
/// Returns a description of the first problem.
pub fn check_opcode(mr: usize, op: u16, o: &Options) -> Option<String> {
    let m = |hi: u32, lo: u32| bits(op, hi, lo);
    match mr {
        0 => {
            let wl = m(2, 0);
            if wl < o.wl_range.0 || wl > o.wl_range.1 {
                return Some(format!("MR0 WLmrs {wl} outside the supported range {:?}", o.wl_range));
            }
            let cl = 5 + m(6, 3);
            if cl < o.cl_range.0 {
                return Some(format!("MR0 CLmrs {cl} below the supported range"));
            }
            None
        }
        1 if m(3, 2) == 3 => Some("MR1 data termination 11 is RFU".into()),
        3 if m(9, 8) == 3 => Some("MR3 WCK termination 11 is RFU".into()),
        8 if op >> 4 != 0 => Some("MR8 RFU bits A11..A4 must be 0".into()),
        _ => None,
    }
}
