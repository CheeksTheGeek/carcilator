// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (LP4) and the device's input/output pin sets (LP2/LP3, JESD209B §2.2 Table 3).

/// A four-state pin group: bit i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
/// The model does not distinguish X from Z: an undriven strobe is "unknown".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bits {
    pub val: u32,
    pub unk: u32,
}

impl Bits {
    pub const fn new(val: u32, unk: u32) -> Bits {
        Bits { val: val & !unk, unk }
    }
    /// All bits known.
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
    /// Bit `i`: Some(level) or None when unknown.
    pub fn get(&self, i: u32) -> Option<bool> {
        if (self.unk >> i) & 1 == 1 { None } else { Some((self.val >> i) & 1 == 1) }
    }
    /// Bit 0 (single pins).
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

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DQS) are the resolved net values (LP3); the
/// device ignores them while it drives them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    /// CK and CK# (separate pins: the clock is high when CK is high and CK# low).
    pub ck: Bits,
    pub ck_n: Bits,
    pub cke: Bits,
    pub cs_n: Bits,
    pub ras_n: Bits,
    pub cas_n: Bits,
    pub we_n: Bits,
    /// BA1..BA0.
    pub ba: Bits,
    /// A13..A0.
    pub a: Bits,
    /// DQ31..DQ0 (x16: DQ15..DQ0).
    pub dq: Bits,
    /// Single-ended DQS per byte lane: bit 0 = DQS0 / LDQS, bit 1 = DQS1 / UDQS, bits 2/3 = DQS2/DQS3 (x32).
    pub dqs: Bits,
    /// DM per byte lane: bit 0 = DM0 / LDM, bit 1 = DM1 / UDM, bits 2/3 = DM2/DM3 (x32).
    pub dm: Bits,
}

impl Default for PinsIn {
    /// Idle bus before power-up: clock low, CKE low, chip deselected, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck: Bits::known(0),
            ck_n: Bits::known(1),
            cke: Bits::known(0),
            cs_n: Bits::known(1),
            ras_n: Bits::known(1),
            cas_n: Bits::known(1),
            we_n: Bits::known(1),
            ba: Bits::x(2),
            a: Bits::x(14),
            dq: Bits::x(32),
            dqs: Bits::x(4),
            dm: Bits::x(4),
        }
    }
}

/// Device outputs with output enables (LP3: the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    /// Per-bit output enable of DQ.
    pub dq_oe: u32,
    pub dqs: Bits,
    /// Per-lane output enable of DQS.
    pub dqs_oe: u32,
    /// TQ (optional temperature output, §3.2.4): never high impedance; unknown (X) until tTQ after the first MRS.
    pub tq: Bits,
}
