// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode register MR and extended mode registers EMR(1)-EMR(3) (JESD79-2F §3.4, Figures 15-18) and the burst order of Table 10.

/// The OCD program field EMR(1) A9:A7 (Table 8 / Figure 16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ocd {
    /// 000: OCD calibration mode exit, maintain the setting.
    Exit,
    /// 001: drive(1).
    Drive1,
    /// 010: drive(0).
    Drive0,
    /// 100: adjust mode.
    Adjust,
    /// 111: OCD calibration default.
    Default,
}

/// Burst address sequence (MR A3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurstType {
    Sequential,
    Interleave,
}

/// The four registers as written (None bits: never written).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeRegisters {
    pub mr: u32,
    pub emr1: u32,
    pub emr2: u32,
    pub emr3: u32,
    /// Which registers have been written since power-up (the defaults are undefined, §3.4.1).
    pub written: [bool; 4],
}

/// Why an MRS operand is rejected (reported as MR(reserved) / MR(CL) / MR(WR) / MR(AL) / MR(combination) by the device).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MrsError {
    /// RFU bit set (BA2, A15:A13, ... ) or a reserved code.
    Reserved(&'static str),
    Cl,
    Wr,
    Al,
    Combination(&'static str),
}

impl ModeRegisters {
    pub fn bl(&self) -> Option<u32> {
        match self.mr & 7 {
            2 => Some(4),
            3 => Some(8),
            _ => None,
        }
    }
    pub fn burst_type(&self) -> BurstType {
        if self.mr & 8 != 0 { BurstType::Interleave } else { BurstType::Sequential }
    }
    pub fn cl(&self) -> Option<u32> {
        match (self.mr >> 4) & 7 {
            c @ 2..=6 => Some(c),
            _ => None,
        }
    }
    pub fn test_mode(&self) -> bool {
        self.mr & 0x80 != 0
    }
    pub fn dll_reset(&self) -> bool {
        self.mr & 0x100 != 0
    }
    pub fn wr(&self) -> Option<u32> {
        match (self.mr >> 9) & 7 {
            c @ 1..=5 => Some(c + 1),
            _ => None,
        }
    }
    /// A12: true = slow exit active power down (tXARDS), false = fast exit (tXARD).
    pub fn pd_slow(&self) -> bool {
        self.mr & 0x1000 != 0
    }
    pub fn dll_enable(&self) -> bool {
        self.emr1 & 1 == 0
    }
    pub fn reduced_drive(&self) -> bool {
        self.emr1 & 2 != 0
    }
    /// Rtt(nominal) in ohms, 0 = disabled (A6 A2).
    pub fn rtt_ohm(&self) -> u16 {
        match (((self.emr1 >> 6) & 1) << 1) | ((self.emr1 >> 2) & 1) {
            0 => 0,
            1 => 75,
            2 => 150,
            _ => 50,
        }
    }
    pub fn al(&self) -> Option<u32> {
        match (self.emr1 >> 3) & 7 {
            a @ 0..=5 => Some(a),
            _ => None,
        }
    }
    pub fn ocd(&self) -> Option<Ocd> {
        match (self.emr1 >> 7) & 7 {
            0 => Some(Ocd::Exit),
            1 => Some(Ocd::Drive1),
            2 => Some(Ocd::Drive0),
            4 => Some(Ocd::Adjust),
            7 => Some(Ocd::Default),
            _ => None,
        }
    }
    /// A10: true = DQS# enabled (differential strobe).
    pub fn dqs_diff(&self) -> bool {
        self.emr1 & 0x400 == 0
    }
    pub fn rdqs(&self) -> bool {
        self.emr1 & 0x800 != 0
    }
    pub fn qoff(&self) -> bool {
        self.emr1 & 0x1000 != 0
    }
    /// High-temperature self refresh, EMR(2) A7.
    pub fn srf(&self) -> bool {
        self.emr2 & 0x80 != 0
    }
    pub fn all_written(&self) -> bool {
        self.written.iter().all(|w| *w)
    }
}

/// Validate a register write: BA1:BA0 select (0 MR, 1 EMR1, 2 EMR2, 3 EMR3), `ba2` and the address bits. `cl_ok(cl)` says whether CL is legal for
/// the bin and clock, `nwr_min` is RU(tWR / tCK).
pub fn check_mrs(sel: u32, ba2: bool, a: u32, x4_x16: Width3, cl_ok: &dyn Fn(u32) -> bool, nwr_min: u32) -> Result<(), MrsError> {
    if ba2 {
        return Err(MrsError::Reserved("BA2"));
    }
    if a >> 13 != 0 {
        return Err(MrsError::Reserved("A15:A13"));
    }
    match sel {
        0 => {
            let m = ModeRegisters { mr: a, ..Default::default() };
            if a & 0x80 != 0 {
                return Err(MrsError::Reserved("A7 (test mode)"));
            }
            if m.bl().is_none() {
                return Err(MrsError::Reserved("BL code"));
            }
            match m.cl() {
                None => return Err(MrsError::Reserved("CL code")),
                Some(c) if !cl_ok(c) => return Err(MrsError::Cl),
                _ => {}
            }
            match m.wr() {
                None => return Err(MrsError::Reserved("WR code")),
                Some(w) if w < nwr_min => return Err(MrsError::Wr),
                _ => {}
            }
            Ok(())
        }
        1 => {
            let m = ModeRegisters { emr1: a, ..Default::default() };
            if m.ocd().is_none() {
                return Err(MrsError::Reserved("OCD code"));
            }
            if m.al().is_none() {
                return Err(MrsError::Al);
            }
            if m.rdqs() && x4_x16 != Width3::X8 {
                return Err(MrsError::Combination("RDQS enable on a part without RDQS (x8 only)"));
            }
            Ok(())
        }
        2 => {
            if a & !0x80 != 0 {
                return Err(MrsError::Reserved("EMR(2) bits other than A7"));
            }
            Ok(())
        }
        _ => {
            if a != 0 {
                return Err(MrsError::Reserved("EMR(3) is entirely RFU"));
            }
            Ok(())
        }
    }
}

/// Width class for the RDQS availability check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width3 {
    X4,
    X8,
    X16,
}

/// The column order of a burst (Table 10): beat i of a burst of `bl` starting at column offset `start` (A2:A0, A1:A0 for BL4).
pub fn burst_col(bl: u32, bt: BurstType, start: u32, i: u32) -> u32 {
    match (bl, bt) {
        (4, BurstType::Sequential) => (start + i) & 3,
        (4, BurstType::Interleave) => (start & 3) ^ i,
        (_, BurstType::Sequential) => ((((start >> 2) ^ (i >> 2)) & 1) << 2) | ((start + i) & 3),
        (_, BurstType::Interleave) => (start & 7) ^ i,
    }
}
