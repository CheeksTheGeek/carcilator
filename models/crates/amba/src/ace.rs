// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The ACE / ACE-Lite / ACE5-Lite protocol checker: every rule of `docs/ref/ace/rules.md` as a named [`Rule`] with its citation.
//!
//! The checker is **event based** and simulator independent. A monitor (or a model) reports the handshakes as they complete, tagged
//! with the manager index ([`Ev`]); the cycle number is supplied with each event and events of one cycle are reported in causal order.
//! Rules marked `bus` in the catalogue are decided from the handshakes alone: the checker keeps, per (manager, line), the *set of
//! states the line may be in* given the bus evidence, and flags contradictions (a WriteBack from a line that cannot be Dirty,
//! PassDirty from a clean line, ...). Rules marked `report` need [`Ev::Trans`], the cache-state report of a model or monitor that can
//! see the cache; they check the exact tables of H D4 / D5 and the single-writer / multiple-reader invariant. A `Trans` is reported
//! *after* the bus event that causes it (R last beat, B, CR) in the same cycle.
//!
//! Citations: `H` = IHI0022 Issue H.c (Part D), `E` = Issue E (Part C, identical tables), `L` = Issue L.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::types::{FIXED, INCR, WRAP};

/// One protocol rule. IDs, classes and sources are in `docs/ref/ace/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ReadCombReserved,
    WriteCombReserved,
    DomainVsMemType,
    LineShape,
    LineAttrs,
    OnceUniqueAttrs,
    WbWithinLine,
    BarrierFields,
    AwUniqueValue,
    LiteTxnSubset,
    LiteRespBits,
    RespCombo,
    RespBurstConst,
    NoDataSingleBeat,
    ExokayKind,
    ExokayNeedsLock,
    PosMonitor,
    DvmFields,
    DvmTwoPart,
    DvmDistribution,
    DvmCollect,
    DvmSyncComplete,
    RackTiming,
    WackTiming,
    AckUnexpected,
    AckMissing,
    AcReserved,
    SnoopBeforeAck,
    ResponseBeforeCr,
    CrUnexpected,
    CrCombo,
    CdMismatch,
    CdBeats,
    DirtyNoData,
    WasUniqueBad,
    WbFromClean,
    EvictStart,
    CmoStart,
    WriteUniqueStart,
    RespVsState,
    ReadEndState,
    SnoopEndState,
    WriteEndState,
    ReportMismatch,
    UniqueNotExclusive,
    TwoDirtyOwners,
    LocalTransition,
    PairOrder,
    PairFields,
    IdReuse,
    InnerDeprecated,
    BarrierNotSupported,
    StashShape,
    UnknownCtl,
    OutstandingAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ReadCombReserved, "REQ-1", "H D3.1.3 Table D3-7; E C3-7"),
    (Rule::WriteCombReserved, "REQ-2", "H D3.1.3 Table D3-8; E C3-8"),
    (Rule::DomainVsMemType, "REQ-3", "H D3.1.1 Tables D3-2, D3-3; E C3.1.1"),
    (Rule::LineShape, "REQ-4", "H D3.1.5, D3.1.6 Table D3-10; E C3-10, C3-11"),
    (Rule::LineAttrs, "REQ-5", "H D3.1.6 Table D3-10; E C3-11"),
    (Rule::OnceUniqueAttrs, "REQ-6", "H D3.1.6 Table D3-11; E C3-12"),
    (Rule::WbWithinLine, "REQ-7", "H D3.1.6 Table D3-12; E C3-13"),
    (Rule::BarrierFields, "REQ-8", "H D3.1.6 Table D3-13; E C3-14"),
    (Rule::AwUniqueValue, "REQ-9", "H D3.1.4 Table D3-9; E C3-9"),
    (Rule::LiteTxnSubset, "LITE-1", "H D11.2 Tables D11-1, D11-2; E C11-1, C11-2"),
    (Rule::LiteRespBits, "LITE-2", "H D11.1; E C11.1"),
    (Rule::RespCombo, "RSP-1", "H D3.2.1 Table D3-15, D6.4 Table D6-2; E C3-16, C6-2"),
    (Rule::RespBurstConst, "RSP-2", "H D3.2.1; E C3.2.1"),
    (Rule::NoDataSingleBeat, "RSP-3", "H D3.2.1; E C3.2.1"),
    (Rule::ExokayKind, "RSP-4", "H D3.2.1, D3.4; E C3.2, C3.4"),
    (Rule::ExokayNeedsLock, "EXC-1", "H A7.2.3, D9.2.1, D9.3; E C9.3"),
    (Rule::PosMonitor, "EXC-2", "H D9.3.1, D9.3.4; E C9.3.1"),
    (Rule::DvmFields, "DVM-1", "H D13.2.3 Table D13-2, D13.3.5 Table D13-10; E C12.2.3"),
    (Rule::DvmTwoPart, "DVM-2", "H D13.2.1 (two-part messages), D13.2.4; E C12.2.1"),
    (Rule::DvmDistribution, "DVM-3", "H D13.2.1 steps 2-3, D13.2.2 step 2; E C12.2.1"),
    (Rule::DvmCollect, "DVM-4", "H D13.2.1 steps 4-5, D13.2.5; E C12.2.1"),
    (Rule::DvmSyncComplete, "DVM-5", "H D13.2.2 steps 5-7; E C12.2.2"),
    (Rule::RackTiming, "ACK-1", "H D3.3 Table D3-16; E C3.3"),
    (Rule::WackTiming, "ACK-2", "H D3.5 Table D3-17; E C3.5"),
    (Rule::AckUnexpected, "ACK-3", "H D3.3, D3.5, D6.2.1; E C6.2.1"),
    (Rule::AckMissing, "ACK-4", "H D6.2.1; E C6.2.1"),
    (Rule::AcReserved, "SNP-1", "H D3.6.2 Table D3-19; E C3-20"),
    (Rule::SnoopBeforeAck, "SNP-2", "H D6.2; E C6.2"),
    (Rule::ResponseBeforeCr, "SNP-3", "H D6.2; E C6.2"),
    (Rule::CrUnexpected, "SNP-4", "H D3.7, D3.9; E C3.7, C3.9"),
    (Rule::CrCombo, "SNP-5", "H D3.7 Table D3-22, D5.3; E C3-23"),
    (Rule::CdMismatch, "SNP-6", "H D3.8, D5.2.1; E C3.8"),
    (Rule::CdBeats, "SNP-7", "H D3.8; E C3.8"),
    (Rule::DirtyNoData, "SNP-8", "H D5.2 Table D5-3; E C5-3"),
    (Rule::WasUniqueBad, "SNP-9", "H D3.7, D5.2.4; E C3.7, C5.2.4"),
    (Rule::WbFromClean, "ST-1", "H D4.3.3, Tables D4-24, D4-26; E C4.3.3"),
    (Rule::EvictStart, "ST-2", "H Tables D4-28, D4-29; E C4-28, C4-29"),
    (Rule::CmoStart, "ST-3", "H D4.3.4; E C4.3.4"),
    (Rule::WriteUniqueStart, "ST-4", "H Tables D4-22, D4-23; E C4-22, C4-23"),
    (Rule::RespVsState, "ST-5", "H D5.2, Table D5-5; E C5-5"),
    (Rule::ReadEndState, "ST-6", "H Tables D4-1 .. D4-19; E C4"),
    (Rule::SnoopEndState, "ST-7", "H Tables D5-4, D5-5, D5-7 .. D5-12; E C5"),
    (Rule::WriteEndState, "ST-8", "H Tables D4-20 .. D4-29; E C4"),
    (Rule::ReportMismatch, "ST-9", "H D4.4; E C4.4"),
    (Rule::UniqueNotExclusive, "ST-10", "H D1.2.3; E C1.2.3"),
    (Rule::TwoDirtyOwners, "ST-11", "H D1.2.3; E C1.2.3"),
    (Rule::LocalTransition, "ST-12", "H D4.3, D5.2; E C4.3, C5.2"),
    (Rule::PairOrder, "BAR-1", "H D8.4.1; E C8.4.1"),
    (Rule::PairFields, "BAR-2", "H D8.4.1; E C8.4.1"),
    (Rule::IdReuse, "BAR-3", "H D8.4.1; E C8.4.1"),
    (Rule::InnerDeprecated, "A5L-1", "H F5.1 Table F5-1"),
    (Rule::BarrierNotSupported, "A5L-2", "H F5.2; L Barrier_Transactions"),
    (Rule::StashShape, "A5L-3", "H E1.2.2 Table E1-4; L A7.2"),
    (Rule::UnknownCtl, "X-1", "PLAN.md D4 (defined here); H A3.2.1"),
    (Rule::OutstandingAtEnd, "SYS-1", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID (`docs/ref/ace/rules.md`), e.g. `"ST-6"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation.
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// cache states

/// ACE cache states (H D1.2.3 Table D1-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum St {
    I,
    UC,
    UD,
    SC,
    SD,
}

/// A set of cache states as a bit mask.
pub type Set = u8;

impl St {
    pub const ALL: [St; 5] = [St::I, St::UC, St::UD, St::SC, St::SD];
    pub fn bit(self) -> Set {
        1 << (self as u8)
    }
    pub fn valid(self) -> bool {
        self != St::I
    }
    pub fn unique(self) -> bool {
        matches!(self, St::UC | St::UD)
    }
    pub fn dirty(self) -> bool {
        matches!(self, St::UD | St::SD)
    }
}

/// Mask of several states.
pub fn set_of(states: &[St]) -> Set {
    states.iter().fold(0, |a, s| a | s.bit())
}
fn has(set: Set, s: St) -> bool {
    set & s.bit() != 0
}
fn states(set: Set) -> impl Iterator<Item = St> {
    St::ALL.into_iter().filter(move |s| has(set, *s))
}
const DIRTY: Set = 0b10100; // UD, SD
const UNIQUE: Set = 0b00110; // UC, UD

// ---------------------------------------------------------------------------------------------------------------------------------
// transaction kinds and encodings

/// Interface class of one manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Full ACE manager (cache, snoop channels, RACK / WACK).
    Ace,
    /// ACE-Lite (I/O coherent, no snoop channels, no acknowledge).
    Lite,
    /// ACE5-Lite: Lite plus stash opcodes; Inner Shareable deprecated; barriers optional.
    Ace5Lite,
}

/// A decoded transaction type (H Tables D3-7, D3-8, E1-4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    ReadNoSnoop,
    ReadOnce,
    ReadClean,
    ReadNotSharedDirty,
    ReadShared,
    ReadUnique,
    CleanUnique,
    MakeUnique,
    CleanShared,
    CleanInvalid,
    MakeInvalid,
    DvmComplete,
    DvmMessage,
    ReadBarrier,
    WriteNoSnoop,
    WriteUnique,
    WriteLineUnique,
    WriteClean,
    WriteBack,
    Evict,
    WriteEvict,
    WriteBarrier,
    WriteUniquePtlStash,
    WriteUniqueFullStash,
    StashOnceShared,
    StashOnceUnique,
}

impl Kind {
    pub fn is_barrier(self) -> bool {
        matches!(self, Kind::ReadBarrier | Kind::WriteBarrier)
    }
    /// Coherent or cache-maintenance group (the sequencing rules of H D6.2 apply).
    pub fn coherent_or_cmo(self) -> bool {
        use Kind::*;
        matches!(
            self,
            ReadOnce | ReadClean | ReadNotSharedDirty | ReadShared | ReadUnique | CleanUnique | MakeUnique | CleanShared | CleanInvalid | MakeInvalid | WriteUnique | WriteLineUnique
        )
    }
    /// One R transfer, no data (H D3.2.1).
    pub fn single_beat(self) -> bool {
        use Kind::*;
        matches!(self, CleanUnique | MakeUnique | CleanShared | CleanInvalid | MakeInvalid | ReadBarrier | DvmComplete | DvmMessage)
    }
    /// Cache-line-size transactions (H D3.1.6).
    pub fn line_sized(self) -> bool {
        use Kind::*;
        matches!(
            self,
            ReadClean | ReadNotSharedDirty | ReadShared | ReadUnique | CleanUnique | MakeUnique | CleanShared | CleanInvalid | MakeInvalid | WriteLineUnique | WriteEvict | Evict
        )
    }
    pub fn is_write(self) -> bool {
        use Kind::*;
        matches!(self, WriteNoSnoop | WriteUnique | WriteLineUnique | WriteClean | WriteBack | Evict | WriteEvict | WriteBarrier | WriteUniquePtlStash | WriteUniqueFullStash | StashOnceShared | StashOnceUnique)
    }
    /// Allowed in an ACE-Lite interface (H D11.2).
    pub fn lite_ok(self) -> bool {
        use Kind::*;
        matches!(self, ReadNoSnoop | ReadOnce | CleanShared | CleanInvalid | MakeInvalid | ReadBarrier | WriteNoSnoop | WriteUnique | WriteLineUnique | WriteBarrier)
    }
    pub fn is_stash(self) -> bool {
        use Kind::*;
        matches!(self, WriteUniquePtlStash | WriteUniqueFullStash | StashOnceShared | StashOnceUnique)
    }
}

/// Decode a read address: `ARBAR[0]`, `ARDOMAIN`, `ARSNOOP` (H Table D3-7). `None` = Reserved.
pub fn decode_read(bar0: bool, domain: u8, snoop: u8) -> Option<Kind> {
    use Kind::*;
    let shareable = domain == 1 || domain == 2;
    if bar0 {
        return (snoop == 0).then_some(ReadBarrier);
    }
    match snoop {
        0b0000 if domain == 0 || domain == 3 => Some(ReadNoSnoop),
        0b0000 if shareable => Some(ReadOnce),
        0b0001 if shareable => Some(ReadShared),
        0b0010 if shareable => Some(ReadClean),
        0b0011 if shareable => Some(ReadNotSharedDirty),
        0b0111 if shareable => Some(ReadUnique),
        0b1011 if shareable => Some(CleanUnique),
        0b1100 if shareable => Some(MakeUnique),
        0b1000 if domain != 3 => Some(CleanShared),
        0b1001 if domain != 3 => Some(CleanInvalid),
        0b1101 if domain != 3 => Some(MakeInvalid),
        0b1110 if shareable => Some(DvmComplete),
        0b1111 if shareable => Some(DvmMessage),
        _ => None,
    }
}

/// Decode a write address (H Table D3-8; stash opcodes H Table E1-4 on [`Class::Ace5Lite`], whose domain is checked by A5L-3).
pub fn decode_write(class: Class, bar0: bool, domain: u8, snoop: u8) -> Option<Kind> {
    use Kind::*;
    let shareable = domain == 1 || domain == 2;
    if bar0 {
        return (snoop == 0).then_some(WriteBarrier);
    }
    match snoop {
        0b000 if domain == 0 || domain == 3 => Some(WriteNoSnoop),
        0b000 if shareable => Some(WriteUnique),
        0b001 if shareable => Some(WriteLineUnique),
        0b010 if domain != 3 => Some(WriteClean),
        0b011 if domain != 3 => Some(WriteBack),
        0b100 if shareable => Some(Evict),
        0b101 if domain != 3 => Some(WriteEvict),
        0b1000 if class == Class::Ace5Lite => Some(WriteUniquePtlStash),
        0b1001 if class == Class::Ace5Lite => Some(WriteUniqueFullStash),
        0b1100 if class == Class::Ace5Lite => Some(StashOnceShared),
        0b1101 if class == Class::Ace5Lite => Some(StashOnceUnique),
        _ => None,
    }
}

/// Decode `ACSNOOP` (H Table D3-19).
pub fn decode_snoop(acsnoop: u8) -> Option<Kind> {
    use Kind::*;
    Some(match acsnoop {
        0b0000 => ReadOnce,
        0b0001 => ReadShared,
        0b0010 => ReadClean,
        0b0011 => ReadNotSharedDirty,
        0b0111 => ReadUnique,
        0b1000 => CleanShared,
        0b1001 => CleanInvalid,
        0b1101 => MakeInvalid,
        0b1110 => DvmComplete,
        0b1111 => DvmMessage,
        _ => return None,
    })
}

/// The `ACSNOOP` encoding of a snoop kind.
pub fn encode_snoop(k: Kind) -> u8 {
    use Kind::*;
    match k {
        ReadOnce => 0b0000,
        ReadShared => 0b0001,
        ReadClean => 0b0010,
        ReadNotSharedDirty => 0b0011,
        ReadUnique => 0b0111,
        CleanShared => 0b1000,
        CleanInvalid => 0b1001,
        MakeInvalid => 0b1101,
        DvmComplete => 0b1110,
        _ => 0b1111,
    }
}

/// `(ARBAR[0], ARDOMAIN, ARSNOOP)` of a read kind in a given domain (inverse of [`decode_read`]).
pub fn encode_read(k: Kind) -> (bool, u8) {
    use Kind::*;
    match k {
        ReadNoSnoop | ReadBarrier | ReadOnce => (k == ReadBarrier, 0),
        ReadShared => (false, 1),
        ReadClean => (false, 2),
        ReadNotSharedDirty => (false, 3),
        ReadUnique => (false, 7),
        CleanUnique => (false, 11),
        MakeUnique => (false, 12),
        CleanShared => (false, 8),
        CleanInvalid => (false, 9),
        MakeInvalid => (false, 13),
        DvmComplete => (false, 14),
        _ => (false, 15),
    }
}

/// `(AWBAR[0], AWSNOOP)` of a write kind.
pub fn encode_write(k: Kind) -> (bool, u8) {
    use Kind::*;
    match k {
        WriteNoSnoop | WriteUnique => (false, 0),
        WriteLineUnique => (false, 1),
        WriteClean => (false, 2),
        WriteBack => (false, 3),
        Evict => (false, 4),
        WriteEvict => (false, 5),
        WriteBarrier => (true, 0),
        WriteUniquePtlStash => (false, 8),
        WriteUniqueFullStash => (false, 9),
        StashOnceShared => (false, 12),
        _ => (false, 13),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// events

/// An address-channel handshake (AR or AW).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AReq {
    pub mgr: usize,
    pub write: bool,
    pub id: u32,
    pub addr: u64,
    /// `AxLEN`.
    pub len: u8,
    /// `AxSIZE` (log2 bytes).
    pub size: u8,
    pub burst: u8,
    pub lock: bool,
    pub cache: u8,
    pub prot: u8,
    pub domain: u8,
    /// `AxBAR[1:0]`.
    pub bar: u8,
    /// `ARSNOOP[3:0]` / `AWSNOOP`.
    pub snoop: u8,
    pub unique: bool,
}

/// Why a cache line changed state (cause of an [`Ev::Trans`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Completion of a read-channel transaction with its `RRESP[3:2]`.
    Read { kind: Kind, is_shared: bool, pass_dirty: bool },
    /// Completion of a write-channel transaction; `shareable` = the domain was Inner / Outer.
    Write { kind: Kind, shareable: bool },
    /// A snoop with the `CRRESP` the manager gave.
    Snoop { kind: Kind, resp: u8 },
    /// A store performed locally.
    Store,
    /// A clean line dropped silently.
    Drop,
}

/// One checker event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// AR / AW handshake.
    Req(AReq),
    /// R beat handshake; `resp` = `RRESP[3:0]`.
    R { mgr: usize, id: u32, last: bool, resp: u8 },
    /// B handshake; `resp` = `BRESP[1:0]`.
    B { mgr: usize, id: u32, resp: u8 },
    Rack { mgr: usize },
    Wack { mgr: usize },
    /// AC handshake.
    Ac { mgr: usize, addr: u64, snoop: u8 },
    /// CR handshake; `resp` = `CRRESP[4:0]`.
    Cr { mgr: usize, resp: u8 },
    /// CD beat handshake.
    Cd { mgr: usize, last: bool },
    /// An unknown (X / Z) bit on a valid / ready / acknowledge signal of port `mgr`, or on a field of a channel whose valid is set, in this cycle
    /// ([`Rule::UnknownCtl`]); `what` names the signal. The monitor treats the channel as idle for the cycle.
    Unknown { mgr: usize, what: String },
    /// Cache state report (optional).
    Trans { mgr: usize, addr: u64, from: St, to: St, why: Why },
}

/// Interface configuration.
#[derive(Clone, Debug)]
pub struct AceCfg {
    /// Class of each manager.
    pub classes: Vec<Class>,
    /// Data bus width in bytes (also the snoop data bus width).
    pub data_bytes: usize,
    /// Cache line size in bytes.
    pub line_bytes: usize,
    /// Managers support an external snoop filter (clean lines are never dropped silently): selects the legal end-state column.
    pub snoop_filter: bool,
    /// `Barrier_Transactions` of the ACE5-Lite managers.
    pub barriers: bool,
}

impl AceCfg {
    pub fn new(classes: Vec<Class>, data_bytes: usize, line_bytes: usize) -> Self {
        AceCfg { classes, data_bytes, line_bytes, snoop_filter: true, barriers: true }
    }
    fn size_log2(&self) -> u8 {
        self.data_bytes.trailing_zeros() as u8
    }
}

/// One reported violation.
#[derive(Clone, Debug)]
pub struct Violation {
    pub cycle: u64,
    pub rule: Rule,
    pub mgr: Option<usize>,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ACE {} {:?} ({}) at cycle {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle)?;
        if let Some(m) = self.mgr {
            write!(f, " mgr {m}")?;
        }
        write!(f, ": {}", self.msg)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the legality tables (transcribed from H D3 / D4 / D5)

/// Permitted (IsShared, PassDirty) pairs of a request (H Table D3-15 / D6-2).
pub fn resp_ok(kind: Kind, is_shared: bool, pass_dirty: bool) -> bool {
    use Kind::*;
    match (is_shared, pass_dirty) {
        (false, false) => true,
        (true, false) => matches!(kind, ReadOnce | ReadClean | ReadNotSharedDirty | ReadShared | CleanShared),
        (false, true) => matches!(kind, ReadNotSharedDirty | ReadShared | ReadUnique),
        (true, true) => kind == ReadShared,
    }
}

fn eq_class(kind: Kind) -> u8 {
    use Kind::*;
    match kind {
        ReadOnce => 0,
        ReadClean | ReadNotSharedDirty | ReadShared => 1,
        ReadUnique | CleanInvalid | MakeInvalid => 2,
        _ => 3, // CleanShared
    }
}

/// (initial, end, snoop classes permitted [RO, RC/RN/RS, RU/CI/MI, CS], PassDirty, IsShared) -- H Table D5-5.
const SNOOP_ROWS: &[(St, St, [bool; 4], bool, bool)] = &[
    (St::I, St::I, [true, true, true, true], false, false),
    (St::UC, St::I, [true, true, true, true], false, false),
    (St::UC, St::UC, [true, false, false, true], false, true),
    (St::UC, St::SC, [true, true, false, true], false, true),
    (St::UD, St::I, [true, true, true, true], true, false),
    (St::UD, St::UD, [true, false, false, false], false, true),
    (St::UD, St::SC, [true, true, false, true], true, true),
    (St::UD, St::SD, [true, true, false, false], false, true),
    (St::SC, St::I, [true, true, true, true], false, false),
    (St::SC, St::SC, [true, true, false, true], false, true),
    (St::SD, St::I, [true, true, true, true], true, false),
    (St::SD, St::SC, [true, true, false, true], true, true),
    (St::SD, St::SD, [true, true, false, false], false, true),
];

/// Permitted snoop end states for `(snoop kind, initial state, PassDirty, IsShared)` (H Table D5-5; MakeInvalid may also pass 0 from Dirty).
pub fn snoop_ends(kind: Kind, from: St, pass_dirty: bool, is_shared: bool) -> Set {
    let c = eq_class(kind);
    let mut out = 0;
    for &(i, e, cls, pd, is) in SNOOP_ROWS {
        if i != from || !cls[c as usize] || is != is_shared {
            continue;
        }
        let pd_ok = pd == pass_dirty || (kind == Kind::MakeInvalid && from.dirty() && !pass_dirty && e == St::I);
        if pd_ok {
            out |= e.bit();
        }
    }
    out
}

fn legal_from_exp(exp: St, sf: bool) -> Set {
    match (exp, sf) {
        (St::UC, true) => set_of(&[St::UC, St::SC]),
        (St::UC, false) => set_of(&[St::I, St::UC, St::SC]),
        (St::UD, _) => set_of(&[St::UD, St::SD]),
        (St::SC, true) => St::SC.bit(),
        (St::SC, false) => set_of(&[St::I, St::SC]),
        (St::SD, _) => St::SD.bit(),
        (St::I, _) => St::I.bit(),
    }
}

/// Legal end states of a read-channel transaction (H Tables D4-1 .. D4-19). Empty = the (start, response) pair is not in the tables.
pub fn read_ends(kind: Kind, from: St, is_shared: bool, pass_dirty: bool, sf: bool) -> Set {
    use Kind::*;
    let by_resp = |from: St| -> Option<St> {
        // allocating reads: expected end by response; a dirty start stays dirty and cannot receive PassDirty
        if from.dirty() {
            if pass_dirty {
                return None;
            }
            return Some(if is_shared { St::SD } else { St::UD });
        }
        Some(match (is_shared, pass_dirty) {
            (false, false) => St::UC,
            (false, true) => St::UD,
            (true, false) => St::SC,
            (true, true) => St::SD,
        })
    };
    let exp = match kind {
        ReadNoSnoop => {
            if is_shared || pass_dirty {
                None
            } else if from.dirty() {
                Some(St::UD)
            } else {
                return set_of(&[St::I, St::UC, St::SC]);
            }
        }
        ReadOnce => {
            if pass_dirty || (is_shared && from.unique()) {
                None
            } else if from == St::I {
                return St::I.bit();
            } else if is_shared {
                Some(from)
            } else {
                Some(match from {
                    St::SC => St::UC,
                    St::SD => St::UD,
                    s => s,
                })
            }
        }
        ReadClean => {
            if pass_dirty { None } else { by_resp(from) }
        }
        ReadNotSharedDirty => {
            if pass_dirty && is_shared {
                None
            } else {
                by_resp(from)
            }
        }
        ReadShared => by_resp(from),
        ReadUnique => {
            if is_shared {
                None
            } else {
                by_resp(from)
            }
        }
        CleanUnique => {
            if is_shared || pass_dirty {
                None
            } else {
                Some(match from {
                    St::I => return St::I.bit(),
                    St::UC | St::SC => St::UC,
                    _ => St::UD,
                })
            }
        }
        MakeUnique => {
            if is_shared || pass_dirty {
                None
            } else {
                return set_of(&[St::UD, St::SD]);
            }
        }
        CleanShared => {
            if pass_dirty || from.dirty() {
                None
            } else {
                match (from, is_shared) {
                    (St::I, _) => return St::I.bit(),
                    (St::UC, false) | (St::SC, false) => Some(St::UC),
                    (St::SC, true) => Some(St::SC),
                    _ => None,
                }
            }
        }
        CleanInvalid | MakeInvalid => {
            if is_shared || pass_dirty || from != St::I {
                None
            } else {
                return St::I.bit();
            }
        }
        _ => None,
    };
    exp.map_or(0, |e| legal_from_exp(e, sf))
}

/// Legal end states of a write-channel transaction (H Tables D4-20 .. D4-29). Empty = illegal start.
pub fn write_ends(kind: Kind, from: St, sf: bool, shareable: bool) -> Set {
    use Kind::*;
    let a = set_of(&[St::I, St::UC, St::SC]);
    match kind {
        WriteNoSnoop => a,
        WriteUnique | WriteLineUnique => match from {
            St::I => St::I.bit(),
            St::UC | St::SC => {
                if sf {
                    St::SC.bit()
                } else {
                    set_of(&[St::I, St::SC])
                }
            }
            _ => 0,
        },
        WriteBack => match (from, shareable, sf) {
            (St::UD, true, true) | (St::SD, true, true) => St::I.bit(),
            (St::UD, true, false) => a,
            (St::SD, true, false) => set_of(&[St::I, St::SC]),
            (St::UD, false, _) | (St::SD, false, _) => a,
            _ => 0,
        },
        WriteClean => match (from, shareable, sf) {
            (St::UD, true, true) => set_of(&[St::UC, St::SC]),
            (St::UD, true, false) => a,
            (St::SD, true, true) => St::SC.bit(),
            (St::SD, true, false) => set_of(&[St::I, St::SC]),
            (St::UD, false, _) | (St::SD, false, _) => a,
            _ => 0,
        },
        WriteEvict => {
            if from == St::UC {
                St::I.bit()
            } else {
                0
            }
        }
        Evict => {
            if matches!(from, St::UC | St::SC) {
                St::I.bit()
            } else {
                0
            }
        }
        _ => from.bit(),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker

#[derive(Clone, Debug)]
struct Txn {
    /// `AxLOCK`, and for an Exclusive CleanUnique whether the PoS exclusive monitor makes it pass.
    lock: bool,
    xexpect: Option<bool>,
    id: u32,
    kind: Kind,
    line: u64,
    shareable: bool,
    first_resp: Option<u8>,
    started: bool,
    done: bool,
}

/// A DVM message transaction in flight: where it came from, its payload, the recipients (ACE managers but the originator), the ones that saw the AC / answered the CR.
#[derive(Clone, Debug)]
struct DvmRec {
    seq: u64,
    origin: usize,
    id: u32,
    addr: u64,
    sync: bool,
    targets: u32,
    acs: u32,
    crs: u32,
    done: bool,
}

/// A DVM Sync that was answered: the recipients, the ones that saw it on AC, the ones that issued their DVM Complete.
#[derive(Clone, Debug)]
struct SyncRec {
    /// The `seq` of the DVM request of the Sync (the key of the per-Manager queues of Syncs waiting for their DVM Complete).
    seq: u64,
    origin: usize,
    recips: u32,
    acs: u32,
    completes: u32,
}

#[derive(Clone, Debug)]
struct Ack {
    line: u64,
    coherent: bool,
    done_cycle: Option<u64>,
    done_seq: u64,
}

#[derive(Clone, Debug)]
struct Snp {
    line: u64,
    kind: Option<Kind>,
    cr: Option<u8>,
    cd_beats: u32,
    cd_done: bool,
    /// The DVM message transaction this snoop distributes.
    dvm: Option<u64>,
}

#[derive(Clone, Debug, Default)]
struct Mgr {
    rd: Vec<Txn>,
    wr: Vec<Txn>,
    racks: Vec<Ack>,
    wacks: Vec<Ack>,
    snoops: VecDeque<Snp>,
    rbar: VecDeque<(u32, u8, u8, u8)>,
    wbar: VecDeque<(u32, u8, u8, u8)>,
    bar_ids: BTreeMap<u32, u32>,
    plain_ids: BTreeMap<u32, u32>,
}

/// The ACE protocol checker. Feed it [`Ev`] events; read [`Checker::violations`].
pub struct Checker {
    cfg: AceCfg,
    cycle: u64,
    m: Vec<Mgr>,
    possible: BTreeMap<(usize, u64), Set>,
    reported: BTreeMap<(usize, u64), St>,
    seq: u64,
    /// The minimum PoS exclusive monitor (H D9.3.1): per Manager, a registered Exclusive sequence.
    pos_reg: Vec<bool>,
    /// DVM: the next AR request of a Manager must be the second part of this message (ID); the DVM message transactions in flight; the Syncs waiting for Completes.
    dvm_part2: Vec<Option<u32>>,
    dvm: Vec<DvmRec>,
    dvm_syncs: Vec<SyncRec>,
    /// Per Manager: the Syncs that reached it on AC and that it has not completed yet, in the order of their AC handshakes at it.
    sync_q: Vec<std::collections::VecDeque<u64>>,
    dvm_seq: u64,
    /// Every event with its cycle, in order, when a test or a replay driver switches it on (`Some`).
    pub tap: Option<Vec<(u64, Ev)>>,
    pub violations: Vec<Violation>,
    /// Number of events accepted per kind (for coverage assertions).
    pub counts: BTreeMap<&'static str, u64>,
}

impl Checker {
    pub fn new(cfg: AceCfg) -> Self {
        let n = cfg.classes.len();
        Checker { cfg, cycle: 0, m: vec![Mgr::default(); n], possible: BTreeMap::new(), reported: BTreeMap::new(), seq: 0, pos_reg: vec![false; n], dvm_part2: vec![None; n], dvm: Vec::new(), dvm_syncs: Vec::new(), sync_q: vec![Default::default(); n], dvm_seq: 0, violations: Vec::new(), tap: None, counts: BTreeMap::new() }
    }
    pub fn cfg(&self) -> &AceCfg {
        &self.cfg
    }
    pub fn fired(&self, r: Rule) -> bool {
        self.violations.iter().any(|v| v.rule == r)
    }
    pub fn fired_count(&self, r: Rule) -> usize {
        self.violations.iter().filter(|v| v.rule == r).count()
    }
    #[cfg_attr(feature = "mutation", track_caller)]
    fn viol(&mut self, rule: Rule, mgr: Option<usize>, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(Violation { cycle: self.cycle, rule, mgr, msg });
    }
    fn line_of(&self, addr: u64) -> u64 {
        addr / self.cfg.line_bytes as u64
    }
    fn pset(&self, mgr: usize, line: u64) -> Set {
        self.possible.get(&(mgr, line)).copied().unwrap_or(St::I.bit())
    }
    fn set_possible(&mut self, mgr: usize, line: u64, mut s: Set) {
        if has(s, St::UC) {
            s |= St::UD.bit(); // a local store makes UC dirty without a bus event
        }
        self.possible.insert((mgr, line), s);
    }
    fn bump(&mut self, k: &'static str) {
        *self.counts.entry(k).or_insert(0) += 1;
    }

    /// Report one event at `cycle`.
    pub fn event(&mut self, cycle: u64, ev: Ev) {
        if let Some(t) = &mut self.tap {
            t.push((cycle, ev.clone()));
        }
        self.cycle = cycle;
        match ev {
            Ev::Req(r) => self.on_req(r),
            Ev::R { mgr, id, last, resp } => self.on_r(mgr, id, last, resp),
            Ev::B { mgr, id, resp } => self.on_b(mgr, id, resp),
            Ev::Rack { mgr } => self.on_ack(mgr, false),
            Ev::Wack { mgr } => self.on_ack(mgr, true),
            Ev::Ac { mgr, addr, snoop } => self.on_ac(mgr, addr, snoop),
            Ev::Cr { mgr, resp } => self.on_cr(mgr, resp),
            Ev::Cd { mgr, last } => self.on_cd(mgr, last),
            Ev::Trans { mgr, addr, from, to, why } => self.on_trans(mgr, addr, from, to, why),
            Ev::Unknown { mgr, what } => self.viol(Rule::UnknownCtl, Some(mgr), format!("unknown value on {what}")),
        }
    }

    /// DVM-1: a DVM request is a single INCR beat of the bus width, Modifiable Non-cacheable, normal access (`ARLOCK` / `ARBAR[0]` 0), and a DVM Complete has address 0; a
    /// message has a defined type in `ARADDR[14:12]` (H D13.2.3 Table D13-2, D13.3.5 Table D13-10).
    fn check_dvm_fields(&mut self, mgr: usize, r: &AReq, kind: Kind, second: bool) {
        let mut bad = Vec::new();
        if r.burst != INCR || r.len != 0 || (1usize << r.size) != self.cfg.data_bytes {
            bad.push(format!("burst {} len {} size {}", r.burst, r.len, r.size));
        }
        if r.cache != 0b0010 {
            bad.push(format!("ARCACHE {:#x}, must be Modifiable Non-cacheable (0b0010)", r.cache));
        }
        if r.lock || r.bar & 1 != 0 {
            bad.push("ARLOCK / ARBAR[0] set".to_string());
        }
        if kind == Kind::DvmComplete && r.addr != 0 {
            bad.push(format!("DVM Complete with ARADDR {:#x}", r.addr));
        }
        // the second part of a two-part message carries address bits, not a type (Table D13-11)
        if kind == Kind::DvmMessage && !second && matches!((r.addr >> 12) & 7, 5 | 7) {
            bad.push(format!("reserved message type {}", (r.addr >> 12) & 7));
        }
        if !bad.is_empty() {
            self.viol(Rule::DvmFields, Some(mgr), format!("{kind:?}: {}", bad.join("; ")));
        }
    }

    /// The request side of DVM: DVM-1, the two-part rule (DVM-2), the distribution record, the DVM Complete of a recipient of a Sync (DVM-5).
    fn dvm_on_req(&mut self, mgr: usize, r: &AReq, kind: Kind) {
        let is_dvm = matches!(kind, Kind::DvmMessage | Kind::DvmComplete);
        let expect = self.dvm_part2[mgr].take();
        let mut second = false;
        if let Some(id) = expect {
            if kind == Kind::DvmMessage && r.id == id {
                second = true;
            } else {
                self.viol(Rule::DvmTwoPart, Some(mgr), format!("the second part of a DVM message (ID {id:#x}) must follow its first part, got {kind:?} ID {:#x}", r.id));
            }
        }
        if !is_dvm {
            return;
        }
        self.check_dvm_fields(mgr, r, kind, second);
        match kind {
            Kind::DvmMessage => {
                if !second && r.addr & 1 != 0 {
                    self.dvm_part2[mgr] = Some(r.id);
                }
                let targets = (0..self.m.len()).filter(|&o| o != mgr && self.cfg.classes[o] == Class::Ace).fold(0u32, |m, o| m | 1 << o);
                self.dvm_seq += 1;
                let sync = !second && (r.addr >> 12) & 7 == 4;
                self.dvm.push(DvmRec { seq: self.dvm_seq, origin: mgr, id: r.id, addr: r.addr, sync, targets, acs: 0, crs: 0, done: false });
                if sync && targets == 0 {
                    // a Sync with no participating component (H D13.2.2 step 7, E C12.3.2 step 7: "when it has received a DVM Complete from each participating
                    // component" holds for the empty set): no AC handshake will record it, yet the interconnect owes the initiator its DVM Complete at once
                    self.dvm_syncs.push(SyncRec { seq: self.dvm_seq, origin: mgr, recips: 0, acs: 0, completes: 0 });
                }
            }
            _ => {
                // DVM-5: the DVM Complete of a recipient follows the Sync's AC handshake at that Manager. A Complete names no Sync (E C12.2: a component only counts the
                // Completes it owes), so the Syncs of one Manager are completed in the order they reached it, whichever Syncs of other initiators overlap
                let waiting = self.dvm_syncs.iter().any(|s| s.recips >> mgr & 1 != 0 && s.completes >> mgr & 1 == 0);
                match self.sync_q[mgr].pop_front() {
                    Some(seq) => {
                        if let Some(s) = self.dvm_syncs.iter_mut().find(|s| s.seq == seq) {
                            s.completes |= 1 << mgr;
                        }
                    }
                    None if waiting => {
                        self.viol(Rule::DvmSyncComplete, Some(mgr), "DVM Complete before the Sync's AC handshake at this Manager".to_string());
                    }
                    None => self.viol(Rule::DvmSyncComplete, Some(mgr), format!("DVM Complete with no DVM Sync to complete {:?}", self.dvm_syncs)),
                }
            }
        }
    }

    /// DVM-3: a DVM message on AC belongs to a request of another Manager, carries its payload, goes to a recipient once.
    fn dvm_on_ac(&mut self, mgr: usize, addr: u64) -> Option<u64> {
        let hit = self.dvm.iter().position(|r| !r.done && r.targets >> mgr & 1 != 0 && r.acs >> mgr & 1 == 0 && r.addr == addr);
        if let Some(i) = hit {
            self.dvm[i].acs |= 1 << mgr;
            if self.dvm[i].sync {
                let (origin, recips) = (self.dvm[i].origin, self.dvm[i].targets);
                let id = self.dvm[i].seq;
                if let Some(s) = self.dvm_syncs.iter_mut().find(|s| s.origin == origin && s.recips == recips && s.acs >> mgr & 1 == 0 && id > 0) {
                    s.acs |= 1 << mgr;
                } else {
                    self.dvm_syncs.push(SyncRec { seq: id, origin, recips, acs: 1 << mgr, completes: 0 });
                }
                self.sync_q[mgr].push_back(id);
            }
            return Some(self.dvm[i].seq);
        }
        let why = if self.dvm.iter().any(|r| !r.done && r.origin == mgr && r.addr == addr) {
            "sent back to the Manager that issued it"
        } else if self.dvm.iter().any(|r| !r.done && r.targets >> mgr & 1 != 0 && r.acs >> mgr & 1 == 0) {
            "its payload differs from the request it distributes"
        } else {
            "it distributes no DVM request"
        };
        self.viol(Rule::DvmDistribution, Some(mgr), format!("DVM message on AC (ACADDR {addr:#x}): {why}"));
        None
    }

    /// DVM-5: the DVM Complete on the AC channel of the initiating Manager follows a DVM Complete of every recipient of its Sync.
    fn dvm_on_complete_ac(&mut self, mgr: usize, addr: u64) {
        if addr != 0 {
            self.viol(Rule::DvmFields, Some(mgr), format!("DVM Complete on AC with ACADDR {addr:#x}"));
        }
        match self.dvm_syncs.iter().position(|s| s.origin == mgr) {
            Some(i) => {
                let s = self.dvm_syncs.remove(i);
                if s.completes != s.recips {
                    self.viol(Rule::DvmSyncComplete, Some(mgr), format!("DVM Complete to the initiator with Completes {:#b} of recipients {:#b}", s.completes, s.recips));
                }
            }
            None => self.viol(Rule::DvmSyncComplete, Some(mgr), "DVM Complete on AC for no DVM Sync".to_string()),
        }
    }

    /// DVM-4: the R response of a DVM message is given after every recipient saw it on AC and answered on CR.
    fn dvm_on_r(&mut self, mgr: usize, id: u32) {
        let Some(i) = self.dvm.iter().position(|r| !r.done && r.origin == mgr && r.id == id) else { return };
        let (acs, crs, targets) = (self.dvm[i].acs, self.dvm[i].crs, self.dvm[i].targets);
        if acs != targets || crs != targets {
            self.viol(Rule::DvmCollect, Some(mgr), format!("DVM response before the AC / CR of every recipient (recipients {targets:#b}, AC {acs:#b}, CR {crs:#b})"));
        }
        self.dvm[i].done = true;
    }

    fn on_req(&mut self, r: AReq) {
        let mgr = r.mgr;
        let class = self.cfg.classes[mgr];
        let bar0 = r.bar & 1 != 0;
        let kind = if r.write { decode_write(class, bar0, r.domain, r.snoop) } else { decode_read(bar0, r.domain, r.snoop) };
        let Some(kind) = kind else {
            let rule = if r.write { Rule::WriteCombReserved } else { Rule::ReadCombReserved };
            self.viol(rule, Some(mgr), format!("reserved combination bar={} domain={} snoop={:#x}", r.bar, r.domain, r.snoop));
            return;
        };
        self.bump(kind_name(kind));
        self.dvm_on_req(mgr, &r, kind);
        let bus = self.cfg.data_bytes as u64;
        let line_bytes = self.cfg.line_bytes as u64;
        let beats = u64::from(r.len) + 1;
        let size_ok = u32::from(r.size) == u32::from(self.cfg.size_log2());
        let line = self.line_of(r.addr);

        // class rules
        if class != Class::Ace && !kind.lite_ok() && !(class == Class::Ace5Lite && kind.is_stash()) {
            self.viol(Rule::LiteTxnSubset, Some(mgr), format!("{kind:?} on an ACE-Lite interface"));
        }
        if class == Class::Ace5Lite {
            if r.domain == 1 {
                self.viol(Rule::InnerDeprecated, Some(mgr), format!("{kind:?} uses Inner Shareable"));
            }
            if kind.is_barrier() && !self.cfg.barriers {
                self.viol(Rule::BarrierNotSupported, Some(mgr), "barrier without Barrier_Transactions".to_string());
            }
        }
        if kind.is_stash() {
            let dom_ok = match kind {
                Kind::WriteUniquePtlStash | Kind::WriteUniqueFullStash => r.domain == 1 || r.domain == 2,
                _ => r.domain <= 2,
            };
            let shape_ok = kind == Kind::WriteUniquePtlStash || (beats * bus == line_bytes && size_ok);
            if !dom_ok || r.cache & 2 == 0 || r.lock || bar0 || !shape_ok {
                self.viol(Rule::StashShape, Some(mgr), format!("{kind:?} domain={} cache={:#x} len={}", r.domain, r.cache, r.len));
            }
        }

        // memory type / domain
        if !kind.is_barrier() {
            let device = r.cache & 2 == 0;
            let cacheable = r.cache >> 2 != 0;
            if (device && r.domain != 3) || (cacheable && r.domain == 3) {
                self.viol(Rule::DomainVsMemType, Some(mgr), format!("{kind:?} cache={:#x} domain={}", r.cache, r.domain));
            }
        }

        // shape rules
        if kind.line_sized() {
            let shape = matches!(beats, 1 | 2 | 4 | 8 | 16)
                && size_ok
                && beats * bus == line_bytes
                && r.burst != FIXED
                && ((r.burst == INCR && r.addr.is_multiple_of(line_bytes)) || (r.burst == WRAP && r.addr.is_multiple_of(bus)));
            if !shape {
                self.viol(Rule::LineShape, Some(mgr), format!("{kind:?} len={} size={} burst={} addr={:#x}", r.len, r.size, r.burst, r.addr));
            }
            let dom_ok = if matches!(kind, Kind::CleanShared | Kind::CleanInvalid | Kind::MakeInvalid | Kind::WriteEvict) { r.domain <= 2 } else { r.domain == 1 || r.domain == 2 };
            let lock_ok = !r.lock || matches!(kind, Kind::ReadClean | Kind::ReadShared | Kind::CleanUnique);
            if r.cache & 2 == 0 || !dom_ok || !lock_ok {
                self.viol(Rule::LineAttrs, Some(mgr), format!("{kind:?} cache={:#x} domain={} lock={}", r.cache, r.domain, r.lock));
            }
        }
        if matches!(kind, Kind::ReadOnce | Kind::WriteUnique)
            && (!(r.burst == INCR || r.burst == WRAP) || r.cache & 2 == 0 || r.lock || !(r.domain == 1 || r.domain == 2)) {
                self.viol(Rule::OnceUniqueAttrs, Some(mgr), format!("{kind:?} burst={} cache={:#x} lock={} domain={}", r.burst, r.cache, r.lock, r.domain));
            }
        if matches!(kind, Kind::WriteBack | Kind::WriteClean) {
            let size_b = 1u64 << r.size;
            let total = beats * size_b;
            let wb_ok = r.burst != FIXED
                && if r.burst == WRAP {
                    matches!(beats, 2 | 4 | 8 | 16) && size_ok && r.addr.is_multiple_of(bus) && total <= crate::lim("ace_wb_wrap_bytes", line_bytes)
                } else {
                    beats <= crate::lim("ace_wb_beats", 16) && (r.addr / size_b * size_b) / line_bytes == (r.addr / size_b * size_b + total - 1) / line_bytes
                }
                && r.domain != 3
                && r.cache & 2 != 0
                && !r.lock;
            if !wb_ok {
                self.viol(Rule::WbWithinLine, Some(mgr), format!("{kind:?} len={} size={} burst={} addr={:#x}", r.len, r.size, r.burst, r.addr));
            }
        }
        if kind.is_barrier() {
            let ok = r.addr == 0 && r.burst == INCR && r.len == 0 && size_ok && r.cache >> 1 == 1 && !r.lock;
            if !ok {
                self.viol(Rule::BarrierFields, Some(mgr), format!("addr={:#x} burst={} len={} size={} cache={:#x} lock={}", r.addr, r.burst, r.len, r.size, r.cache, r.lock));
            }
        }
        if kind == Kind::WriteEvict && !r.unique {
            self.viol(Rule::AwUniqueValue, Some(mgr), "WriteEvict without AWUNIQUE".to_string());
        }
        if kind == Kind::WriteClean && r.unique {
            self.viol(Rule::AwUniqueValue, Some(mgr), "WriteClean with AWUNIQUE".to_string());
        }

        // barrier pairing
        {
            let m = &mut self.m[mgr];
            let barrier_clash = if kind.is_barrier() { m.plain_ids.get(&r.id).copied().unwrap_or(0) > 0 } else { m.bar_ids.get(&r.id).copied().unwrap_or(0) > 0 };
            if barrier_clash {
                self.viol(Rule::IdReuse, Some(mgr), format!("id {} used by a barrier and a non-barrier transaction", r.id));
            }
        }
        let m = &mut self.m[mgr];
        if kind.is_barrier() {
            *m.bar_ids.entry(r.id).or_insert(0) += 1;
            let item = (r.id, r.bar, r.domain, r.prot);
            if r.write {
                m.wbar.push_back(item);
            } else {
                m.rbar.push_back(item);
            }
            if !m.rbar.is_empty() && !m.wbar.is_empty() {
                let a = m.rbar.pop_front().unwrap();
                let b = m.wbar.pop_front().unwrap();
                if a.0 != b.0 {
                    self.viol(Rule::PairOrder, Some(mgr), format!("read barrier id {} paired with write barrier id {}", a.0, b.0));
                } else if a.1 != b.1 || a.2 != b.2 || a.3 != b.3 {
                    self.viol(Rule::PairFields, Some(mgr), format!("barrier pair id {}: bar/domain/prot {:?} vs {:?}", a.0, (a.1, a.2, a.3), (b.1, b.2, b.3)));
                }
            }
        } else {
            *m.plain_ids.entry(r.id).or_insert(0) += 1;
        }

        // state evidence at issue
        let set = self.pset(mgr, line);
        match kind {
            Kind::WriteBack | Kind::WriteClean => {
                if set & DIRTY == 0 {
                    self.viol(Rule::WbFromClean, Some(mgr), format!("{kind:?} line {line:#x} possible states {}", fmt_set(set)));
                }
            }
            Kind::WriteEvict => {
                if !has(set, St::UC) {
                    self.viol(Rule::EvictStart, Some(mgr), format!("WriteEvict line {line:#x} possible states {}", fmt_set(set)));
                }
            }
            Kind::Evict => {
                if set & set_of(&[St::UC, St::SC]) == 0 {
                    self.viol(Rule::EvictStart, Some(mgr), format!("Evict line {line:#x} possible states {}", fmt_set(set)));
                }
            }
            Kind::CleanShared => {
                if set & !DIRTY == 0 {
                    self.viol(Rule::CmoStart, Some(mgr), format!("CleanShared from a Dirty line {line:#x}"));
                }
            }
            Kind::CleanInvalid | Kind::MakeInvalid => {
                if has(set, St::I) {
                    // fine: may be invalid
                } else {
                    self.viol(Rule::CmoStart, Some(mgr), format!("{kind:?} from a valid line {line:#x}"));
                }
            }
            Kind::WriteUnique | Kind::WriteLineUnique
                if set & set_of(&[St::I, St::UC, St::SC]) == 0 => {
                    self.viol(Rule::WriteUniqueStart, Some(mgr), format!("{kind:?} line {line:#x} possible states {}", fmt_set(set)));
                }
            _ => {}
        }

        let mut txn = Txn { lock: r.lock, xexpect: None, id: r.id, kind, line, shareable: r.domain == 1 || r.domain == 2, first_resp: None, started: false, done: false };
        // the PoS exclusive monitor (H D9.3.1): an Exclusive Load registers the Manager, an Exclusive Store passes iff it is registered and then resets every
        // other Manager's registration; a failed attempt is registered
        if !r.write && r.lock && self.cfg.classes[mgr] == Class::Ace {
            match kind {
                Kind::ReadClean | Kind::ReadShared => self.pos_reg[mgr] = true,
                Kind::CleanUnique => {
                    let pass = self.pos_reg[mgr];
                    txn.xexpect = Some(pass);
                    if pass {
                        for (o, reg) in self.pos_reg.iter_mut().enumerate() {
                            *reg = o == mgr;
                        }
                    } else {
                        self.pos_reg[mgr] = true;
                    }
                }
                _ => {}
            }
        }
        if r.write {
            self.m[mgr].wr.push(txn);
        } else {
            self.m[mgr].rd.push(txn);
        }
    }

    fn start_response(&mut self, mgr: usize, kind: Kind, line: u64, write: bool) {
        // SNP-3: no response to a coherent / CMO transaction while a snoop to the line awaits CR
        if kind.coherent_or_cmo() && self.m[mgr].snoops.iter().any(|s| s.line == line && s.cr.is_none()) {
            self.viol(Rule::ResponseBeforeCr, Some(mgr), format!("{kind:?} response on line {line:#x} while a snoop awaits CR"));
        }
        if self.cfg.classes[mgr] == Class::Ace {
            let ack = Ack { line, coherent: kind.coherent_or_cmo(), done_cycle: None, done_seq: 0 };
            if write {
                self.m[mgr].wacks.push(ack);
            } else {
                self.m[mgr].racks.push(ack);
            }
        }
    }

    fn finish_response(&mut self, mgr: usize, write: bool) {
        self.seq += 1;
        let seq = self.seq;
        let cycle = self.cycle;
        let list = if write { &mut self.m[mgr].wacks } else { &mut self.m[mgr].racks };
        if let Some(a) = list.iter_mut().find(|a| a.done_cycle.is_none()) {
            a.done_cycle = Some(cycle);
            a.done_seq = seq;
        }
    }

    fn on_r(&mut self, mgr: usize, id: u32, last: bool, resp: u8) {
        let class = self.cfg.classes[mgr];
        let Some(pos) = self.m[mgr].rd.iter().position(|t| t.id == id && !t.done) else { return };
        let (kind, line, started, first, lock, xexpect) = {
            let t = &self.m[mgr].rd[pos];
            (t.kind, t.line, t.started, t.first_resp, t.lock, t.xexpect)
        };
        let is_shared = resp & 8 != 0;
        let pass_dirty = resp & 4 != 0;
        if !started {
            self.start_response(mgr, kind, line, false);
            self.m[mgr].rd[pos].started = true;
            if kind == Kind::DvmMessage {
                self.dvm_on_r(mgr, id);
            }
            if class != Class::Ace && (is_shared || pass_dirty) {
                self.viol(Rule::LiteRespBits, Some(mgr), format!("RRESP={resp:#x} on an ACE-Lite interface"));
            } else if class == Class::Ace && !resp_ok(kind, is_shared, pass_dirty) {
                self.viol(Rule::RespCombo, Some(mgr), format!("{kind:?} with IsShared={is_shared} PassDirty={pass_dirty}"));
            }
            if resp & 3 == 1 && !matches!(kind, Kind::ReadNoSnoop | Kind::ReadClean | Kind::ReadShared | Kind::CleanUnique) {
                self.viol(Rule::ExokayKind, Some(mgr), format!("EXOKAY for {kind:?}"));
            }
            if resp & 3 == 1 && !lock {
                self.viol(Rule::ExokayNeedsLock, Some(mgr), format!("EXOKAY for {kind:?} with ARLOCK deasserted"));
            }
            if let Some(pass) = xexpect
                && (resp & 3 == 1) != pass
            {
                self.viol(Rule::PosMonitor, Some(mgr), format!("Exclusive CleanUnique of line {line:#x}: the PoS exclusive monitor says {} but the response is {}", if pass { "pass" } else { "fail" }, if resp & 3 == 1 { "EXOKAY" } else { "OKAY" }));
            }
            self.m[mgr].rd[pos].first_resp = Some(resp);
        } else if let Some(f) = first
            && (f ^ resp) & 0xC != 0 {
                self.viol(Rule::RespBurstConst, Some(mgr), format!("RRESP[3:2] changed {:#x} -> {:#x}", f, resp));
            }
        if kind.single_beat() && !last {
            self.viol(Rule::NoDataSingleBeat, Some(mgr), format!("{kind:?} R beat without RLAST"));
        }
        if last {
            let rr = self.m[mgr].rd[pos].first_resp.unwrap_or(resp);
            self.m[mgr].rd[pos].done = true;
            if class == Class::Ace {
                self.finish_response(mgr, false);
            }
            self.complete_plain(mgr, kind, id);
            // possible-state update from the response
            let set = self.pset(mgr, line);
            let sf = self.cfg.snoop_filter;
            let mut ns = 0;
            for s in states(set) {
                let e = read_ends(kind, s, rr & 8 != 0, rr & 4 != 0, sf);
                ns |= if e == 0 { s.bit() } else { e };
            }
            if matches!(kind, Kind::ReadNoSnoop | Kind::DvmComplete | Kind::DvmMessage | Kind::ReadBarrier) {
                ns = set;
            }
            if class == Class::Ace {
                self.set_possible(mgr, line, ns);
            }
            self.m[mgr].rd.remove(pos);
        }
    }

    fn complete_plain(&mut self, mgr: usize, kind: Kind, id: u32) {
        let m = &mut self.m[mgr];
        let map = if kind.is_barrier() { &mut m.bar_ids } else { &mut m.plain_ids };
        if let Some(c) = map.get_mut(&id) {
            *c = c.saturating_sub(1);
        }
    }

    fn on_b(&mut self, mgr: usize, id: u32, resp: u8) {
        let class = self.cfg.classes[mgr];
        let Some(pos) = self.m[mgr].wr.iter().position(|t| t.id == id && !t.done) else { return };
        let (kind, line, shareable, lock) = {
            let t = &self.m[mgr].wr[pos];
            (t.kind, t.line, t.shareable, t.lock)
        };
        self.start_response(mgr, kind, line, true);
        if resp & 3 == 1 && kind != Kind::WriteNoSnoop {
            self.viol(Rule::ExokayKind, Some(mgr), format!("EXOKAY for {kind:?}"));
        }
        if resp & 3 == 1 && !lock {
            self.viol(Rule::ExokayNeedsLock, Some(mgr), format!("EXOKAY for {kind:?} with AWLOCK deasserted"));
        }
        if class == Class::Ace {
            self.finish_response(mgr, true);
        }
        self.complete_plain(mgr, kind, id);
        let set = self.pset(mgr, line);
        let sf = self.cfg.snoop_filter;
        let mut ns = 0;
        for s in states(set) {
            let e = write_ends(kind, s, sf, shareable);
            ns |= if e == 0 { s.bit() } else { e };
        }
        if class == Class::Ace && !kind.is_barrier() && !kind.is_stash() {
            self.set_possible(mgr, line, ns);
        }
        self.m[mgr].wr.remove(pos);
    }

    fn on_ack(&mut self, mgr: usize, write: bool) {
        let cycle = self.cycle;
        let name = if write { "WACK" } else { "RACK" };
        let list = if write { &mut self.m[mgr].wacks } else { &mut self.m[mgr].racks };
        let best = list.iter().enumerate().filter(|(_, a)| a.done_cycle.is_some()).min_by_key(|(_, a)| a.done_seq).map(|(i, _)| i);
        let timing = if write { Rule::WackTiming } else { Rule::RackTiming };
        if let Some(i) = best {
            let done = list.remove(i).done_cycle.unwrap_or(0);
            if cycle <= done {
                self.viol(timing, Some(mgr), format!("{name} at cycle {cycle}, response completed at {done}"));
            }
        } else if !list.is_empty() {
            list.remove(0);
            self.viol(timing, Some(mgr), format!("{name} before the response completed"));
        } else {
            self.viol(Rule::AckUnexpected, Some(mgr), format!("{name} with no completed transaction"));
        }
    }

    fn on_ac(&mut self, mgr: usize, addr: u64, snoop: u8) {
        let line = self.line_of(addr);
        let kind = decode_snoop(snoop);
        match kind {
            None => self.viol(Rule::AcReserved, Some(mgr), format!("ACSNOOP {snoop:#x}")),
            Some(k) => self.bump(snoop_name(k)),
        }
        let clash = self.m[mgr].racks.iter().chain(self.m[mgr].wacks.iter()).any(|a| a.coherent && a.line == line);
        if clash {
            self.viol(Rule::SnoopBeforeAck, Some(mgr), format!("snoop on line {line:#x} between a response and its acknowledge"));
        }
        let mut dvm = None;
        if kind == Some(Kind::DvmMessage) {
            dvm = self.dvm_on_ac(mgr, addr);
        } else if kind == Some(Kind::DvmComplete) {
            self.dvm_on_complete_ac(mgr, addr);
        }
        self.m[mgr].snoops.push_back(Snp { line, kind, cr: None, cd_beats: 0, cd_done: false, dvm });
    }

    fn on_cr(&mut self, mgr: usize, resp: u8) {
        let Some(pos) = self.m[mgr].snoops.iter().position(|s| s.cr.is_none()) else {
            self.viol(Rule::CrUnexpected, Some(mgr), "CRRESP with no outstanding snoop".to_string());
            return;
        };
        let (kind, line, cd_beats, dvm) = {
            let s = &mut self.m[mgr].snoops[pos];
            s.cr = Some(resp);
            (s.kind, s.line, s.cd_beats, s.dvm)
        };
        if let Some(sq) = dvm
            && let Some(r) = self.dvm.iter_mut().find(|r| r.seq == sq)
        {
            r.crs |= 1 << mgr;
        }
        let dt = resp & 1 != 0;
        let pd = resp & 4 != 0;
        let is = resp & 8 != 0;
        let wu = resp & 16 != 0;
        if let Some(k) = kind
            && !matches!(k, Kind::DvmComplete | Kind::DvmMessage) {
                let bad = (pd && !dt) || (is && matches!(k, Kind::ReadUnique | Kind::CleanInvalid | Kind::MakeInvalid));
                if bad {
                    self.viol(Rule::CrCombo, Some(mgr), format!("{k:?} answered {resp:#x}"));
                }
                if cd_beats > 0 && !dt {
                    self.viol(Rule::CdMismatch, Some(mgr), "snoop data sent but DataTransfer is LOW".to_string());
                }
                let set = self.pset(mgr, line);
                let rep = self.reported.get(&(mgr, line)).copied();
                let only_dirty = set & !DIRTY == 0 || rep.is_some_and(|s| s.dirty());
                if k != Kind::MakeInvalid && only_dirty && !dt {
                    self.viol(Rule::DirtyNoData, Some(mgr), format!("{k:?} on a Dirty line without data"));
                }
                if wu {
                    let others = (0..self.m.len()).any(|o| o != mgr && self.reported.get(&(o, line)).is_some_and(|s| s.valid()));
                    if set & UNIQUE == 0 || others {
                        self.viol(Rule::WasUniqueBad, Some(mgr), format!("WasUnique with possible states {} (peer copy: {others})", fmt_set(set)));
                    }
                }
                if pd && set & DIRTY == 0 {
                    self.viol(Rule::RespVsState, Some(mgr), format!("PassDirty from a line that cannot be Dirty ({})", fmt_set(set)));
                }
                let mut ns = 0;
                for s in states(set) {
                    ns |= snoop_ends(k, s, pd, is);
                }
                if ns == 0 {
                    if !(pd && set & DIRTY == 0) {
                        self.viol(Rule::RespVsState, Some(mgr), format!("{k:?} response {resp:#x} fits none of the possible states {}", fmt_set(set)));
                    }
                } else {
                    self.set_possible(mgr, line, ns);
                }
            }
        // data may already have been completed before CR
        if !dt {
            let s = &mut self.m[mgr].snoops[pos];
            s.cd_done = true;
        }
        self.maybe_pop_snoop(mgr);
    }

    fn maybe_pop_snoop(&mut self, mgr: usize) {
        while self.m[mgr].snoops.front().is_some_and(|s| s.cr.is_some() && (s.cd_done || s.cr.is_some_and(|r| r & 1 == 0))) {
            self.m[mgr].snoops.pop_front();
        }
    }

    fn on_cd(&mut self, mgr: usize, last: bool) {
        let want = (self.cfg.line_bytes / self.cfg.data_bytes) as u32;
        let Some(pos) = self.m[mgr].snoops.iter().position(|s| !s.cd_done && s.cr.is_none_or(|r| r & 1 != 0)) else {
            self.viol(Rule::CdMismatch, Some(mgr), "snoop data with no snoop expecting it".to_string());
            return;
        };
        let s = &mut self.m[mgr].snoops[pos];
        s.cd_beats += 1;
        let beats = s.cd_beats;
        let bad = (last && beats != want) || (!last && beats >= want);
        if last {
            s.cd_done = true;
        }
        if bad {
            self.viol(Rule::CdBeats, Some(mgr), format!("CD beat {beats} last={last}, expected {want} beats"));
        }
        self.maybe_pop_snoop(mgr);
    }

    fn on_trans(&mut self, mgr: usize, addr: u64, from: St, to: St, why: Why) {
        let line = self.line_of(addr);
        let sf = self.cfg.snoop_filter;
        // consistency with the previous report and the bus evidence
        let prev = self.reported.get(&(mgr, line)).copied().unwrap_or(St::I);
        let set = self.pset(mgr, line);
        let bus_ok = has(set, to) || matches!(why, Why::Store | Why::Drop);
        if prev != from || !bus_ok {
            self.viol(Rule::ReportMismatch, Some(mgr), format!("report {from:?}->{to:?} (previous report {prev:?}, bus allows {})", fmt_set(set)));
        }
        match why {
            Why::Read { kind, is_shared, pass_dirty } => {
                let ends = read_ends(kind, from, is_shared, pass_dirty, sf);
                if !has(ends, to) {
                    self.viol(Rule::ReadEndState, Some(mgr), format!("{kind:?} {from:?} IS={is_shared} PD={pass_dirty} -> {to:?}, legal {}", fmt_set(ends)));
                }
            }
            Why::Write { kind, shareable } => {
                let ends = write_ends(kind, from, sf, shareable);
                if !has(ends, to) {
                    self.viol(Rule::WriteEndState, Some(mgr), format!("{kind:?} {from:?} -> {to:?}, legal {}", fmt_set(ends)));
                }
            }
            Why::Snoop { kind, resp } => {
                let ends = snoop_ends(kind, from, resp & 4 != 0, resp & 8 != 0);
                if !has(ends, to) {
                    self.viol(Rule::SnoopEndState, Some(mgr), format!("{kind:?} {from:?} -> {to:?} with CRRESP {resp:#x}, permitted {}", fmt_set(ends)));
                }
            }
            Why::Store => {
                if !(from.unique() && to == St::UD) {
                    self.viol(Rule::LocalTransition, Some(mgr), format!("store {from:?} -> {to:?}"));
                }
            }
            Why::Drop => {
                if sf || from.dirty() || !from.valid() || to != St::I {
                    self.viol(Rule::LocalTransition, Some(mgr), format!("silent drop {from:?} -> {to:?} (snoop filter {sf})"));
                }
            }
        }
        if to == St::I {
            self.reported.remove(&(mgr, line));
        } else {
            self.reported.insert((mgr, line), to);
        }
        // single-writer / multiple-reader and single dirty owner
        let holders: Vec<(usize, St)> = self.reported.iter().filter(|((_, l), _)| *l == line).map(|((m, _), s)| (*m, *s)).collect();
        if holders.len() as u64 > crate::lim("ace_swmr_holders", 1) && holders.iter().any(|(_, s)| s.unique()) {
            self.viol(Rule::UniqueNotExclusive, None, format!("line {line:#x} held {holders:?}"));
        }
        if holders.iter().filter(|(_, s)| s.dirty()).count() as u64 > crate::lim("ace_dirty_max", 1) {
            self.viol(Rule::TwoDirtyOwners, None, format!("line {line:#x} held {holders:?}"));
        }
    }

    /// End of the run: everything outstanding is reported (SYS-1, ACK-4).
    pub fn finish(&mut self) {
        for mgr in 0..self.m.len() {
            let m = &self.m[mgr];
            let (nr, nw, ns, nb) = (m.rd.len(), m.wr.len(), m.snoops.len(), m.rbar.len() + m.wbar.len());
            // responses that completed but were never acknowledged (a response still in progress is SYS-1, not ACK-4)
            let pending_ack = m.racks.iter().chain(m.wacks.iter()).filter(|a| a.done_cycle.is_some()).count();
            if nr + nw + ns + nb > 0 {
                self.viol(Rule::OutstandingAtEnd, Some(mgr), format!("{nr} reads, {nw} writes, {ns} snoops, {nb} unpaired barriers outstanding"));
            }
            if pending_ack > 0 {
                self.viol(Rule::AckMissing, Some(mgr), format!("{pending_ack} responses never acknowledged"));
            }
        }
    }
}

fn fmt_set(s: Set) -> String {
    let v: Vec<String> = states(s).map(|x| format!("{x:?}")).collect();
    format!("{{{}}}", v.join(","))
}

fn kind_name(k: Kind) -> &'static str {
    use Kind::*;
    match k {
        ReadNoSnoop => "ReadNoSnoop",
        ReadOnce => "ReadOnce",
        ReadClean => "ReadClean",
        ReadNotSharedDirty => "ReadNotSharedDirty",
        ReadShared => "ReadShared",
        ReadUnique => "ReadUnique",
        CleanUnique => "CleanUnique",
        MakeUnique => "MakeUnique",
        CleanShared => "CleanShared",
        CleanInvalid => "CleanInvalid",
        MakeInvalid => "MakeInvalid",
        DvmComplete => "DvmComplete",
        DvmMessage => "DvmMessage",
        ReadBarrier => "ReadBarrier",
        WriteNoSnoop => "WriteNoSnoop",
        WriteUnique => "WriteUnique",
        WriteLineUnique => "WriteLineUnique",
        WriteClean => "WriteClean",
        WriteBack => "WriteBack",
        Evict => "Evict",
        WriteEvict => "WriteEvict",
        WriteBarrier => "WriteBarrier",
        WriteUniquePtlStash => "WriteUniquePtlStash",
        WriteUniqueFullStash => "WriteUniqueFullStash",
        StashOnceShared => "StashOnceShared",
        StashOnceUnique => "StashOnceUnique",
    }
}

fn snoop_name(k: Kind) -> &'static str {
    use Kind::*;
    match k {
        ReadOnce => "snp:ReadOnce",
        ReadShared => "snp:ReadShared",
        ReadClean => "snp:ReadClean",
        ReadNotSharedDirty => "snp:ReadNotSharedDirty",
        ReadUnique => "snp:ReadUnique",
        CleanShared => "snp:CleanShared",
        CleanInvalid => "snp:CleanInvalid",
        MakeInvalid => "snp:MakeInvalid",
        _ => "snp:Dvm",
    }
}
