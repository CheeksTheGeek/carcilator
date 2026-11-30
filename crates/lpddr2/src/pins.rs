// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the device's input / output pin sets (JESD209-2F 2.12 Table 2).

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
    /// Bits of `mask` that changed between `self` and `o` (value or knownness).
    pub fn diff(&self, o: &Bits, mask: u32) -> u32 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & mask
    }
    pub fn masked(&self, mask: u32) -> Bits {
        Bits { val: self.val & mask, unk: self.unk & mask }
    }
}

/// Device inputs, sampled on every [`crate::Device::eval`]. DQ, DQS and DM are the resolved net values (the shell splits
/// the inout pins); the device ignores them while it drives them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cke: Bits,
    pub cs_n: Bits,
    /// CA9..CA0.
    pub ca: Bits,
    /// DQ31..DQ0 (x16: DQ15..0, x8: DQ7..0).
    pub dq: Bits,
    /// DQS_t per byte lane: bit i = DQSi_t.
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// DM per byte lane: bit i = DMi (or DM/DNVi).
    pub dm: Bits,
}

impl Default for PinsIn {
    /// Power-on state: CKE low, clock low / high, CS_n high, everything else undriven.
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cke: Bits::known(0),
            cs_n: Bits::known(1),
            ca: Bits::x(10),
            dq: Bits::x(32),
            dqs_t: Bits::x(4),
            dqs_c: Bits::x(4),
            dm: Bits::x(4),
        }
    }
}

/// Device outputs with output enables: the shell does `assign DQ = dq_oe ? dq : 'z` per bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// Per byte lane.
    pub dqs_oe: u32,
    /// DM/DNV per lane (devices with DNV only).
    pub dm: Bits,
    pub dm_oe: u32,
}
