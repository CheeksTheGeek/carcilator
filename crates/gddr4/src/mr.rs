// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers (3.11.5.8 s4.1-4.4, Figures 3-6): decode of the MR / EMR / EMR2 / EMR3 op-codes and the encode helpers used by controllers
//! and tests. The field table is generated from docs/ref/gddr4/mode_registers.toml; the decoders below are checked against it by the KATs.

use crate::spec::mr_field;

/// Register selected by BA2:BA0 of an MRS (Table 5 note 2, Figures 3-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    Mr,
    Emr,
    Emr2,
    Emr3,
}

impl Reg {
    pub fn from_ba(ba: u8) -> Option<Reg> {
        match ba & 7 {
            0 => Some(Reg::Mr),
            1 => Some(Reg::Emr),
            2 => Some(Reg::Emr2),
            3 => Some(Reg::Emr3),
            _ => None,
        }
    }
    pub fn ba(self) -> u8 {
        self as u8
    }
    pub fn name(self) -> &'static str {
        ["MR", "EMR", "EMR2", "EMR3"][self as usize]
    }
}

/// WR field (A2:A0) -> clocks (Figure 3).
pub const WR_CODES: [u32; 8] = [16, 18, 20, 6, 8, 10, 12, 14];
/// CL field (A6:A3) -> clocks (Figure 3).
pub const CL_CODES: [u32; 16] = [16, 17, 18, 19, 20, 21, 22, 7, 8, 9, 10, 11, 12, 13, 14, 15];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeRegisters {
    pub mr: u16,
    pub emr: u16,
    pub emr2: u16,
    pub emr3: u16,
}

fn bits(v: u16, lo: u32, hi: u32) -> u16 {
    (v >> lo) & ((1 << (hi - lo + 1)) - 1)
}

impl ModeRegisters {
    pub fn get(&self, r: Reg) -> u16 {
        match r {
            Reg::Mr => self.mr,
            Reg::Emr => self.emr,
            Reg::Emr2 => self.emr2,
            Reg::Emr3 => self.emr3,
        }
    }
    pub fn set(&mut self, r: Reg, v: u16) {
        match r {
            Reg::Mr => self.mr = v,
            Reg::Emr => self.emr = v,
            Reg::Emr2 => self.emr2 = v,
            Reg::Emr3 => self.emr3 = v,
        }
    }
    // ---- MR
    pub fn wr_code(&self) -> u16 {
        bits(self.mr, 0, 2)
    }
    /// Programmed write recovery, clocks.
    pub fn wr(&self) -> u32 {
        WR_CODES[self.wr_code() as usize]
    }
    pub fn cl_code(&self) -> u16 {
        bits(self.mr, 3, 6)
    }
    /// CAS latency, clocks.
    pub fn cl(&self) -> u32 {
        CL_CODES[self.cl_code() as usize]
    }
    pub fn test_mode(&self) -> bool {
        self.mr >> 7 & 1 == 1
    }
    pub fn dll_reset(&self) -> bool {
        self.mr >> 8 & 1 == 1
    }
    pub fn wl_code(&self) -> u16 {
        bits(self.mr, 9, 11)
    }
    /// Write latency 1..7, None for the reserved code 000.
    pub fn wl(&self) -> Option<u32> {
        match self.wl_code() {
            0 => None,
            w => Some(w as u32),
        }
    }
    // ---- EMR
    pub fn driver(&self) -> u16 {
        bits(self.emr, 0, 1)
    }
    pub fn dq_term(&self) -> u16 {
        bits(self.emr, 2, 3)
    }
    pub fn preamble_code(&self) -> u16 {
        bits(self.emr, 4, 6)
    }
    /// Read and write preamble, clocks (1-5), None for the RFU codes.
    pub fn preamble(&self) -> Option<u32> {
        match self.preamble_code() {
            c @ 0..=4 => Some(c as u32 + 1),
            _ => None,
        }
    }
    pub fn dll_enabled(&self) -> bool {
        self.emr >> 7 & 1 == 0
    }
    pub fn read_dbi(&self) -> bool {
        self.emr >> 8 & 1 == 1
    }
    pub fn write_dbi(&self) -> bool {
        self.emr >> 9 & 1 == 1
    }
    /// DBI mode: true = AC, false = DC.
    pub fn dbi_ac(&self) -> bool {
        self.emr >> 10 & 1 == 1
    }
    pub fn vendor_id(&self) -> bool {
        self.emr >> 11 & 1 == 1
    }
    // ---- EMR2
    fn offset(code: u16) -> i32 {
        if code < 4 {
            code as i32
        } else {
            code as i32 - 8
        }
    }
    pub fn ocd_pd(&self) -> i32 {
        Self::offset(bits(self.emr2, 0, 2))
    }
    pub fn ocd_term(&self) -> i32 {
        Self::offset(bits(self.emr2, 3, 5))
    }
    /// tRAS in clocks (0 = not programmed).
    pub fn ras(&self) -> u32 {
        bits(self.emr2, 6, 11) as u32
    }
    // ---- EMR3
    pub fn lpterm(&self) -> bool {
        self.emr3 >> 5 & 1 == 1
    }
    pub fn info(&self) -> u16 {
        bits(self.emr3, 6, 7)
    }
    pub fn parity_reset(&self) -> bool {
        self.emr3 >> 8 & 1 == 1
    }
    pub fn parity_enable(&self) -> bool {
        self.emr3 >> 9 & 1 == 1
    }
    pub fn parity_mask(&self) -> u16 {
        bits(self.emr3, 10, 11)
    }
}

/// Encode `value` (the numeric meaning, e.g. CL = 16) of field `reg.name` into `op`.
pub fn encode_value(reg: &str, name: &str, op: u16, value: i32) -> u16 {
    let f = mr_field(reg, name);
    let code = f
        .enc
        .iter()
        .find(|(_, v)| *v == Some(value))
        .unwrap_or_else(|| panic!("gddr4: {reg}.{name} has no code for {value}"))
        .0;
    put(f.lo, f.hi, op, code as u16)
}

/// Put the raw field code into `op`.
pub fn put(lo: u8, hi: u8, op: u16, code: u16) -> u16 {
    let w = hi as u32 - lo as u32 + 1;
    let mask = ((1u32 << w) - 1) as u16;
    (op & !(mask << lo)) | ((code & mask) << lo)
}

/// Set a raw field code by name.
pub fn encode_code(reg: &str, name: &str, op: u16, code: u16) -> u16 {
    let f = mr_field(reg, name);
    put(f.lo, f.hi, op, code)
}

/// Encode the RAS field (a plain number 1-63, not a table).
pub fn encode_ras(op: u16, clocks: u32) -> u16 {
    put(6, 11, op, clocks as u16)
}

/// An MR op-code with the common fields: CL, WL, WR (clocks) and optionally a DLL reset.
pub fn mr_opcode(cl: u32, wl: u32, wr: u32, dll_reset: bool) -> u16 {
    let mut op = encode_value("MR", "CL", 0, cl as i32);
    op = encode_value("MR", "WL", op, wl as i32);
    op = encode_value("MR", "WR", op, wr as i32);
    if dll_reset {
        op |= 1 << 8;
    }
    op
}

/// An EMR op-code: preamble clocks, DQ termination code, DLL enabled, DBI flags.
pub fn emr_opcode(
    preamble: u32,
    dq_term: u16,
    dll_enabled: bool,
    rdbi: bool,
    wdbi: bool,
    dbi_ac: bool,
) -> u16 {
    let mut op = encode_value("EMR", "PREAMBLE", 0, preamble as i32);
    op = put(2, 3, op, dq_term);
    op = put(1, 1, op, 1); // nominal driver (code 10): A1 = 1, A0 = 0
    if !dll_enabled {
        op |= 1 << 7;
    }
    op |= (rdbi as u16) << 8 | (wdbi as u16) << 9 | (dbi_ac as u16) << 10;
    op
}
