// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (H4) and the channel's input/output pin sets (JESD235D §3.1.1 Table 1, §11.1 Table 70).

/// A four-state pin group of up to 128 bits: bit i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Bits {
    pub val: u128,
    pub unk: u128,
}

const fn mask(n: u32) -> u128 {
    if n >= 128 { u128::MAX } else { (1u128 << n) - 1 }
}

impl Bits {
    pub const fn new(val: u128, unk: u128) -> Bits {
        Bits { val: val & !unk, unk }
    }
    /// All bits known.
    pub const fn known(val: u128) -> Bits {
        Bits { val, unk: 0 }
    }
    /// `n` unknown bits.
    pub const fn x(n: u32) -> Bits {
        Bits { val: 0, unk: mask(n) }
    }
    pub const fn bit(b: bool) -> Bits {
        Bits { val: b as u128, unk: 0 }
    }
    /// Bit `i`: Some(level) or None when unknown.
    pub fn get(&self, i: u32) -> Option<bool> {
        if (self.unk >> i) & 1 == 1 { None } else { Some((self.val >> i) & 1 == 1) }
    }
    /// Bit 0 (single pins).
    pub fn level(&self) -> Option<bool> {
        self.get(0)
    }
    pub fn is_known(&self, m: u128) -> bool {
        self.unk & m == 0
    }
    /// Bits of `m` that changed between `self` and `o` (value or knownness).
    pub fn diff(&self, o: &Bits, m: u128) -> u128 {
        ((self.val ^ o.val) | (self.unk ^ o.unk)) & m
    }
    pub fn masked(&self, m: u128) -> Bits {
        Bits { val: self.val & m, unk: self.unk & m }
    }
    /// Bits `[lo + n - 1 : lo]` as a new group at bit 0.
    pub fn slice(&self, lo: u32, n: u32) -> Bits {
        Bits { val: (self.val >> lo) & mask(n), unk: (self.unk >> lo) & mask(n) }
    }
}

/// Channel inputs, sampled on every [`crate::Channel::eval`]. Bidirectional pins (DQ, DBI, DM, PAR, RD) are the resolved net values; the
/// channel ignores them while it drives them itself. Physical pins: lane repair is applied inside the channel (§6.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cke: Bits,
    pub reset_n: Bits,
    /// R[6:0] (R6 only on configurations with RA14 or SID1; HBM1 has R[5:0]).
    pub r: Bits,
    /// C[8:0] (C8 only with R6; HBM1 C[7:0]).
    pub c: Bits,
    /// Redundant row / column command lanes RR, RC (bit 0 each).
    pub rr: Bits,
    pub rc: Bits,
    pub dq: Bits,
    /// DM[15:0] / DBI[15:0]: one per byte.
    pub dm: Bits,
    pub dbi: Bits,
    /// PAR[3:0]: one per DWORD.
    pub par: Bits,
    /// RD[7:0]: redundant data lanes, one per double byte.
    pub rd: Bits,
    pub wdqs_t: Bits,
    pub wdqs_c: Bits,
    /// IEEE 1500 wrapper serial port (global inputs, §13.2.1 Table 82).
    pub wrck: Bits,
    pub wrst_n: Bits,
    pub wsi: Bits,
    pub select_wir: Bits,
    pub capture_wr: Bits,
    pub shift_wr: Bits,
    pub update_wr: Bits,
}

impl Default for PinsIn {
    /// Power-on state: RESET_n low, CKE low, clock low/high, WRST_n low, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cke: Bits::known(0),
            reset_n: Bits::known(0),
            r: Bits::x(7),
            c: Bits::x(9),
            rr: Bits::x(1),
            rc: Bits::x(1),
            dq: Bits::x(128),
            dm: Bits::x(16),
            dbi: Bits::x(16),
            par: Bits::x(4),
            rd: Bits::x(8),
            wdqs_t: Bits::x(4),
            wdqs_c: Bits::x(4),
            wrck: Bits::known(0),
            wrst_n: Bits::known(0),
            wsi: Bits::known(0),
            select_wir: Bits::known(0),
            capture_wr: Bits::known(0),
            shift_wr: Bits::known(0),
            update_wr: Bits::known(0),
        }
    }
}

/// Channel outputs with output enables (the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u128,
    pub dm: Bits,
    pub dm_oe: u128,
    pub dbi: Bits,
    pub dbi_oe: u128,
    pub par: Bits,
    pub par_oe: u128,
    pub rd: Bits,
    pub rd_oe: u128,
    /// RDQS_t / RDQS_c, one pair per DWORD; driven (LOW / HIGH static levels) from tINIT6 after RESET_n LOW.
    pub rdqs_t: Bits,
    pub rdqs_c: Bits,
    pub rdqs_oe: bool,
    /// Every functional pin is High-Z, the output-only ones included (EXTEST_RX, §13.2.3.2).
    pub hiz: bool,
    /// DQ parity error per DWORD, command/address parity error (driven LOW at reset).
    pub derr: Bits,
    pub aerr: Bits,
    /// Global outputs produced per channel (the stack shell ORs CATTRIP, TEMP is identical).
    pub temp: Bits,
    pub cattrip: Bits,
    /// WSO of this channel.
    pub wso: Bits,
}
