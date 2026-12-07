// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode register and extended mode register (JESD79F Figures 4 and 6) and the burst order of Table 3.

/// Burst address sequence (MR A3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstType {
    Sequential,
    Interleave,
}

/// The two registers as written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeRegisters {
    pub mr: u32,
    pub emr: u32,
    /// Which registers have been written since power-up (the defaults are undefined).
    pub written: [bool; 2],
}

/// Why an MRS operand is rejected (reported as MR(reserved) / MR(CL) by the device).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MrsError {
    /// RFU bit set or a reserved code.
    Reserved(&'static str),
    Cl,
}

impl ModeRegisters {
    /// A2:A0: 001 = 2, 010 = 4, 011 = 8.
    pub fn bl(&self) -> Option<u32> {
        match self.mr & 7 {
            1 => Some(2),
            2 => Some(4),
            3 => Some(8),
            _ => None,
        }
    }
    pub fn burst_type(&self) -> BurstType {
        if self.mr & 8 != 0 { BurstType::Interleave } else { BurstType::Sequential }
    }
    /// CL in half clocks: A6:A4 = 010 -> 4 (CL 2), 110 -> 5 (CL 2.5), 011 -> 6 (CL 3), 101 -> 3 (CL 1.5).
    pub fn cl_x2(&self) -> Option<u32> {
        match (self.mr >> 4) & 7 {
            0b010 => Some(4),
            0b110 => Some(5),
            0b011 => Some(6),
            0b101 => Some(3),
            _ => None,
        }
    }
    pub fn dll_reset(&self) -> bool {
        self.mr & 0x100 != 0
    }
    pub fn dll_enable(&self) -> bool {
        self.emr & 1 == 0
    }
    pub fn weak_drive(&self) -> bool {
        self.emr & 2 != 0
    }
    pub fn all_written(&self) -> bool {
        self.written.iter().all(|w| *w)
    }
}

/// Validate a register write: `sel` = BA1:BA0 (0 MR, 1 EMR), `a` the address pins. `cl_ok(cl_x2)` says whether the CL is legal for the bin and clock.
pub fn check_mrs(sel: u32, a: u32, cl_ok: &dyn Fn(u32) -> bool) -> Result<(), MrsError> {
    if sel > 1 {
        return Err(MrsError::Reserved("BA1 (register select)"));
    }
    if sel == 1 {
        // EMR: A0 DLL, A1 drive strength; A2 must be 0, everything else reserved
        if a & !3 != 0 {
            return Err(MrsError::Reserved("EMR address bits A2 and up must be 0"));
        }
        return Ok(());
    }
    if a >> 9 != 0 {
        return Err(MrsError::Reserved("A9 and up"));
    }
    if (a >> 7) & 1 != 0 {
        return Err(MrsError::Reserved("A7 (vendor specific / test)"));
    }
    let m = ModeRegisters { mr: a, ..Default::default() };
    if m.bl().is_none() {
        return Err(MrsError::Reserved("BL code"));
    }
    match m.cl_x2() {
        None => Err(MrsError::Reserved("CL code")),
        Some(c) if !cl_ok(c) => Err(MrsError::Cl),
        _ => Ok(()),
    }
}

/// The column order of a burst (Table 3): beat i of a burst of `bl` starting at column offset `start` (A2:A0 for BL8, A1:A0 for BL4, A0 for BL2).
pub fn burst_col(bl: u32, bt: BurstType, start: u32, i: u32) -> u32 {
    match (bl, bt) {
        (2, _) => (start & 1) ^ i,
        (4, BurstType::Sequential) => (start + i) & 3,
        (4, BurstType::Interleave) => (start & 3) ^ i,
        (_, BurstType::Sequential) => (start + i) & 7,
        (_, BurstType::Interleave) => (start & 7) ^ i,
    }
}
