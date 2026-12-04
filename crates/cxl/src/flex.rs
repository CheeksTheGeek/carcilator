// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flex Bus link training (CXL 4.0 6.4): the modified TS1/TS2 Ordered Set of the PCIe alternate protocol negotiation, the resolution of the two sides'
//! advertisements (Tables 6-12, 6-13, 6-14, Sync Header bypass, Retimer rules), a Downstream / Upstream Port negotiation state machine, and the rule checker.
//!
//! The PCIe LTSSM itself belongs to the PCIe stack; this module models the states Flex Bus touches (Configuration.Lanenum.Wait/Accept, Configuration.Complete,
//! Configuration.Idle, L0 at 2.5 GT/s, the speed change, SDS) as events.

use crate::mutation::{skip, th};
use crate::report::Reporter;
use crate::rules::Rule;

/// Bits of symbols 12 to 14 of the modified TS1/TS2 (Table 6-9 / 6-11), as one little-endian 24-bit value.
pub mod bits {
    pub const PCIE: u32 = 1 << 0;
    pub const IO: u32 = 1 << 1;
    pub const MEM: u32 = 1 << 2;
    pub const CACHE: u32 = 1 << 3;
    /// CXL 68B Flit and VH Capable/Enable (formerly "CXL 2.0 capable").
    pub const CXL68: u32 = 1 << 4;
    pub const STREAMLINED: u32 = 1 << 5;
    pub const MLD: u32 = 1 << 8;
    pub const SHB: u32 = 1 << 10;
    pub const LOPT: u32 = 1 << 11;
    pub const RT1: u32 = 1 << 12;
    pub const RT2: u32 = 1 << 14;
    pub const IO_THROTTLE: u32 = 1 << 15;
    pub const NOP_HINT_SHIFT: u32 = 16;
    pub const NOP_HINT_MASK: u32 = 3 << NOP_HINT_SHIFT;
    pub const PBR: u32 = 1 << 18;
    pub const RT3: u32 = 1 << 19;
    pub const RT4: u32 = 1 << 20;
    /// Reserved bits of the 24-bit field.
    pub const RESERVED: u32 = (1 << 6) | (1 << 7) | (1 << 9) | (1 << 13) | (7 << 21);
    /// The bits the Downstream Port decides in Phase 2 (the "enable" bits).
    pub const ENABLES: u32 = PCIE | IO | MEM | CACHE | CXL68 | STREAMLINED | MLD | SHB | LOPT | PBR;
}

/// Direction of a stream: `Dn` is Downstream Port to Upstream Port (host to device), `Up` the reverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Dir {
    Dn,
    Up,
}

impl Dir {
    pub fn other(self) -> Dir {
        match self {
            Dir::Dn => Dir::Up,
            Dir::Up => Dir::Dn,
        }
    }
    pub fn idx(self) -> usize {
        self as usize
    }
}

/// Alternate Protocol Negotiation Status encodings (symbols 8-9 bits [4:3]); 01b "not supported" is from CXL 4.0 6.4.1.2, 10b "supported" is defined here (PCIe Base).
pub const APN_REQUEST: u8 = 0;
pub const APN_NOT_SUPPORTED: u8 = 1;
pub const APN_SUPPORTED: u8 = 2;

pub const TS1_ID: u8 = 0x4A;
pub const TS2_ID: u8 = 0x45;
pub const COM: u8 = 0xBC;
pub const FLEX_VENDOR_ID: u16 = 0x1E98;

/// A 16-symbol modified TS1/TS2 as it is on the line: the raw symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModTs {
    pub sym: [u8; 16],
}

impl ModTs {
    /// Build a well-formed modified TS (`ts2`: TS2, else TS1).
    pub fn new(ts2: bool, apn_status: u8, common_clock: bool, flex: u32) -> ModTs {
        let mut s = [0u8; 16];
        s[0] = COM;
        s[5] = 0xC0;
        let id = if ts2 { TS2_ID } else { TS1_ID };
        s[6] = id;
        s[7] = id;
        s[8] = 0b010 | ((apn_status & 3) << 3);
        s[9] = common_clock as u8;
        s[10] = (FLEX_VENDOR_ID & 0xFF) as u8;
        s[11] = (FLEX_VENDOR_ID >> 8) as u8;
        s[12] = flex as u8;
        s[13] = (flex >> 8) as u8;
        s[14] = (flex >> 16) as u8;
        ModTs { sym: s }
    }
    pub fn is_ts2(&self) -> bool {
        self.sym[6] == TS2_ID
    }
    pub fn apn_status(&self) -> u8 {
        (self.sym[8] >> 3) & 3
    }
    pub fn common_clock(&self) -> bool {
        self.sym[9] & 1 != 0
    }
    /// Symbols 12 to 14 as a 24-bit value.
    pub fn flex(&self) -> u32 {
        self.sym[12] as u32 | (self.sym[13] as u32) << 8 | (self.sym[14] as u32) << 16
    }
    pub fn set_flex(&mut self, v: u32) {
        self.sym[12] = v as u8;
        self.sym[13] = (v >> 8) as u8;
        self.sym[14] = (v >> 16) as u8;
    }
    /// Rule CXL-FB1: the fixed fields of a Flex Bus modified TS.
    pub fn fixed_ok(&self) -> bool {
        self.sym[5] >> 6 == 0b11
            && self.sym[8] & 7 == 0b010
            && self.sym[8] >> 5 == 0
            && self.sym[10] as u16 | (self.sym[11] as u16) << 8 == FLEX_VENDOR_ID
    }
    /// Rule CXL-FB2: symbols 6 and 7 are the same TS1 or TS2 identifier.
    pub fn id_ok(&self) -> bool {
        self.sym[6] == self.sym[7] && (self.sym[6] == TS1_ID || self.sym[6] == TS2_ID)
    }
    /// The little-endian words of the 16 symbols (four 32-bit words), as the Flex Bus link interface carries an ordered set block.
    pub fn words(&self) -> [u32; 4] {
        let mut w = [0u32; 4];
        for (i, b) in self.sym.iter().enumerate() {
            w[i / 4] |= (*b as u32) << (8 * (i % 4));
        }
        w
    }
    pub fn from_words(w: [u32; 4]) -> ModTs {
        let mut s = [0u8; 16];
        for (i, b) in s.iter_mut().enumerate() {
            *b = (w[i / 4] >> (8 * (i % 4))) as u8;
        }
        ModTs { sym: s }
    }
}

/// How the flit mode was resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FlitMode {
    F68,
    Std256,
    Lopt256,
    Pbr256,
}

impl FlitMode {
    pub fn is_256(self) -> bool {
        self != FlitMode::F68
    }
}

/// The negotiated CXL mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub io: bool,
    pub mem: bool,
    pub cache: bool,
    pub flit: FlitMode,
    /// VH mode (false: RCD mode, CXL 1.1 style).
    pub vh: bool,
    pub mld: bool,
    pub shb: bool,
}

/// Why a negotiation did not end in CXL mode (maps to the rule whose resolution table decided it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    VhRcd,
    Streamlined,
    FlitTable,
    NoCxl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The link runs in PCIe mode.
    Pcie,
    /// CXL alternate protocol negotiation fails (the link stays PCIe or retrains).
    Fail(Why),
    Cxl(Mode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DpKind {
    HostVh,
    HostErch,
    SwitchDp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpKind {
    EndpointVh,
    EndpointErcd,
    SwitchUp,
}

/// What the Downstream Port knows besides the advertisements.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub dp: DpKind,
    pub up: UpKind,
    /// PCIe Flit mode was enabled during PCIe link training.
    pub pcie_flit: bool,
    /// The link trained at this power-on (false: a hot-add) - only the eRCD rows of Table 6-12 depend on it.
    pub initial_power_on: bool,
    /// Retimers present (0..4) and which of them are CXL aware (bit i = Retimer i+1); from Polling.Configuration TS2 and the Retimer CXL Aware bits of the received TS1.
    pub retimers: u8,
    pub retimer_aware: u8,
    /// Target speed in units of 0.1 GT/s of the link after the speed change (8 GT/s = 80).
    pub speed_x10: u16,
}

impl Default for Ctx {
    fn default() -> Self {
        Ctx { dp: DpKind::HostVh, up: UpKind::EndpointVh, pcie_flit: false, initial_power_on: true, retimers: 0, retimer_aware: 0, speed_x10: 320 }
    }
}

/// Sync Header bypass is allowed at 8, 16 and 32 GT/s only (Table 6-11 bit 10).
pub fn shb_speed_ok(speed_x10: u16) -> bool {
    matches!(speed_x10, 80 | 160 | 320)
}

/// Whether the Retimers present allow Sync Header bypass (CXL-FB12, CXL-FB20): every Retimer present CXL aware; Retimer3 / 4 awareness for three / four.
pub fn retimers_allow_shb(n: u8, aware: u8) -> (bool, bool) {
    // (ok for 1..2 retimers, ok for 3..4 retimers)
    let first = (0..n.min(2)).all(|i| aware & (1 << i) != 0);
    let fra = (2..n.min(4)).all(|i| aware & (1 << i) != 0);
    (first, fra)
}

/// The negotiation the Downstream Port performs: `dp` is its own Phase 1 advertisement, `up` the capabilities it captured from the Upstream Port.
/// `up_supports` is false if the Upstream Port answered 01b in the Alternate Protocol Negotiation Status field.
pub fn resolve(dp: u32, up: u32, up_supports: bool, ctx: &Ctx) -> Outcome {
    use bits::*;
    let dp_cxl = dp & (IO | MEM | CACHE | CXL68) != 0;
    if !dp_cxl || dp & PCIE != 0 && dp & (IO | MEM | CACHE | CXL68) == 0 {
        return Outcome::Pcie;
    }
    // Table 6-14: Streamlined Ports
    let (dp_s, up_s) = (dp & STREAMLINED != 0, up & STREAMLINED != 0);
    if !skip("CXL-FB18", 0) && !ctx.pcie_flit && (dp_s || up_s) {
        return Outcome::Fail(Why::Streamlined);
    }
    // Table 6-12: VH capable vs eRCD / eRCH
    let dp_vh = dp & CXL68 != 0;
    let up_vh = up & CXL68 != 0;
    let rcd = match (ctx.dp, ctx.up) {
        (DpKind::HostVh | DpKind::SwitchDp, UpKind::EndpointErcd) => {
            if ctx.initial_power_on {
                true
            } else {
                return Outcome::Fail(Why::VhRcd);
            }
        }
        (DpKind::HostErch, UpKind::SwitchUp) => return Outcome::Fail(Why::VhRcd),
        (DpKind::HostErch, _) => true,
        _ => false,
    };
    if !up_supports || up & (IO | MEM | CACHE | CXL68) == 0 {
        return Outcome::Fail(Why::NoCxl);
    }
    if !rcd && !(dp_vh && up_vh) {
        // a VH pair must advertise VH on both sides
        return Outcome::Fail(Why::VhRcd);
    }
    // Table 6-13
    let flit = if ctx.pcie_flit {
        if !(dp_vh && up_vh) {
            return Outcome::Fail(Why::FlitTable);
        }
        if dp & PBR != 0 && up & PBR != 0 {
            FlitMode::Pbr256
        } else if dp & LOPT != 0 && up & LOPT != 0 {
            FlitMode::Lopt256
        } else {
            FlitMode::Std256
        }
    } else {
        FlitMode::F68
    };
    let io = dp & up & IO != 0;
    let mem = dp & up & MEM != 0;
    let cache = dp & up & CACHE != 0;
    if !io {
        return Outcome::Fail(Why::NoCxl);
    }
    let (r12, r34) = retimers_allow_shb(ctx.retimers, ctx.retimer_aware);
    let shb = dp & up & SHB != 0
        && shb_speed_ok(ctx.speed_x10)
        && (ctx.retimers == 0 || (ctx.retimers <= 2 && r12) || (ctx.retimers > 2 && r12 && r34));
    Outcome::Cxl(Mode { io, mem, cache, flit, vh: !rcd, mld: dp & up & MLD != 0, shb })
}

/// The Flex Bus enable bits the Downstream Port sends in Phase 2 for an outcome.
pub fn phase2_bits(o: &Outcome) -> u32 {
    use bits::*;
    match o {
        Outcome::Pcie | Outcome::Fail(_) => PCIE,
        Outcome::Cxl(m) => {
            let mut b = IO;
            if m.mem {
                b |= MEM;
            }
            if m.cache {
                b |= CACHE;
            }
            if m.flit == FlitMode::F68 && m.vh {
                b |= CXL68;
            }
            if m.flit == FlitMode::Lopt256 {
                b |= LOPT;
            }
            if m.flit == FlitMode::Pbr256 {
                b |= PBR;
            }
            if m.mld {
                b |= MLD;
            }
            if m.shb {
                b |= SHB;
            }
            b
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// Negotiation state machine of one port
// ------------------------------------------------------------------------------------------------------------------------------

/// Fault knobs of the negotiation machines (fault runs and negative tests).
#[derive(Clone, Copy, Debug, Default)]
pub struct FlexFaults {
    /// The Downstream Port changes one Flex Bus enable bit (XOR mask) in its 9th modified TS2 of Phase 2.
    pub dp_ts2_flip: u32,
    /// The Upstream Port echoes this XOR mask in its Phase 2 TS2.
    pub up_echo_flip: u32,
    /// The Downstream Port ORs this into its Phase 2 enables (a wrong enable).
    pub dp_extra_enable: u32,
    /// The Downstream Port clears this from its Phase 2 enables.
    pub dp_clear_enable: u32,
    /// The Upstream Port sends a modified TS1 before the Downstream Port has.
    pub up_early: bool,
    /// The Downstream Port sends fewer than 16 Phase 2 TS2 (this many) before Configuration.Idle.
    pub dp_short_ts2: u8,
    /// The Upstream Port corrupts symbol 11 of its TS.
    pub up_bad_vendor: bool,
    /// The Downstream Port uses TS1 identifier 4Bh in symbol 7.
    pub dp_bad_id: bool,
    /// The Upstream Port answers "supported" even where it must answer 01b.
    pub up_force_supported: bool,
    /// Ignore a TS2 mismatch (go to Configuration.Idle although the echo differs).
    pub dp_ignore_mismatch: bool,
}

/// Phase of a negotiation machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Phase 1: TS1 exchange.
    One,
    /// Phase 2: TS2 exchange.
    Two,
    /// Configuration.Idle reached.
    Done,
    /// Negotiation failed; the LTSSM returns to Detect.
    Detect,
}

/// One port's negotiation machine; `step` is called once per received ordered set block with the TS received in that block (or `None`) and returns the TS to transmit.
#[derive(Clone, Debug)]
pub struct FlexPort {
    pub role: Dir,
    /// Role `Dn`: the Downstream Port. The own Phase 1 advertisement.
    pub caps: u32,
    pub ctx: Ctx,
    pub faults: FlexFaults,
    pub phase: Phase,
    pub common_clock: bool,
    /// Consecutive modified TS1 with APN status "supported" received (Downstream Port), captured on the first two.
    ts1_seen: u8,
    captured: Option<u32>,
    up_supports: bool,
    /// Phase 2 enables decided (Downstream Port) or received (Upstream Port).
    pub enables: Option<u32>,
    ts2_sent: u8,
    ts2_match: u8,
    /// Number of Phase 2 TS2 the Downstream Port sends before Configuration.Idle (16 by the rule).
    pub ts2_count: u8,
    /// Number of matching TS2 the Downstream Port needs (8 by the rule).
    pub match_count: u8,
    pub outcome: Option<Outcome>,
    /// Error logged in the DVSEC Flex Bus Port Status register (DP).
    pub logged_mismatch: bool,
}

impl FlexPort {
    pub fn new(role: Dir, caps: u32, ctx: Ctx) -> FlexPort {
        FlexPort {
            role,
            caps,
            ctx,
            faults: FlexFaults::default(),
            phase: Phase::One,
            common_clock: false,
            ts1_seen: 0,
            captured: None,
            up_supports: true,
            enables: None,
            ts2_sent: 0,
            ts2_match: 0,
            ts2_count: 16,
            match_count: 8,
            outcome: None,
            logged_mismatch: false,
        }
    }

    /// The capabilities an Upstream Port that does not support the requested protocol returns: status 01b.
    pub fn ts1(&self, apn: u8) -> ModTs {
        ModTs::new(false, apn, self.common_clock, self.caps)
    }

    fn make(&self, ts2: bool, apn: u8, flex: u32) -> ModTs {
        let mut t = ModTs::new(ts2, apn, self.common_clock, flex);
        if self.role == Dir::Up && self.faults.up_bad_vendor {
            t.sym[11] = 0x1E ^ 0x01;
        }
        if self.role == Dir::Dn && self.faults.dp_bad_id && !ts2 {
            t.sym[7] = 0x4B;
        }
        t
    }

    /// One block time: `rx` is the TS received, the result the TS to send (`None`: send nothing this time, the Upstream Port before the Downstream Port has spoken).
    pub fn step(&mut self, rx: Option<&ModTs>) -> Option<ModTs> {
        match self.role {
            Dir::Dn => self.step_dn(rx),
            Dir::Up => self.step_up(rx),
        }
    }

    fn step_dn(&mut self, rx: Option<&ModTs>) -> Option<ModTs> {
        match self.phase {
            Phase::One => {
                if let Some(t) = rx
                    && !t.is_ts2()
                    && t.fixed_ok()
                {
                    if t.apn_status() == APN_SUPPORTED || t.apn_status() == APN_NOT_SUPPORTED {
                        self.ts1_seen += 1;
                        self.up_supports = t.apn_status() == APN_SUPPORTED;
                        if self.ts1_seen >= 2 && self.captured.is_none() {
                            self.captured = Some(t.flex());
                        }
                    } else {
                        self.ts1_seen = 0;
                    }
                }
                if let Some(up) = self.captured {
                    let o = resolve(self.caps, up, self.up_supports, &self.ctx);
                    self.outcome = Some(o);
                    let mut en = phase2_bits(&o);
                    en |= self.faults.dp_extra_enable;
                    en &= !self.faults.dp_clear_enable;
                    self.enables = Some(en);
                    self.phase = Phase::Two;
                    return self.step_dn(None);
                }
                Some(self.make(false, APN_REQUEST, self.caps))
            }
            Phase::Two => {
                let en = self.enables.expect("enables");
                if let Some(t) = rx
                    && t.is_ts2()
                {
                    if t.flex() & bits::ENABLES == en & bits::ENABLES {
                        self.ts2_match += 1;
                    } else {
                        self.ts2_match = 0;
                    }
                }
                let mut flex = en;
                if self.ts2_sent == 8 && self.faults.dp_ts2_flip != 0 {
                    flex ^= self.faults.dp_ts2_flip;
                }
                let tx = self.make(true, APN_SUPPORTED, flex);
                self.ts2_sent = self.ts2_sent.saturating_add(1);
                let need = if self.faults.dp_short_ts2 != 0 { self.faults.dp_short_ts2 } else { self.ts2_count };
                if self.ts2_sent >= need && self.ts2_match >= self.match_count {
                    self.phase = Phase::Done;
                } else if self.ts2_sent >= need.saturating_add(40) && self.ts2_match < self.match_count && !self.faults.dp_ignore_mismatch {
                    self.logged_mismatch = true;
                    self.phase = Phase::Detect;
                } else if self.ts2_sent >= need.saturating_add(40) && self.faults.dp_ignore_mismatch {
                    self.phase = Phase::Done;
                }
                Some(tx)
            }
            _ => None,
        }
    }

    fn step_up(&mut self, rx: Option<&ModTs>) -> Option<ModTs> {
        match self.phase {
            Phase::One => {
                let seen = rx.is_some_and(|t| t.fixed_ok());
                if !seen && !self.faults.up_early {
                    return None;
                }
                let rx_ts2 = rx.is_some_and(|t| t.is_ts2());
                if rx_ts2 {
                    let t = rx.expect("ts");
                    self.enables = Some(t.flex() & bits::ENABLES);
                    self.phase = Phase::Two;
                    return self.step_up(rx);
                }
                let supports = self.up_supports_dp(rx);
                Some(self.make(false, if supports { APN_SUPPORTED } else { APN_NOT_SUPPORTED }, self.caps))
            }
            Phase::Two => {
                if let Some(t) = rx
                    && t.is_ts2()
                {
                    self.enables = Some(t.flex() & bits::ENABLES);
                    self.ts2_match += 1;
                }
                let en = self.enables.unwrap_or(0) ^ self.faults.up_echo_flip;
                let mut flex = en;
                // the advertisement-only bits are not part of the echo
                flex &= bits::ENABLES;
                self.ts2_sent = self.ts2_sent.saturating_add(1);
                if self.ts2_match >= 8 + 8 {
                    self.phase = Phase::Done;
                }
                Some(self.make(true, APN_SUPPORTED, flex))
            }
            _ => None,
        }
    }

    fn up_supports_dp(&self, rx: Option<&ModTs>) -> bool {
        // an Upstream Port bundled as Streamlined against a DP without PCIe Flit mode, or an Upstream Switch Port below a non-VH host, answers 01b
        let dp = rx.map(|t| t.flex()).unwrap_or(0);
        if self.faults.up_force_supported {
            return true;
        }
        if self.ctx.up == UpKind::SwitchUp && dp & bits::CXL68 == 0 && !self.ctx.pcie_flit {
            return false;
        }
        if self.caps & bits::STREAMLINED != 0 && !self.ctx.pcie_flit {
            return false;
        }
        true
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// Checker
// ------------------------------------------------------------------------------------------------------------------------------

/// What the monitor sees of link training.
#[derive(Clone, Copy, Debug)]
pub enum FlexEv {
    /// A modified TS in the given direction.
    Ts(Dir, ModTs),
    /// A TS2 stream ended with Configuration.Idle in this direction (the Downstream Port decided the negotiation is complete).
    ConfigIdle(Dir),
    /// The LTSSM went to Detect.
    Detect,
    /// The link is in L0 at this speed (units of 0.1 GT/s).
    L0(u16),
    /// The link upper layers were notified that the link is up.
    LinkUp,
    /// The first CXL block (SDS, flit with a CXL Protocol ID) was sent at this speed.
    CxlTraffic(Dir, u16),
    /// Retimer Present sampled (Polling.Configuration, Configuration.Complete) as (poll_n, cfg_n).
    RetimerSampled(u8, u8),
    /// Speed or width degraded to something that is (not) compatible with CXL.
    Degrade { compatible: bool },
    /// A flit went by on the line: `true` for CXL.io (payload or NOP with DLLP), `false` for anything else; ordered sets reset the sequence.
    Flit(Dir, bool, u16),
    /// An ordered set block went by (resets the CXL.io consecutive-flit tracker).
    OsBlock(Dir),
}

/// The link training checker (CXL-FB1 .. CXL-FB24).
#[derive(Debug)]
pub struct FlexChecker {
    pub ctx: Ctx,
    /// The Downstream Port's own Phase 1 advertisement.
    pub dp_caps: u32,
    pub r: Reporter,
    dn_started: bool,
    ts1_up_ok: u8,
    up_phase1: Option<u32>,
    up_supports: bool,
    up_all: u32,
    dn_ts2: Vec<u32>,
    up_ts2: Vec<u32>,
    enables: Option<u32>,
    outcome: Option<Outcome>,
    inconsistent_retimers: bool,
    expect_detect: bool,
    cxl_committed: bool,
    l0_speed: u16,
    degraded_incompatible: bool,
    renegotiating_check: bool,
    io_run: [u8; 2],
    io_window: [Vec<bool>; 2],
    up_throttle: bool,
}

impl FlexChecker {
    pub fn new(ctx: Ctx, dp_caps: u32) -> FlexChecker {
        FlexChecker {
            ctx,
            dp_caps,
            r: Reporter::new(),
            dn_started: false,
            ts1_up_ok: 0,
            up_phase1: None,
            up_supports: true,
            up_all: 0,
            dn_ts2: vec![],
            up_ts2: vec![],
            enables: None,
            outcome: None,
            inconsistent_retimers: false,
            expect_detect: false,
            cxl_committed: false,
            l0_speed: 0,
            degraded_incompatible: false,
            renegotiating_check: false,
            io_run: [0; 2],
            io_window: [vec![], vec![]],
            up_throttle: false,
        }
    }

    /// The negotiation outcome the checker derived (after Phase 2 was seen).
    pub fn outcome(&self) -> Option<Outcome> {
        self.outcome
    }

    pub fn feed(&mut self, ev: FlexEv) {
        match ev {
            FlexEv::Ts(d, t) => self.ts(d, &t),
            FlexEv::ConfigIdle(Dir::Dn) => self.config_idle(),
            FlexEv::ConfigIdle(Dir::Up) => {}
            FlexEv::Detect => {
                self.expect_detect = false;
                self.dn_ts2.clear();
                self.up_ts2.clear();
                self.cxl_committed = false;
                self.renegotiating_check = false;
                self.degraded_incompatible = false;
                self.dn_started = false;
                self.ts1_up_ok = 0;
                self.up_phase1 = None;
                self.enables = None;
            }
            FlexEv::L0(s) => {
                self.l0_speed = s;
                if self.cxl_committed {
                    self.renegotiating_check = true;
                }
            }
            FlexEv::LinkUp => {
                // CXL-FB13: committed to CXL, link up below 8 GT/s
                let below = (self.l0_speed < 80) as i64;
                self.r.chk(Rule::CxlSpeedFloor, !(self.cxl_committed && th("CXL-FB13", 0, below) != 0), || format!("link up at {} GT/s*10 after committing to CXL mode", self.l0_speed));
            }
            FlexEv::CxlTraffic(d, speed) => {
                self.r.chk(Rule::EnableAfterL0, !(self.cxl_committed && speed < 80), || format!("CXL traffic ({d:?}) at {speed} (x0.1 GT/s) before L0 at 8 GT/s"));
                if let Some(m) = self.enables {
                    // CXL-FB12: Sync Header bypass only at 8/16/32 GT/s
                    self.r.chk(Rule::SyncHeaderBypassRules, !(m & bits::SHB != 0 && !shb_speed_ok(speed) && speed >= 80), || format!("Sync Header bypass enabled at {speed} (x0.1 GT/s)"));
                }
                self.r.chk(Rule::DegradeKeepsMode, !self.degraded_incompatible, || "CXL traffic after an incompatible speed / width degrade without Detect".into());
            }
            FlexEv::RetimerSampled(poll, cfg) => {
                if poll != cfg {
                    self.inconsistent_retimers = true;
                    self.expect_detect = true;
                }
            }
            FlexEv::Degrade { compatible } => {
                if !compatible {
                    self.degraded_incompatible = true;
                }
            }
            FlexEv::OsBlock(d) => {
                self.io_run[d.idx()] = 0;
            }
            FlexEv::Flit(d, io, speed) => self.flit(d, io, speed),
        }
    }

    fn flit(&mut self, d: Dir, io: bool, speed: u16) {
        if d != Dir::Dn || !self.up_throttle {
            return;
        }
        let i = d.idx();
        if io {
            self.io_run[i] = self.io_run[i].saturating_add(1);
        } else {
            self.io_run[i] = 0;
        }
        self.io_window[i].push(io);
        if self.io_window[i].len() > 4 {
            self.io_window[i].remove(0);
        }
        let ioc = self.io_window[i].iter().filter(|x| **x).count();
        // 64 GT/s: no two consecutive CXL.io flits; 128 GT/s: at most one CXL.io flit in any four consecutive flits
        let bad64 = speed == 640 && self.io_run[i] as i64 >= th("CXL-FB21", 0, 2);
        let bad128 = speed == 1280 && ioc as i64 >= th("CXL-FB21", 1, 2);
        self.r.chk(Rule::IoThrottle, !(bad64 || bad128), || format!("consecutive CXL.io flits at {speed} (x0.1 GT/s) though the Upstream Port required throttling"));
    }

    fn ts(&mut self, d: Dir, t: &ModTs) {
        self.r.chk(Rule::TsFixedFields, t.fixed_ok(), || format!("{d:?} modified TS fixed fields wrong: symbols 5/8/10/11 = {:02X} {:02X} {:02X}{:02X}", t.sym[5], t.sym[8], t.sym[11], t.sym[10]));
        self.r.chk(Rule::TsIdentifier, t.id_ok(), || format!("{d:?} TS identifier symbols 6/7 = {:02X} {:02X}", t.sym[6], t.sym[7]));
        let f = t.flex();
        let nh = (f & bits::NOP_HINT_MASK) >> bits::NOP_HINT_SHIFT;
        self.r.chk(Rule::NopHintEncoding, nh != 2, || format!("{d:?} CXL NOP Hint Info uses the reserved encoding 10b"));
        match d {
            Dir::Dn => {
                self.dn_started = true;
                if t.is_ts2() {
                    self.dn_ts2.push(f);
                    self.phase2_dn(f);
                }
            }
            Dir::Up => {
                self.r.chk(Rule::UpRespondsAfterDp, self.dn_started, || "Upstream Port sent a modified TS before the Downstream Port".into());
                if f & bits::MLD != 0 {
                    self.r.chk(Rule::MldFromSwitchUp, self.ctx.up != UpKind::SwitchUp, || "Upstream Switch Port advertises Multi-Logical Device".into());
                }
                if t.is_ts2() {
                    self.up_ts2.push(f);
                } else {
                    if t.apn_status() == APN_SUPPORTED || t.apn_status() == APN_NOT_SUPPORTED {
                        self.ts1_up_ok += 1;
                        if self.ts1_up_ok >= 2 && self.up_phase1.is_none() {
                            self.up_phase1 = Some(f);
                            self.up_supports = t.apn_status() == APN_SUPPORTED;
                        }
                    } else {
                        self.ts1_up_ok = 0;
                    }
                    self.up_all |= f;
                    if f & bits::IO_THROTTLE != 0 {
                        self.up_throttle = true;
                    }
                }
            }
        }
    }

    fn phase2_dn(&mut self, f: u32) {
        use bits::*;
        let en = f & ENABLES;
        if self.enables.is_none() {
            self.enables = Some(en);
            self.r.chk(Rule::Phase1Capture, self.up_phase1.is_some(), || "Phase 2 started before two consecutive modified TS1 with a supporting status were received".into());
            self.cxl_committed = en & (IO | MEM | CACHE | CXL68) != 0;
            let before = self.r.v.len();
            // content rules on the enables
            self.r.chk(Rule::IoWithVh, !(en & CXL68 != 0 && en & IO == 0), || format!("enables {en:#x}: 68B/VH without CXL.io"));
            self.r.chk(Rule::PcieCxlExclusive, !(en & PCIE != 0 && en & (IO | MEM | CACHE | CXL68) != 0), || format!("enables {en:#x}: PCIe and CXL both enabled"));
            self.r.chk(Rule::No68WithFlit, !(en & CXL68 != 0 && self.ctx.pcie_flit), || format!("enables {en:#x}: 68B/VH with PCIe Flit mode enabled"));
            self.r.chk(Rule::PbrNeedsFlit, !(en & PBR != 0 && !self.ctx.pcie_flit), || format!("enables {en:#x}: PBR without PCIe Flit mode"));
            self.r.chk(Rule::LoptNeedsFlit, !(en & LOPT != 0 && !self.ctx.pcie_flit), || format!("enables {en:#x}: Latency-Optimized flit without PCIe Flit mode"));
            if en & SHB != 0 {
                let n = self.ctx.retimers;
                let aware = (self.up_all >> 12) & 1 | ((self.up_all >> 14) & 1) << 1 | ((self.up_all >> 19) & 1) << 2 | ((self.up_all >> 20) & 1) << 3;
                let (r12, r34) = retimers_allow_shb(n, aware as u8);
                self.r.chk(Rule::SyncHeaderBypassRules, n == 0 || r12 || n > 2, || format!("SHB enabled with {n} Retimers, aware mask {aware:#x}"));
                self.r.chk(Rule::FraRetimers, !(n > 2 && !(r12 && r34)), || format!("SHB enabled with {n} Retimers, aware mask {aware:#x}"));
                self.r.chk(Rule::RetimerPresenceConsistent, !self.inconsistent_retimers, || "SHB enabled after the Retimer Present samples disagreed".into());
            }
            // the resolution is judged only if the enables are well formed (a lower-level violation is not reported again as a wrong resolution)
            if self.r.v.len() == before && let Some(up) = self.up_phase1 {
                let o = resolve(self.dp_caps, up, self.up_supports, &self.ctx);
                self.outcome = Some(o);
                let want = phase2_bits(&o) & ENABLES;
                let rule = match o {
                    Outcome::Fail(Why::VhRcd) => Rule::VhRcdResolution,
                    Outcome::Fail(Why::Streamlined) => Rule::StreamlinedResolution,
                    _ => Rule::FlitModeResolution,
                };
                // a failed negotiation must not enable CXL; Fail(NoCxl) / Pcie resolve to PCIe mode
                let want = if matches!(o, Outcome::Fail(_)) { PCIE } else { want };
                // CXL-FB16: a switch Upstream Port below a non-VH host must have answered 01b
                if matches!(o, Outcome::Fail(Why::VhRcd)) && self.ctx.up == UpKind::SwitchUp && self.ctx.dp == DpKind::HostErch {
                    self.r.chk(Rule::EsrchStatus, !self.up_supports, || "Upstream Switch Port answered APN status 'supported' below an eRCH".into());
                }
                self.r.chk(rule, en == want, || format!("Phase 2 enables {en:#x}, the negotiation of {:#x} / {:#x} gives {want:#x} ({o:?})", self.dp_caps, up));
            }
        }
        // CXL-FB4: all Phase 2 TS2 carry the same enables
        let all_same = self.dn_ts2.iter().all(|x| x & ENABLES == self.dn_ts2[0] & ENABLES);
        self.r.chk(Rule::DpTs2Stable, all_same, || "Downstream Port changed its Flex Bus enable bits during Phase 2".into());
    }

    fn config_idle(&mut self) {
        let need = th("CXL-FB4", 0, 16) as usize;
        let n = self.dn_ts2.len();
        let last: &[u32] = if n >= need { &self.dn_ts2[n - need..] } else { &self.dn_ts2[..] };
        self.r.chk(Rule::DpTs2Stable, n >= need && last.iter().all(|x| *x == last[0]), || format!("Configuration.Idle after {n} modified TS2 (16 consecutive with identical bits required)"));
        let m = th("CXL-FB5", 0, 8) as usize;
        let u = self.up_ts2.len();
        let en = self.enables.unwrap_or(0) & bits::ENABLES;
        let ok = u >= m && self.up_ts2[u - m..].iter().all(|x| x & bits::ENABLES == en);
        self.r.chk(Rule::UpTs2Echo, ok, || format!("Configuration.Idle although the last {m} Upstream TS2 do not all echo the enables {en:#x}"));
        self.r.chk(Rule::RetimerPresenceConsistent, !self.expect_detect, || "Configuration.Idle after inconsistent Retimer Present samples (Detect required)".into());
    }

    /// Call when a modified TS appears after the link has been in L0 in CXL mode without a Detect in between.
    pub fn renegotiation_seen(&mut self) {
        self.r.chk(Rule::DegradeKeepsMode, !(self.cxl_committed && self.renegotiating_check), || "Flex Bus negotiation repeated after a speed / width change without Detect".into());
    }
}

/// Run a Downstream and an Upstream Port back to back through link training and feed everything to `chk`. Returns the number of block times used.
pub fn run_b2b(dp: &mut FlexPort, up: &mut FlexPort, chk: &mut FlexChecker, max: usize) -> usize {
    let mut dn_tx: Option<ModTs> = None;
    let mut up_tx: Option<ModTs> = None;
    for n in 0..max {
        // block time n: both ports transmit what they decided from the block before
        let rx_dp = up_tx.take();
        let rx_up = dn_tx.take();
        dn_tx = dp.step(rx_dp.as_ref());
        up_tx = up.step(rx_up.as_ref());
        if let Some(t) = dn_tx {
            chk.feed(FlexEv::Ts(Dir::Dn, t));
        }
        if let Some(t) = up_tx {
            chk.feed(FlexEv::Ts(Dir::Up, t));
        }
        match dp.phase {
            Phase::Done => {
                chk.feed(FlexEv::ConfigIdle(Dir::Dn));
                return n + 1;
            }
            Phase::Detect => {
                chk.feed(FlexEv::Detect);
                return n + 1;
            }
            _ => {}
        }
    }
    max
}
