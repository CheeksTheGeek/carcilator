// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (LD3) and the device's input / output pin sets (JESD326-4A §2 Table 1).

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

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DQS, SPI_DQ) are the resolved net values; the
/// device ignores them while it drives them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cke: Bits,
    /// CS (active high).
    pub cs: Bits,
    /// CA5..CA0.
    pub ca: Bits,
    /// DQ15..DQ0 (inputs in command bus training: DQ[6:0] = VREFCA).
    pub dq: Bits,
    /// DQS_t per byte lane (bit 0 = DQS0, bit 1 = DQS1); an input on lane 0 in command bus training.
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    pub lp4rst_n: Bits,
    pub devrst_n: Bits,
    /// SPI_CS_n (active low), SPI_CK.
    pub spi_cs_n: Bits,
    pub spi_ck: Bits,
    /// SPI_DQ[3:0] as resolved on the net.
    pub spi_dq: Bits,
}

impl Default for PinsIn {
    /// Power-on state: both resets low, CKE low, clock low, CS low, SPI idle (CS# high, CK low), everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cke: Bits::known(0),
            cs: Bits::known(0),
            ca: Bits::known(0),
            dq: Bits::x(16),
            dqs_t: Bits::x(2),
            dqs_c: Bits::x(2),
            lp4rst_n: Bits::known(0),
            devrst_n: Bits::known(0),
            spi_cs_n: Bits::known(1),
            spi_ck: Bits::known(0),
            spi_dq: Bits::x(4),
        }
    }
}

/// CA bus on-die termination state of the part (Table 90; resistances are recorded, not simulated).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OdtState {
    /// Ohms of the CA termination (0 = off), CK and CS likewise.
    pub ca: u16,
    pub ck: u16,
    pub cs: u16,
}

/// Device outputs with output enables: the shell does `assign DQ = dq_oe ? dq : 'z` per bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// Per byte lane output enable of DQS_t / DQS_c.
    pub dqs_oe: u32,
    pub ecco: Bits,
    pub ecco_oe: u32,
    /// INT_n is open drain: `int_oe` drives it low, otherwise it floats (the pull-up makes it high).
    pub int_oe: bool,
    pub spi_dq: Bits,
    pub spi_dq_oe: u32,
    pub odt: OdtState,
}
