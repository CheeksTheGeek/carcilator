// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the device's input / output pin sets (JESD209-6 §2.2.1 Table 1).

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

/// Pins of one sub-channel as inputs (the resolved nets; the device ignores its own reflection on DQ).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cs: Bits,
    /// CA3..CA0.
    pub ca: Bits,
    pub wck_t: Bits,
    pub wck_c: Bits,
    /// DQ11..DQ0.
    pub dq: Bits,
}

impl Default for ScIn {
    fn default() -> Self {
        ScIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cs: Bits::known(0),
            ca: Bits::known(0),
            wck_t: Bits::known(0),
            wck_c: Bits::known(1),
            dq: Bits::x(12),
        }
    }
}

/// All device inputs. `alert` is the resolved ALERT net (the pull-down wired line, read by nothing yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub sc: [ScIn; 2],
    pub reset_n: Bits,
}

impl Default for PinsIn {
    fn default() -> Self {
        PinsIn { sc: [ScIn::default(); 2], reset_n: Bits::known(0) }
    }
}

/// Outputs of one sub-channel: DQ with per-bit output enable, RDQS_t/RDQS_c with their enables.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub rdqs_t: Bits,
    pub rdqs_c: Bits,
    pub rdqs_t_oe: bool,
    pub rdqs_c_oe: bool,
}

/// Device outputs. ALERT is an active-high pull-up driver (7.8.24: "ALERT goes HIGH for a time interval"): `alert_oe` is true while it drives high.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub sc: [ScOut; 2],
    pub alert: bool,
}
