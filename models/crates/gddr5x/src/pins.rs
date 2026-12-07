// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the device's input / output pin sets (JESD232A.01 clause 9.2 Table 67, clause 9.5).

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
    pub fn diff(&self, o: &Bits, mask: u32) -> u32 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & mask
    }
    pub fn masked(&self, mask: u32) -> Bits {
        Bits { val: self.val & mask, unk: self.unk & mask }
    }
}

/// Device inputs, sampled on every [`crate::Device::eval`]. The address bus is the MULTIPLEXED 9-pin bus of the ball-out
/// (clause 4.1 Table 6): pin i carries the first-half signal at the CK_t rising edge and the second-half signal at the
/// CK_c rising edge. See `command::FIRST` / `command::SECOND` for the pin order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub wck01_t: Bits,
    pub wck01_c: Bits,
    pub wck23_t: Bits,
    pub wck23_c: Bits,
    /// Simulation-only quarter-phase WCK of each pair (WCK_t delayed by a quarter of the WCK period); QDR mode only (docs/design/gddr5x.md GX2).
    pub wck01_q: Bits,
    pub wck23_q: Bits,
    pub cke_n: Bits,
    pub ras_n: Bits,
    pub cas_n: Bits,
    pub we_n: Bits,
    /// The nine muxed address pins: bit 0 = "A10/A0", 1 = "A9/A1", 2 = "BA0/A2", 3 = "BA3/A3", 4 = "BA2/A4", 5 = "BA1/A5",
    /// 6 = "A11/A6", 7 = "A8/A7", 8 = "A12/A13".
    pub ad: Bits,
    pub abi_n: Bits,
    pub reset_n: Bits,
    /// The MF strap (0 = non-mirrored, 1 = mirrored; clause 9.5).
    pub mf: Bits,
    /// The EDC1 (MF = 0) / EDC2 (MF = 1) pin as an INPUT while RESET_n rises: the x32 (H) / x16 (L) strap (clause 9.5 Table 70).
    pub edc_strap: Bits,
    /// DQ31..DQ0 (the resolved net).
    pub dq: Bits,
    /// DBI3_n..DBI0_n (the resolved net).
    pub dbi_n: Bits,
}

impl Default for PinsIn {
    /// Power-on state: RESET_n low, CKE_n low, clocks low / high, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            wck01_t: Bits::known(0),
            wck01_c: Bits::known(1),
            wck23_t: Bits::known(0),
            wck23_c: Bits::known(1),
            wck01_q: Bits::known(0),
            wck23_q: Bits::known(0),
            cke_n: Bits::known(0),
            ras_n: Bits::known(1),
            cas_n: Bits::known(1),
            we_n: Bits::known(1),
            ad: Bits::x(10),
            abi_n: Bits::known(1),
            reset_n: Bits::known(0),
            mf: Bits::known(0),
            edc_strap: Bits::known(1),
            dq: Bits::x(32),
            dbi_n: Bits::x(4),
        }
    }
}

/// Device outputs with output enables (the SV shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dbi_n: Bits,
    pub dbi_oe: u32,
    pub edc: Bits,
    pub edc_oe: u32,
    /// Effective termination in ohms of the DQ / DBI_n pins per byte (informational): 0 = Hi-Z.
    pub rtt_dq: [u16; 4],
}
