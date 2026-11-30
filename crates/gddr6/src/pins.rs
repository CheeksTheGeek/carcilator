// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the device's input / output pin sets (docs/design/gddr6.md G2-G4, JESD250D §9.5).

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
    /// Bits of `mask` that changed between `self` and `o` (value or knownness).
    pub fn diff(&self, o: &Bits, mask: u32) -> u32 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & mask
    }
    pub fn masked(&self, mask: u32) -> Bits {
        Bits { val: self.val & mask, unk: self.unk & mask }
    }
}

/// The input pins of one channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChIn {
    /// CKE_n (SDR, active low).
    pub cke_n: Bits,
    pub cabi_n: Bits,
    /// CA10..CA0 (CA10 is only present on 24 Gb and 32 Gb parts).
    pub ca: Bits,
    /// WCK_t / WCK_c per byte lane (bit 0 = WCK0, bit 1 = WCK1).
    pub wck_t: Bits,
    pub wck_c: Bits,
    /// Simulation pins (docs/design/gddr6.md G3): WCK delayed by a quarter of its period, used in WCK QDR mode to resolve the UI boundaries between WCK crossings.
    pub wck90_t: Bits,
    pub wck90_c: Bits,
    /// DQ15..DQ0 (the resolved net).
    pub dq: Bits,
    /// DBI1_n, DBI0_n.
    pub dbi_n: Bits,
    /// EDC1, EDC0 (the resolved net; the device drives them, the controller only at the reset straps).
    pub edc: Bits,
}

impl Default for ChIn {
    fn default() -> Self {
        ChIn {
            cke_n: Bits::known(1),
            cabi_n: Bits::known(1),
            ca: Bits::x(11),
            wck_t: Bits::known(0),
            wck_c: Bits::known(3),
            wck90_t: Bits::known(0),
            wck90_c: Bits::known(3),
            dq: Bits::x(16),
            dbi_n: Bits::x(2),
            edc: Bits::x(2),
        }
    }
}

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins are the resolved net values (the device ignores its own reflection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub reset_n: Bits,
    pub ch: [ChIn; 2],
}

impl Default for PinsIn {
    /// Power-on: RESET_n low, CK low / high, everything else unknown.
    fn default() -> Self {
        PinsIn { ck_t: Bits::known(0), ck_c: Bits::known(1), reset_n: Bits::known(0), ch: [ChIn::default(); 2] }
    }
}

/// The output pins of one channel with per-bit output enables (the shell does `assign DQ = dq_oe ? dq : 'z`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dbi_n: Bits,
    pub dbi_oe: u32,
    pub edc: Bits,
    pub edc_oe: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub ch: [ChOut; 2],
}
