// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (SD5) and the pin sets of one quad channel (JESD330-4 §3.1.1 Tables 1-2, §11.1 Table 91).

/// A four-state pin group of up to 32 lanes: lane i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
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
    /// Lane 0 (single pins).
    pub fn level(&self) -> Option<bool> {
        self.get(0)
    }
    pub fn is_known(&self, mask: u32) -> bool {
        self.unk & mask == 0
    }
    /// Lanes of `mask` that differ (value or knownness).
    pub fn diff(&self, o: &Bits, mask: u32) -> u32 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & mask
    }
    pub fn masked(&self, mask: u32) -> Bits {
        Bits { val: self.val & mask, unk: self.unk & mask }
    }
}

/// Number of CA lanes of a quad channel (Table 1).
pub const CA_LANES: u32 = 11;
/// Number of DQ lanes per HBM channel (18 = 16 data + ECC + SEV, Table 91).
pub const DQ_LANES: u32 = 18;
pub const CA_MASK: u32 = (1 << CA_LANES) - 1;
pub const DQ_MASK: u32 = (1 << DQ_LANES) - 1;

/// Inputs of one quad channel, sampled on every [`crate::Quad::eval`]. `dq` is the resolved net (the model ignores its own reflection while it drives).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub wck_t: Bits,
    pub wck_c: Bits,
    pub ca: Bits,
    /// `dq[k]`: lanes 17..0 of the quad's local channel k (k = 0..3).
    pub dq: [Bits; 4],
    pub reset_n: Bits,
    pub wrck: Bits,
    pub wrst_n: Bits,
    pub wsi: Bits,
    pub select_wir: Bits,
    pub capture_wr: Bits,
    pub shift_wr: Bits,
    pub update_wr: Bits,
}

impl Default for PinsIn {
    /// Power-on: RESET_n and WRST_n low, WCK static (t low, c high), everything else undriven.
    fn default() -> Self {
        PinsIn {
            wck_t: Bits::known(0),
            wck_c: Bits::known(1),
            ca: Bits::x(CA_LANES),
            dq: [Bits::x(DQ_LANES); 4],
            reset_n: Bits::known(0),
            wrck: Bits::known(0),
            wrst_n: Bits::known(0),
            wsi: Bits::x(1),
            select_wir: Bits::known(0),
            capture_wr: Bits::known(0),
            shift_wr: Bits::known(0),
            update_wr: Bits::known(0),
        }
    }
}

/// Outputs with output enables (the shell does `assign DQ = oe ? out : 'z` per lane). All outputs describe the value from the evaluation time on
/// and appear at the pins `out_delay_fs()` (= tWCK2DQ_O = 1 UI) later (choice M6).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: [u32; 4],
    pub dq_unk: [u32; 4],
    pub dq_oe: [u32; 4],
    pub rck_t: bool,
    pub rck_c: bool,
    /// RCK driven (true after the first device-driven level; false = Hi-Z / undriven before reset completes).
    pub rck_oe: bool,
    /// ER[2:0].
    pub er: u8,
    /// CATTRIP level (global pin; the shell ORs the eight quads).
    pub cattrip: bool,
    /// WSO of the four local channels (bit k = local channel k).
    pub wso: u8,
}
