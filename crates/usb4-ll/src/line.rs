// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The four-state lane / sideband pin model (README section 1) and the interface the Transport Layer sits on (README section 2).

use crate::gen4;

/// Link speed generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gen {
    G2,
    G3,
    G4,
}

impl Gen {
    /// `lclk` period of one line unit in ps (README section 1).
    pub fn tick_ps(self) -> u64 {
        match self {
            Gen::G2 | Gen::G3 => crate::t::TICK_G23_PS,
            Gen::G4 => crate::t::TICK_G4_PS,
        }
    }
    pub fn code(self) -> u8 {
        match self {
            Gen::G2 => 1,
            Gen::G3 => 2,
            Gen::G4 => 4,
        }
    }
    pub fn from_code(c: u8) -> Option<Gen> {
        match c {
            1 => Some(Gen::G2),
            2 => Some(Gen::G3),
            4 => Some(Gen::G4),
            _ => None,
        }
    }
}

/// Unit kind pin `k`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ei = 0,
    Lfps = 1,
    Blk = 2,
    Fec = 3,
    Set = 4,
    Raw = 5,
}

impl Kind {
    pub fn from_bits(b: u8) -> Option<Kind> {
        Some(match b {
            0 => Kind::Ei,
            1 => Kind::Lfps,
            2 => Kind::Blk,
            3 => Kind::Fec,
            4 => Kind::Set,
            5 => Kind::Raw,
            _ => return None,
        })
    }
}

/// One line unit of one lane and one direction. `unk` is true when any pin bit was `x` / `z` (a violation while `kind != Ei`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word {
    pub kind: Kind,
    /// Sync bits (Blk: 2 or 4 bits), `last` flag (Fec).
    pub s: u8,
    /// Payload, wire order (bit 0 = first bit), or 28 trits packed (`gen4::pack_set`).
    pub d: u128,
    pub first: bool,
    pub unk: bool,
}

impl Word {
    pub const EI: Word = Word { kind: Kind::Ei, s: 0, d: 0, first: false, unk: false };
    pub fn lfps(level: bool) -> Word {
        Word { kind: Kind::Lfps, s: 0, d: level as u128, first: false, unk: false }
    }
    pub fn blk(g: Gen, payload: u128, is_os: bool) -> Word {
        // sync bits: data block 01b / 0101b, ordered set 10b / 1010b (Figures 4-22, 4-23)
        let s = match (g, is_os) {
            (Gen::G2, false) => 0b01,
            (Gen::G2, true) => 0b10,
            (_, false) => 0b0101,
            (_, true) => 0b1010,
        };
        Word { kind: Kind::Blk, s, d: payload, first: false, unk: false }
    }
    pub fn fec(chunk: u64, last: bool, first: bool) -> Word {
        Word { kind: Kind::Fec, s: last as u8, d: chunk as u128, first, unk: false }
    }
    pub fn set(trits: &gen4::SetTrits, first: bool) -> Word {
        Word { kind: Kind::Set, s: 0, d: gen4::pack_set(trits) as u128, first, unk: false }
    }
    pub fn is_idle(&self) -> bool {
        self.kind == Kind::Ei
    }
    pub fn trits(&self) -> Option<gen4::SetTrits> {
        if self.kind != Kind::Set { None } else { gen4::unpack_set(self.d as u64) }
    }
}

/// All pins one USB4 Port drives (or sees): three lanes (Tx0 .. Tx2) and the sideband line. A `Port` has `n` lanes in use; the rest are `Word::EI`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pins {
    pub lane: [Word; 3],
    /// Sideband level (SBTX of the driver = SBRX of the receiver); `None` = x / z.
    pub sb: Option<bool>,
    /// Transmitter SSC active (an event of the electrical layer, not a waveform: README section 1).
    pub ssc: bool,
}

impl Pins {
    pub const IDLE: Pins = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
}

// ---- the Transport Layer interface (README section 2) ------------------------------------------------------------------------------------------------

/// The Transport Layer's view of a Link (USB4 4.2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Active,
    LowPower,
    Inactive,
}

/// Adapter states of 4.2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AdapterState {
    Disabled,
    Cld,
    Training,
    Cl0,
    Bonding,
    Cl0s,
    Cl1,
    Cl2,
}

/// Registers the Logical Layer consumes but does not own (Lane Adapter Configuration Capability, USB4 Port Capability, PORT_CS_19) and the objections.
#[derive(Clone, Debug)]
pub struct LlConfig {
    pub lane_disable: [bool; 2],
    pub cl0s_enable: bool,
    pub cl1_enable: bool,
    pub cl2_enable: bool,
    pub pm_secondary: bool,
    /// Target Link Width: false = two Single-Lane Links, true = Symmetric Link.
    pub target_symmetric: bool,
    pub lane_bonding: bool,
    /// Target Asymmetric Link: 0 symmetric, 1 three transmitters, 2 three receivers.
    pub target_asym: u8,
    pub start_asym_flow: bool,
    pub enable_gen4_recovery: bool,
    pub initiate_gen4_recovery: bool,
    /// Objections to CL1 / CL2 entry (4.2.1.6.3): any Transport Layer Packet pending, PCIe / DP / USB3 reasons, ...
    pub object_cl1: bool,
    pub object_cl2: bool,
}

impl Default for LlConfig {
    fn default() -> Self {
        LlConfig {
            lane_disable: [false; 2],
            cl0s_enable: false,
            cl1_enable: false,
            cl2_enable: false,
            pm_secondary: true,
            target_symmetric: true,
            lane_bonding: false,
            target_asym: 0,
            start_asym_flow: false,
            enable_gen4_recovery: true,
            initiate_gen4_recovery: false,
            object_cl1: false,
            object_cl2: false,
        }
    }
}

/// Logical Layer errors of Table 4-67.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LlErr {
    Ale,
    Ose,
    Te,
    Ebe,
    Dbe,
    Rde,
    Rst,
}

/// What the Logical Layer reports to the Transport Layer / Configuration Layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlEvent {
    HotPlug { lane: u8, upg: bool },
    ErrLink(LlErr),
    LinkRecovery,
    AsymLink,
    AdapterState { lane: u8, state: AdapterState },
    NegotiatedWidth { lanes: u8, asym: u8 },
}

/// The interface `crates/usb4` sits on. The Transport Layer hands over the bytes of its Packets in the order they are sent (B0 first, USB4 Figure 4-20); the Logical
/// Layer sends them at Gen 2 / Gen 3 as Symbols alternating between the lanes of a Symmetric Link (4.3.1.1) and at Gen 4 as one bit stream of 11-bit Data Symbols,
/// MSB first (4.3.2.2). Whenever no byte is queued the Logical Layer sends Idle Packets itself (`IDLE_PACKET`, 4.3.1.2 note), so the byte stream the Logical Layer
/// delivers on the other side is the sent bytes with Idle Packets in between, in order; the Transport Layer discards the Idle Packets.
pub trait LogicalLayer {
    /// Queue Transport Layer bytes for transmission.
    fn push_tx(&mut self, bytes: &[u8]);
    /// Take every Transport Layer byte received since the last call (Idle Packets included).
    fn take_rx(&mut self) -> Vec<u8>;
    fn link_state(&self) -> LinkState;
    /// Take the events (hot plug, link errors, recovery, adapter state changes) reported since the last call.
    fn drain_events(&mut self) -> Vec<LlEvent>;
}

/// The Idle Packet (USB4 Figure 4-21, 5.1.3.3.1): bytes B0 .. B3.
pub const IDLE_PACKET: [u8; 4] = [0x08, 0x01, 0x00, 0x11];
