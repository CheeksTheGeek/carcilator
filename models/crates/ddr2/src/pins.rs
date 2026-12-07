// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups (DD4) and the device's input/output pin sets (DD2/DD3, JESD79-2F §2.3 Table 1).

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
    pub fn level(&self) -> Option<bool> {
        self.get(0)
    }
    pub fn is_known(&self, mask: u32) -> bool {
        self.unk & mask == 0
    }
    /// The low `n` bits as a number when all are known.
    pub fn all(&self, n: u32) -> Option<u32> {
        let m = (1u32 << n) - 1;
        if self.unk & m == 0 {
            Some(self.val & m)
        } else {
            None
        }
    }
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

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DQS, DM/RDQS) are the resolved net values
/// (DD3); the device ignores them while it drives them itself. Pin names follow Table 1: `ck_t` = CK, `ck_c` = CK#, `dqs_t` = DQS (LDQS / UDQS), `dqs_c` = DQS# (disabled when EMR(1) A10 = 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cke: Bits,
    pub cs_n: Bits,
    pub ras_n: Bits,
    pub cas_n: Bits,
    pub we_n: Bits,
    /// A15..A0 (bit 10 = A10/AP).
    pub a: Bits,
    /// BA2..BA0.
    pub ba: Bits,
    pub odt: Bits,
    /// DQ15..DQ0 (x4: DQ3..0, x8: DQ7..0, x16: DQU7..0 = bits 15..8, DQL7..0 = bits 7..0).
    pub dq: Bits,
    /// DQS per pair: bit 0 = DQS / DQSL, bit 1 = DQSU (x16).
    pub dqs_t: Bits,
    /// DQS# per pair.
    pub dqs_c: Bits,
    /// DM per byte lane: bit 0 = DM (x4/x8) / LDM (x16), bit 1 = UDM. On an x8 with EMR(1) A11 = 1 the pin is RDQS (input ignored, driven on reads).
    pub dm: Bits,
}

impl Default for PinsIn {
    /// Power-on state: CKE low, ODT low, clock low/high, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cke: Bits::known(0),
            cs_n: Bits::known(1),
            ras_n: Bits::x(1),
            cas_n: Bits::x(1),
            we_n: Bits::x(1),
            a: Bits::x(16),
            ba: Bits::x(3),
            odt: Bits::known(0),
            dq: Bits::x(16),
            dqs_t: Bits::x(2),
            dqs_c: Bits::x(2),
            dm: Bits::x(2),
        }
    }
}

/// Device outputs with output enables (DD3: the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// Per-pair output enable of DQS / DQS#.
    pub dqs_oe: u32,
    /// RDQS enabled (x8, EMR(1) A11): the DM pin is driven with the read strobe (`dqs_t` level) while `dqs_oe` bit 0 is set; RDQS# follows `dqs_c` when DQS# is enabled.
    pub rdqs_on: bool,
    /// Effective on-die termination (informational, not an electrical output): ohms per byte lane (index 0 = DQ[7:0]/DQS/DM of x4/x8 and LDQ
    /// of x16, 1 = UDQ), 0 = Hi-Z.
    pub rtt_dq: [u16; 2],
    pub rtt_dqs: [u16; 2],
}
