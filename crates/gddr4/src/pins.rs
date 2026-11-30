// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (GD5) and the device's input / output pin sets (GD3, GD4; 3.11.5.8 s11.2 Table 25, Table 26).

/// A four-state pin group: bit i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bits {
    pub val: u32,
    pub unk: u32,
}

impl Bits {
    pub const fn new(val: u32, unk: u32) -> Bits {
        Bits {
            val: val & !unk,
            unk,
        }
    }
    pub const fn known(val: u32) -> Bits {
        Bits { val, unk: 0 }
    }
    /// `n` unknown bits.
    pub const fn x(n: u32) -> Bits {
        Bits {
            val: 0,
            unk: if n >= 32 { u32::MAX } else { (1 << n) - 1 },
        }
    }
    pub const fn bit(b: bool) -> Bits {
        Bits {
            val: b as u32,
            unk: 0,
        }
    }
    pub fn get(&self, i: u32) -> Option<bool> {
        if (self.unk >> i) & 1 == 1 {
            None
        } else {
            Some((self.val >> i) & 1 == 1)
        }
    }
    /// Bit 0 (single pins).
    pub fn level(&self) -> Option<bool> {
        self.get(0)
    }
    pub fn is_known(&self, mask: u32) -> bool {
        self.unk & mask == 0
    }
    /// Bits of `mask` that differ between `self` and `o` (value or knownness).
    pub fn diff(&self, o: &Bits, mask: u32) -> u32 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & mask
    }
    pub fn masked(&self, mask: u32) -> Bits {
        Bits {
            val: self.val & mask,
            unk: self.unk & mask,
        }
    }
}

/// Device inputs, sampled on every [`crate::Device::eval`]. Pins are named by their function with MF low (Table 26); with MF high the
/// device reads the mirrored ball (`Device` applies the mapping). The bidirectional pins (DQ, DM, RDQS) are the resolved net values;
/// the device ignores its own reflection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck: Bits,
    pub ck_n: Bits,
    pub cke_n: Bits,
    /// CS# (also SCK in scan mode).
    pub cs_n: Bits,
    pub ras_n: Bits,
    pub cas_n: Bits,
    pub we_n: Bits,
    /// The RFM ball (H11): the RAS# function when MF is high.
    pub rfm: Bits,
    /// The eight multiplexed address pins, bit k = pin A<k>: 0 A0/A10, 1 A1/BA0, 2 A2/A12, 3 A3/A11, 4 A4/A8, 5 A5/BA1, 6 A6/BA2, 7 A7/A9.
    pub a: Bits,
    pub dq: Bits,
    /// DM3..DM0 (write mask in; read DBI flag out).
    pub dm: Bits,
    /// WDQS3..WDQS0 (write strobe in; WDQS0 is SOUT in scan mode).
    pub wdqs: Bits,
    /// RDQS3..RDQS0 as an input (the write DBI flag).
    pub rdqs: Bits,
    pub reset: Bits,
    pub mf: Bits,
    pub sen: Bits,
}

impl Default for PinsIn {
    /// Power-on: RESET low, clock low, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck: Bits::known(0),
            ck_n: Bits::known(1),
            cke_n: Bits::x(1),
            cs_n: Bits::x(1),
            ras_n: Bits::x(1),
            cas_n: Bits::x(1),
            we_n: Bits::x(1),
            rfm: Bits::x(1),
            a: Bits::x(8),
            dq: Bits::x(32),
            dm: Bits::x(4),
            wdqs: Bits::x(4),
            rdqs: Bits::x(4),
            reset: Bits::known(0),
            mf: Bits::known(0),
            sen: Bits::known(0),
        }
    }
}

/// Device outputs with output enables (the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u32,
    /// Read DBI flag on DM (per lane).
    pub dm: Bits,
    pub dm_oe: u32,
    /// RDQS per lane.
    pub rdqs: Bits,
    pub rdqs_oe: u32,
    /// PERR# (active low, driven only while low: open-drain style) and its enable.
    pub perr_n: Bits,
    pub perr_oe: bool,
    /// SOUT on WDQS0 in scan mode (level, enable).
    pub sout: Bits,
    pub sout_oe: bool,
    /// Effective on-die termination, ohms, 0 = off (informational, s8, Table 14): command/address, DQ + DM, RDQS, WDQS.
    pub rtt_ca: u16,
    pub rtt_dq: u16,
    pub rtt_rdqs: u16,
    pub rtt_wdqs: u16,
}
