// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (DD4) and the device's input/output pin sets (DD2/DD3, JESD79-4C §2.7 Table 3).

/// A four-state pin group: bit i is unknown (X or Z) when `unk` bit i is set, else it is `val` bit i.
/// The model does not distinguish X from Z: an undriven strobe is "unknown".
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
    /// All bits known.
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
    /// Bit `i`: Some(level) or None when unknown.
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
    /// Bits of `mask` that changed between `self` and `o` (value or knownness).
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

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DQS, DM_n/DBI_n) are the resolved net
/// values (DD3); the device ignores them while it drives them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cke: Bits,
    pub cs_n: Bits,
    pub act_n: Bits,
    /// A17..A0. Bits 16/15/14 are the RAS_n/A16, CAS_n/A15, WE_n/A14 pins; bit 10 = A10/AP; bit 12 = A12/BC_n.
    pub a: Bits,
    /// BG1..BG0 (x16: BG0 only).
    pub bg: Bits,
    /// BA1..BA0.
    pub ba: Bits,
    /// C2..C0 chip ID (3DS; ignored by the monolithic core).
    pub c: Bits,
    pub par: Bits,
    pub odt: Bits,
    pub reset_n: Bits,
    pub ten: Bits,
    /// DQ15..DQ0 (x4: DQ3..0, x8: DQ7..0, x16: DQU7..0 = bits 15..8, DQL7..0 = bits 7..0).
    pub dq: Bits,
    /// DQS_t per pair: bit 0 = DQS / DQSL, bit 1 = DQSU (x16).
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// DM_n/DBI_n per byte lane: bit 0 = DM_n (x8) / DML_n (x16), bit 1 = DMU_n.
    pub dm_n: Bits,
    /// The ALERT_n net as an input (the wired line the controller and other DRAMs drive; pulled to VDD). Only the
    /// connectivity test mode reads it (test input C, §4.30.2 Table 91).
    pub alert_n: Bits,
}

impl Default for PinsIn {
    /// Power-on state: RESET_n low, CKE low, clock low/high, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cke: Bits::known(0),
            cs_n: Bits::known(1),
            act_n: Bits::x(1),
            a: Bits::x(18),
            bg: Bits::x(2),
            ba: Bits::x(2),
            c: Bits::x(3),
            par: Bits::x(1),
            odt: Bits::known(0),
            reset_n: Bits::known(0),
            ten: Bits::known(0),
            dq: Bits::x(16),
            dqs_t: Bits::x(2),
            dqs_c: Bits::x(2),
            dm_n: Bits::x(2),
            alert_n: Bits::known(1),
        }
    }
}

/// Device outputs with output enables (DD3: the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    /// Per-bit output enable of DQ.
    pub dq_oe: u32,
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// Per-pair output enable of DQS_t/DQS_c.
    pub dqs_oe: u32,
    /// DBI_n (read DBI) per byte lane.
    pub dm_n: Bits,
    pub dm_oe: u32,
    /// ALERT_n level and enable (driven by the CRC / CA-parity features; open-drain style: enable when low).
    pub alert_n: Bits,
    pub alert_oe: bool,
    /// TDQS_t/TDQS_c (x8, MR1 A11; termination only, owned by the ODT/TDQS feature).
    pub tdqs_oe: bool,
    /// Effective on-die termination (ODT module, JESD79-4C §5; informational, not an electrical output): resistance
    /// in ohms per byte lane (index 0 = DQ[7:0]/DQS/DM of x4/x8 and DQL of x16, 1 = DQU), 0 = Hi-Z. The shell may
    /// show it; the DQ and DQS groups differ in write leveling (DQS terminated, DQ not) and around reads.
    pub rtt_dq: [u16; 2],
    pub rtt_dqs: [u16; 2],
    /// TDQS_t/TDQS_c termination (x8 with MR1 A11 = 1: the same as DQS).
    pub rtt_tdqs: u16,
}
