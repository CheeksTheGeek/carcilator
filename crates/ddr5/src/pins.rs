// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the device's input/output pin sets (JESD79-5 2020 Jul 2.5 Table 3).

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

/// Device inputs, sampled on every [`crate::Device::eval`]. Bidirectional pins (DQ, DQS, DM_n) are the resolved net values;
/// the device ignores them while it drives them itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cs_n: Bits,
    /// CA13..CA0 (bit i = CAi).
    pub ca: Bits,
    pub reset_n: Bits,
    pub ten: Bits,
    /// DQ15..DQ0 (x4: DQ3..0, x8: DQ7..0, x16: DQU7..0 = bits 15..8, DQL7..0 = bits 7..0).
    pub dq: Bits,
    /// DQS_t per pair: bit 0 = DQS / DQSL, bit 1 = DQSU (x16).
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// DM_n per byte lane: bit 0 = DM_n / DML_n, bit 1 = DMU_n.
    pub dm_n: Bits,
    /// The ALERT_n net as an input (pulled up; the controller and other devices drive it).
    pub alert_n: Bits,
}

impl Default for PinsIn {
    /// Power-on state: RESET_n low, clock low/high, CS_n high, everything else unknown (undriven).
    fn default() -> Self {
        PinsIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cs_n: Bits::known(1),
            ca: Bits::x(14),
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

/// Device outputs with output enables (the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// Per-pair output enable of DQS_t/DQS_c.
    pub dqs_oe: u32,
    pub dm_n: Bits,
    pub dm_oe: u32,
    pub alert_n: Bits,
    pub alert_oe: bool,
    /// Termination state of the DQ / DM pins and of the DQS pair (`odt::Odt` codes: 0 off, 1 RTT_PARK, 2 RTT_WR, 3 RTT_NOM_WR, 4 RTT_NOM_RD,
    /// 5 driving). Not a pin of the device: the model reports its termination so that the ODT latencies can be observed (docs/design/ddr5.md D5-6).
    pub odt_dq: u8,
    pub odt_dqs: u8,
}
