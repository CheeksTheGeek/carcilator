// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the device's input / output pin sets (JESD209-5C §2.2.1 Table 1).

/// A four-state pin group: bit i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bits {
    pub val: u32,
    pub unk: u32,
}

impl Bits {
    pub const fn new(val: u32, unk: u32) -> Bits {
        Bits { val: val & !unk, unk }
    }
    pub const fn known(val: u32) -> Bits {
        Bits { val, unk: 0 }
    }
    /// `n` unknown bits.
    pub const fn x(n: u32) -> Bits {
        Bits { val: 0, unk: if n >= 32 { u32::MAX } else { (1 << n) - 1 } }
    }
    pub const fn bit(b: bool) -> Bits {
        Bits { val: b as u32, unk: 0 }
    }
    pub fn get(&self, i: u32) -> Option<bool> {
        if (self.unk >> i) & 1 == 1 { None } else { Some((self.val >> i) & 1 == 1) }
    }
    pub fn level(&self) -> Option<bool> {
        self.get(0)
    }
    pub fn is_known(&self, mask: u32) -> bool {
        self.unk & mask == 0
    }
    pub fn masked(&self, mask: u32) -> Bits {
        Bits { val: self.val & mask, unk: self.unk & mask }
    }
}

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DMI, RDQS) are the resolved net values; the device ignores
/// them while it drives them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cs: Bits,
    /// CA6..CA0 (bit i = CAi).
    pub ca: Bits,
    pub reset_n: Bits,
    /// WCK_t per byte lane (bit 0 = WCK0, bit 1 = WCK1).
    pub wck_t: Bits,
    pub wck_c: Bits,
    /// DQ15..DQ0.
    pub dq: Bits,
    /// RDQS_t / RDQS_c per byte lane as inputs (RDQS_t carries the write link ECC parity).
    pub rdqs_t: Bits,
    pub rdqs_c: Bits,
    /// DMI per byte lane.
    pub dmi: Bits,
}

impl Default for PinsIn {
    /// Power-on: RESET_n low, CS low, clock low / high, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cs: Bits::known(0),
            ca: Bits::x(7),
            reset_n: Bits::known(0),
            wck_t: Bits::known(0),
            wck_c: Bits::known(3),
            dq: Bits::x(16),
            rdqs_t: Bits::x(2),
            rdqs_c: Bits::x(2),
            dmi: Bits::x(2),
        }
    }
}

/// The termination state of a pin group (JESD209-5C §7.6.4.2.2 Figure 211, §7.6.5): Hi-Z, leaving Hi-Z (between tODTon,min and tODTon,max after the latency),
/// on, turning off (between tODToff,min and tODToff,max). For the non-target ODT the "on" at rest is the NT value; the transition states move to or from
/// the target value (or the off state around a read).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OdtState {
    #[default]
    HiZ,
    TurningOn,
    On,
    TurningOff,
}

/// Device outputs with output enables (the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    /// Termination of DQ / DMI / RDQS_t (data bus ODT, `odt.rs`) and of CS.
    pub odt_dq: OdtState,
    /// `odt_dq` is the resting non-target value (MR11 OP[3] = 1, MR41).
    pub odt_dq_nt: bool,
    pub odt_cs: OdtState,
    pub dq: Bits,
    pub dq_oe: u32,
    pub rdqs_t: Bits,
    pub rdqs_c: Bits,
    /// Per byte lane output enable of RDQS_t / RDQS_c.
    pub rdqs_t_oe: u32,
    pub rdqs_c_oe: u32,
    pub dmi: Bits,
    pub dmi_oe: u32,
}
