// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link configuration, beats, per-channel drive bundles, opcode and parameter encodings (TileLink 1.8.0 tables 5.2, 5.3, 7.3, 7.5, 7.7, 8.3).

/// Channel A opcodes.
pub const A_PUT_FULL: u8 = 0;
pub const A_PUT_PARTIAL: u8 = 1;
pub const A_ARITH: u8 = 2;
pub const A_LOGIC: u8 = 3;
pub const A_GET: u8 = 4;
pub const A_INTENT: u8 = 5;
pub const A_ACQUIRE_BLOCK: u8 = 6;
pub const A_ACQUIRE_PERM: u8 = 7;
/// Channel B opcodes (same numbering as A, Probe in place of Acquire).
pub const B_PROBE_BLOCK: u8 = 6;
pub const B_PROBE_PERM: u8 = 7;
/// Channel C opcodes.
pub const C_ACCESS_ACK: u8 = 0;
pub const C_ACCESS_ACK_DATA: u8 = 1;
pub const C_HINT_ACK: u8 = 2;
pub const C_PROBE_ACK: u8 = 4;
pub const C_PROBE_ACK_DATA: u8 = 5;
pub const C_RELEASE: u8 = 6;
pub const C_RELEASE_DATA: u8 = 7;
/// Channel D opcodes.
pub const D_ACCESS_ACK: u8 = 0;
pub const D_ACCESS_ACK_DATA: u8 = 1;
pub const D_HINT_ACK: u8 = 2;
pub const D_GRANT: u8 = 4;
pub const D_GRANT_DATA: u8 = 5;
pub const D_RELEASE_ACK: u8 = 6;

/// `ArithmeticData` params (table 7.3) and `LogicalData` params (table 7.5).
pub const ARITH_MIN: u8 = 0;
pub const ARITH_MAX: u8 = 1;
pub const ARITH_MINU: u8 = 2;
pub const ARITH_MAXU: u8 = 3;
pub const ARITH_ADD: u8 = 4;
pub const LOGIC_XOR: u8 = 0;
pub const LOGIC_OR: u8 = 1;
pub const LOGIC_AND: u8 = 2;
pub const LOGIC_SWAP: u8 = 3;

/// Permissions transitions (table 8.3): Cap (toT, toB, toN), Grow (NtoB, NtoT, BtoT), Prune (TtoB, TtoN, BtoN), Report (TtoT, BtoB, NtoN).
pub const CAP_TOT: u8 = 0;
pub const CAP_TOB: u8 = 1;
pub const CAP_TON: u8 = 2;
pub const GROW_NTOB: u8 = 0;
pub const GROW_NTOT: u8 = 1;
pub const GROW_BTOT: u8 = 2;
pub const PRUNE_TTOB: u8 = 0;
pub const PRUNE_TTON: u8 = 1;
pub const PRUNE_BTON: u8 = 2;
pub const REPORT_TTOT: u8 = 3;
pub const REPORT_BTOB: u8 = 4;
pub const REPORT_NTON: u8 = 5;

/// Permissions of a cached copy: None, Branch (read), Trunk / Tip (read + write).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Perm {
    N,
    B,
    T,
}

impl Perm {
    /// (from, to) of a Grow / Prune / Report parameter (all three categories share the 3-bit field of channels A and C).
    pub fn grow(p: u8) -> Option<(Perm, Perm)> {
        match p {
            GROW_NTOB => Some((Perm::N, Perm::B)),
            GROW_NTOT => Some((Perm::N, Perm::T)),
            GROW_BTOT => Some((Perm::B, Perm::T)),
            _ => None,
        }
    }
    pub fn shrink_or_report(p: u8) -> Option<(Perm, Perm)> {
        match p {
            PRUNE_TTOB => Some((Perm::T, Perm::B)),
            PRUNE_TTON => Some((Perm::T, Perm::N)),
            PRUNE_BTON => Some((Perm::B, Perm::N)),
            REPORT_TTOT => Some((Perm::T, Perm::T)),
            REPORT_BTOB => Some((Perm::B, Perm::B)),
            REPORT_NTON => Some((Perm::N, Perm::N)),
            _ => None,
        }
    }
    pub fn cap(p: u8) -> Option<Perm> {
        match p {
            CAP_TOT => Some(Perm::T),
            CAP_TOB => Some(Perm::B),
            CAP_TON => Some(Perm::N),
            _ => None,
        }
    }
    pub fn cap_param(self) -> u8 {
        match self {
            Perm::T => CAP_TOT,
            Perm::B => CAP_TOB,
            Perm::N => CAP_TON,
        }
    }
    /// The Prune / Report parameter for a transition.
    pub fn transition(from: Perm, to: Perm) -> u8 {
        match (from, to) {
            (Perm::T, Perm::B) => PRUNE_TTOB,
            (Perm::T, Perm::N) => PRUNE_TTON,
            (Perm::B, Perm::N) => PRUNE_BTON,
            (Perm::T, Perm::T) => REPORT_TTOT,
            (Perm::B, Perm::B) => REPORT_BTOB,
            (Perm::N, Perm::N) => REPORT_NTON,
            _ => panic!("not a shrink or report transition: {from:?} -> {to:?}"),
        }
    }
}

/// Conformance level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ul,
    Uh,
    C,
}

/// The five channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Chan {
    A,
    B,
    C,
    D,
    E,
}

impl Chan {
    pub const ALL: [Chan; 5] = [Chan::A, Chan::B, Chan::C, Chan::D, Chan::E];
    pub fn idx(self) -> usize {
        self as usize
    }
}

/// Link configuration (table 3.3 parameters and conformance level).
#[derive(Clone, Debug)]
pub struct TlCfg {
    pub level: Level,
    /// `w`: data bus width in bytes (power of two).
    pub data_bytes: usize,
    /// `a`: address width.
    pub addr_bits: u32,
    /// `o`: source identifier width.
    pub source_bits: u32,
    /// `i`: sink identifier width (TL-C).
    pub sink_bits: u32,
    /// log2 of the largest message the link carries (TL-UL: log2 of the bus width).
    pub max_size: u8,
    /// log2 of the cache block (TL-C).
    pub block_log2: u8,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
    /// A link may carry several caching agents (behind a crossbar, TL 5.4): the agent of a source identifier is `source >> agent_shift`
    /// (32 or more: one agent per link). Permissions are tracked per (agent, block).
    pub agent_shift: u32,
}

impl TlCfg {
    pub fn new(level: Level, data_bytes: usize) -> Self {
        let log2w = data_bytes.trailing_zeros() as u8;
        TlCfg { level, data_bytes, addr_bits: 32, source_bits: 4, sink_bits: 3, max_size: if level == Level::Ul { log2w } else { 6.max(log2w) }, block_log2: 6, timeout: 0, agent_shift: 32 }
    }
    /// The caching agent behind the link that owns `source`.
    pub fn agent(&self, source: u32) -> u32 {
        if self.agent_shift >= 32 { 0 } else { source >> self.agent_shift }
    }
    pub fn log2w(&self) -> u8 {
        self.data_bytes.trailing_zeros() as u8
    }
    pub fn mask_all(&self) -> u128 {
        if self.data_bytes >= 128 { u128::MAX } else { (1u128 << self.data_bytes) - 1 }
    }
    /// Beats of a message of this size with data (1 for a message without).
    pub fn beats(&self, size: u8, with_data: bool) -> u32 {
        if !with_data { 1 } else { ((1u64 << size) / self.data_bytes as u64).max(1) as u32 }
    }
    /// The byte lanes an operation of `size` at `address` uses (section 4.6); all lanes when it spans the bus.
    pub fn active(&self, address: u64, size: u8) -> u128 {
        if size >= self.log2w() {
            return self.mask_all();
        }
        (((1u128 << (1u32 << size)) - 1) << (address & (self.data_bytes as u64 - 1))) & self.mask_all()
    }
}

/// One beat of any channel; the fields a channel does not have are ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub opcode: u8,
    pub param: u8,
    pub size: u8,
    pub source: u32,
    /// channel D / E
    pub sink: u32,
    pub address: u64,
    /// channels A, B
    pub mask: u128,
    pub data: Vec<u8>,
    pub corrupt: bool,
    /// channel D
    pub denied: bool,
}

/// What a sender drives on one channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Out {
    pub valid: bool,
    pub beat: Beat,
}

/// The signals the master interface drives: channels A, C, E and the ready of B, D.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MOut {
    pub a: Out,
    pub c: Out,
    pub e: Out,
    pub b_ready: bool,
    pub d_ready: bool,
}

/// The signals the slave interface drives: channels B, D and the ready of A, C, E.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SOut {
    pub b: Out,
    pub d: Out,
    pub a_ready: bool,
    pub c_ready: bool,
    pub e_ready: bool,
}

/// One channel as the checker sees it at an edge.
#[derive(Clone, Debug, Default)]
pub struct Ch {
    pub valid: bool,
    pub ready: bool,
    pub beat: Beat,
}

impl Ch {
    pub fn fire(&self) -> bool {
        self.valid && self.ready
    }
}

/// All five channels of a link at one edge.
#[derive(Clone, Debug, Default)]
pub struct Link {
    pub a: Ch,
    pub b: Ch,
    pub c: Ch,
    pub d: Ch,
    pub e: Ch,
}

impl Link {
    /// The pins of the link for the monitor-pin digest (`amba::trace`): a channel's beat only while it is valid.
    pub fn digest(&self) -> [(bool, bool, Option<&Beat>); 5] {
        [&self.a, &self.b, &self.c, &self.d, &self.e].map(|c| (c.valid, c.ready, if c.valid { Some(&c.beat) } else { None }))
    }

    pub fn of(m: &MOut, s: &SOut) -> Link {
        Link {
            a: Ch { valid: m.a.valid, ready: s.a_ready, beat: m.a.beat.clone() },
            b: Ch { valid: s.b.valid, ready: m.b_ready, beat: s.b.beat.clone() },
            c: Ch { valid: m.c.valid, ready: s.c_ready, beat: m.c.beat.clone() },
            d: Ch { valid: s.d.valid, ready: m.d_ready, beat: s.d.beat.clone() },
            e: Ch { valid: m.e.valid, ready: s.e_ready, beat: m.e.beat.clone() },
        }
    }
    pub fn ch(&self, c: Chan) -> &Ch {
        match c {
            Chan::A => &self.a,
            Chan::B => &self.b,
            Chan::C => &self.c,
            Chan::D => &self.d,
            Chan::E => &self.e,
        }
    }
}

/// X/Z flags per channel (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChX {
    pub valid: bool,
    pub ready: bool,
    /// control, mask, data, corrupt, denied of the beat
    pub payload: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TlXf {
    pub ch: [ChX; 5],
}

/// Does this message carry a data payload?
pub fn has_data(ch: Chan, opcode: u8) -> bool {
    match ch {
        Chan::A | Chan::B => matches!(opcode, A_PUT_FULL | A_PUT_PARTIAL | A_ARITH | A_LOGIC),
        Chan::C => matches!(opcode, C_ACCESS_ACK_DATA | C_PROBE_ACK_DATA | C_RELEASE_DATA),
        Chan::D => matches!(opcode, D_ACCESS_ACK_DATA | D_GRANT_DATA),
        Chan::E => false,
    }
}

/// Little-endian bytes of `v`.
pub fn to_bytes(v: u64, n: usize) -> Vec<u8> {
    (0..n).map(|i| if i < 8 { (v >> (8 * i)) as u8 } else { 0 }).collect()
}
