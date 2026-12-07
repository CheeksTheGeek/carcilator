// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Four-state pin groups and the die's input/output pin sets (JESD209-4E §2.6 Table 1).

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
    /// Bit 0 (single pins).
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

/// The inputs of one channel, sampled on every [`crate::Device::eval`]. Bidirectional pins are the resolved net values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChanIn {
    pub ck_t: Bits,
    pub ck_c: Bits,
    pub cke: Bits,
    pub cs: Bits,
    /// CA5..CA0.
    pub ca: Bits,
    /// ODT_CA pad.
    pub odt_ca: Bits,
    /// DQ15..DQ0 (DQ[7:0] is byte lane 0).
    pub dq: Bits,
    /// DQS_t / DQS_c per byte lane (bit 0 = DQS0, bit 1 = DQS1).
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// DMI per byte lane.
    pub dmi: Bits,
}

impl Default for ChanIn {
    fn default() -> Self {
        ChanIn {
            ck_t: Bits::known(0),
            ck_c: Bits::known(1),
            cke: Bits::known(0),
            cs: Bits::known(0),
            ca: Bits::x(6),
            odt_ca: Bits::known(0),
            dq: Bits::x(16),
            dqs_t: Bits::x(2),
            dqs_c: Bits::x(2),
            dmi: Bits::x(2),
        }
    }
}

/// Die inputs: RESET_n and two channels (channel B is ignored by a single channel die).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinsIn {
    pub reset_n: Bits,
    pub ch: [ChanIn; 2],
}

impl Default for PinsIn {
    fn default() -> Self {
        PinsIn { reset_n: Bits::known(0), ch: [ChanIn::default(); 2] }
    }
}

/// The termination state of a pin group (JESD209-4E §4.41.2 Table 168, Figure 147): Hi-Z, leaving Hi-Z (between tODTon,min and tODTon,max
/// after the latency), on, turning off (between tODToff,min and tODToff,max).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OdtState {
    #[default]
    HiZ,
    TurningOn,
    On,
    TurningOff,
}

/// Outputs of one channel with output enables (the shell does `assign DQ = dq_oe ? dq : 'z` per bit).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChanOut {
    pub dq: Bits,
    pub dq_oe: u32,
    pub dqs_t: Bits,
    pub dqs_c: Bits,
    /// Per byte lane output enable of DQS_t/DQS_c.
    pub dqs_oe: u32,
    pub dmi: Bits,
    pub dmi_oe: u32,
    /// Effective DQ/DQS/DMI termination (ohms; 0 = off), per byte lane. Informational (not simulated electrically).
    pub rtt_dq: [u16; 2],
    /// Effective CA/CK/CS termination (ohms; 0 = off).
    pub rtt_ca: u16,
    /// Termination state of DQ/DMI and of DQS_t/DQS_c (the same for every byte lane). `rtt_dq` is the programmed resistance while the state
    /// is not Hi-Z, 0 in Hi-Z.
    pub odt_dq: OdtState,
    pub odt_dqs: OdtState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PinsOut {
    pub ch: [ChanOut; 2],
}
