// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flit Mode TLP Type[7:0] decode: PCIe 6.0 Table 2-5 (section 2.2.1.2, pp.123-130) as a range table. Every one of the 256
//! encodings is covered (checked by `tests/tl_kat.rs::type_table_covers_all_256`). For each range: FC type, whether a data
//! payload follows (the "Length" entry), Header Base size in DW, and whether the encoding is a defined type or Reserved.
//! The Reserved rows matter: a Receiver "must fully decode" Type[7:0], size the header from the table and buffer / route the
//! TLP even if it does not support it (p.123).

/// Flow control class of a TLP (Table 2-5 "FC Type").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FcType {
    /// `none`: NOP, prefixes, suffixes: no credits.
    None,
    /// Posted request.
    P,
    /// Non-posted request.
    Np,
    /// Completion.
    Cpl,
}

/// One Table 2-5 row (a range of Type values with identical attributes).
#[derive(Clone, Copy, Debug)]
pub struct TypeInfo {
    /// First Type value of the row.
    pub lo: u8,
    /// Last Type value of the row.
    pub hi: u8,
    /// Defined name for a defined type, otherwise `"Reserved"`.
    pub name: &'static str,
    /// FC type.
    pub fc: FcType,
    /// "Data Payload?" column: `true` = the `Length` entry (payload of Length DW follows), `false` = `n`.
    pub data: bool,
    /// Header Base size in DW (Table 2-5 "Header Base Size").
    pub hdr_dw: u8,
}

impl TypeInfo {
    /// A defined (non-Reserved) Type.
    pub fn defined(&self) -> bool {
        self.name != "Reserved"
    }
}

const fn r(lo: u8, hi: u8, name: &'static str, fc: FcType, data: bool, hdr_dw: u8) -> TypeInfo {
    TypeInfo { lo, hi, name, fc, data, hdr_dw }
}
use FcType::{Cpl as C, None as N, Np, P};
const R: &str = "Reserved";

/// Table 2-5, in Type order.
pub static TYPE_TABLE: &[TypeInfo] = &[
    r(0, 0, "NOP", N, false, 1),
    r(1, 1, "MRdLk32", Np, false, 3),
    r(2, 2, "IORd", Np, false, 3),
    r(3, 3, "MRd32", Np, false, 3),
    r(4, 4, "CfgRd0", Np, false, 3),
    r(5, 5, "CfgRd1", Np, false, 3),
    r(6, 7, R, C, true, 4),
    r(8, 9, R, P, false, 3),
    r(10, 10, "Cpl", C, false, 3),
    r(11, 11, "CplLk", C, false, 3),
    r(12, 15, R, C, false, 3),
    r(16, 19, R, Np, true, 5),
    r(20, 21, R, Np, true, 5),
    r(22, 23, R, Np, true, 7),
    r(24, 25, R, C, false, 7),
    r(26, 27, R, C, true, 7),
    r(28, 29, R, Np, false, 3),
    r(30, 31, R, Np, false, 6),
    r(32, 32, "MRd64", Np, false, 4),
    r(33, 33, "MRdLk64", Np, false, 4),
    r(34, 35, R, Np, false, 4),
    r(36, 39, R, Np, false, 4),
    r(40, 43, R, C, false, 4),
    r(44, 45, R, P, false, 4),
    r(46, 47, R, P, false, 5),
    r(48, 48, "Msg(to RC)", P, false, 4),
    r(49, 49, "Msg(by address)", P, false, 4),
    r(50, 50, "Msg(by ID)", P, false, 4),
    r(51, 51, "Msg(broadcast)", P, false, 4),
    r(52, 52, "Msg(local)", P, false, 4),
    r(53, 53, "Msg(gathered)", P, false, 4),
    r(54, 55, R, P, false, 4),
    r(56, 59, R, Np, false, 4),
    r(60, 61, R, Np, false, 4),
    r(62, 63, R, Np, false, 5),
    r(64, 64, "MWr32", P, true, 3),
    r(65, 65, R, P, true, 6),
    r(66, 66, "IOWr", Np, true, 3),
    r(67, 67, R, P, true, 6),
    r(68, 68, "CfgWr0", Np, true, 3),
    r(69, 69, "CfgWr1", Np, true, 3),
    r(70, 71, R, Np, true, 3),
    r(72, 73, R, C, true, 3),
    r(74, 74, "CplD", C, true, 3),
    r(75, 75, "CplDLk", C, true, 3),
    r(76, 76, "FetchAdd32", Np, true, 3),
    r(77, 77, "Swap32", Np, true, 3),
    r(78, 78, "CAS32", Np, true, 3),
    r(79, 79, R, P, false, 4),
    r(80, 83, R, Np, true, 6),
    r(84, 85, R, Np, true, 6),
    r(86, 87, R, Np, true, 7),
    r(88, 89, R, P, true, 3),
    r(90, 90, R, P, true, 4),
    r(91, 91, "DMWr32", Np, true, 3),
    r(92, 93, R, P, true, 4),
    r(94, 95, R, P, true, 5),
    r(96, 96, "MWr64", P, true, 4),
    r(97, 97, R, P, true, 4),
    r(98, 99, R, P, true, 4),
    r(100, 103, R, P, true, 4),
    r(104, 107, R, P, true, 4),
    r(108, 108, "FetchAdd64", Np, true, 4),
    r(109, 109, "Swap64", Np, true, 4),
    r(110, 110, "CAS64", Np, true, 4),
    r(111, 111, R, Np, true, 4),
    r(112, 112, "MsgD(to RC)", P, true, 4),
    r(113, 113, "MsgD(by address)", P, true, 4),
    r(114, 114, "MsgD(by ID)", P, true, 4),
    r(115, 115, "MsgD(broadcast)", P, true, 4),
    r(116, 116, "MsgD(local)", P, true, 4),
    r(117, 117, "MsgD(gathered)", P, true, 4),
    r(118, 119, R, P, true, 4),
    r(120, 122, R, Np, true, 4),
    r(123, 123, "DMWr64", Np, true, 4),
    r(124, 127, R, Np, true, 4),
    r(128, 135, R, N, false, 1),
    r(136, 139, R, N, false, 1),
    r(140, 140, R, N, false, 1),
    r(141, 141, "FlitModePrefix", N, false, 1),
    r(142, 142, "VendPrefixL0", N, false, 1),
    r(143, 143, "VendPrefixL1", N, false, 1),
    r(144, 147, R, P, false, 4),
    r(148, 151, R, P, false, 5),
    r(152, 155, R, P, false, 6),
    r(156, 159, R, P, false, 7),
    r(160, 167, R, Np, false, 5),
    r(168, 169, R, P, false, 6),
    r(170, 171, R, P, false, 7),
    r(172, 173, R, C, false, 5),
    r(174, 175, R, C, false, 6),
    r(176, 183, R, P, true, 5),
    r(184, 191, R, P, true, 5),
    r(192, 199, R, Np, false, 6),
    r(200, 201, R, Np, false, 7),
    r(202, 203, R, C, true, 5),
    r(204, 205, R, C, true, 6),
    r(206, 207, R, P, true, 7),
    r(208, 215, R, P, true, 6),
    r(216, 223, R, P, true, 6),
    r(224, 225, R, N, false, 4),
    r(226, 227, R, N, false, 6),
    r(228, 229, R, N, true, 4),
    r(230, 231, R, N, true, 6),
    r(232, 239, R, Np, false, 7),
    r(240, 241, R, Np, true, 4),
    r(242, 243, R, Np, true, 5),
    r(244, 245, R, Np, true, 6),
    r(246, 247, R, Np, true, 7),
    r(248, 255, R, P, true, 7),
];

/// Decode a Type[7:0] value. Total: every value has a row.
pub fn type_info(t: u8) -> TypeInfo {
    let mut lo = 0usize;
    let mut hi = TYPE_TABLE.len();
    while lo < hi {
        let mid = (lo + hi) / 2;
        let row = &TYPE_TABLE[mid];
        if t < row.lo {
            hi = mid;
        } else if t > row.hi {
            lo = mid + 1;
        } else {
            return *row;
        }
    }
    unreachable!("Table 2-5 covers every Type value (checked by tests)")
}

/// Named Type values used across the crate.
pub mod ty {
    /// NOP.
    pub const NOP: u8 = 0;
    /// Memory Read Locked, 32-bit.
    pub const MRDLK32: u8 = 1;
    /// I/O Read.
    pub const IORD: u8 = 2;
    /// Memory Read, 32-bit.
    pub const MRD32: u8 = 3;
    /// Config Read type 0.
    pub const CFGRD0: u8 = 4;
    /// Config Read type 1.
    pub const CFGRD1: u8 = 5;
    /// Completion without data.
    pub const CPL: u8 = 10;
    /// Completion without data, locked.
    pub const CPLLK: u8 = 11;
    /// Memory Read, 64-bit.
    pub const MRD64: u8 = 32;
    /// Memory Read Locked, 64-bit.
    pub const MRDLK64: u8 = 33;
    /// Message routed to Root Complex (r[2:0] = 000b); add r for the other routings (48..=53).
    pub const MSG_BASE: u8 = 48;
    /// Memory Write, 32-bit.
    pub const MWR32: u8 = 64;
    /// I/O Write.
    pub const IOWR: u8 = 66;
    /// Config Write type 0.
    pub const CFGWR0: u8 = 68;
    /// Config Write type 1.
    pub const CFGWR1: u8 = 69;
    /// Completion with data.
    pub const CPLD: u8 = 74;
    /// Completion with data, locked.
    pub const CPLDLK: u8 = 75;
    /// FetchAdd 32-bit.
    pub const FETCHADD32: u8 = 76;
    /// Swap 32-bit.
    pub const SWAP32: u8 = 77;
    /// CAS 32-bit.
    pub const CAS32: u8 = 78;
    /// Deferrable Memory Write, 32-bit.
    pub const DMWR32: u8 = 91;
    /// Memory Write, 64-bit.
    pub const MWR64: u8 = 96;
    /// FetchAdd 64-bit.
    pub const FETCHADD64: u8 = 108;
    /// Swap 64-bit.
    pub const SWAP64: u8 = 109;
    /// CAS 64-bit.
    pub const CAS64: u8 = 110;
    /// Message with data routed to Root Complex; add r for the other routings (112..=117).
    pub const MSGD_BASE: u8 = 112;
    /// Deferrable Memory Write, 64-bit.
    pub const DMWR64: u8 = 123;
    /// Flit Mode Local TLP Prefix.
    pub const FLIT_PREFIX: u8 = 141;
    /// Vendor defined local prefix 0.
    pub const VEND_PREFIX_L0: u8 = 142;
    /// Vendor defined local prefix 1.
    pub const VEND_PREFIX_L1: u8 = 143;
}

/// Which OHC-A layout a TLP of this Type carries (Table 2-6; p.131-133). `None`: no defined OHC-A layout (the 4 bytes are raw).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AKind {
    /// Memory requests, AtomicOps, DMWr, address-routed messages (Byte Enables, PASID, ER, PMR, NW).
    A1,
    /// I/O requests (Byte Enables).
    A2,
    /// Configuration requests (Byte Enables, Destination Segment, DSV).
    A3,
    /// ID-routed messages (PASID, PMR, Destination Segment, DSV).
    A4,
    /// Completions (Destination / Completer Segment, DSV, Completion Status, Lower Address[1:0]).
    A5,
}

/// The OHC-A layout for a Type, if it has one.
pub fn a_kind(t: u8) -> Option<AKind> {
    use ty::*;
    match t {
        MRDLK32 | MRD32 | MRD64 | MRDLK64 | MWR32 | MWR64 | FETCHADD32 | SWAP32 | CAS32 | FETCHADD64 | SWAP64 | CAS64 | DMWR32
        | DMWR64 => Some(AKind::A1),
        49 | 113 => Some(AKind::A1),
        IORD | IOWR => Some(AKind::A2),
        CFGRD0 | CFGRD1 | CFGWR0 | CFGWR1 => Some(AKind::A3),
        50 | 114 => Some(AKind::A4),
        CPL | CPLLK | CPLD | CPLDLK => Some(AKind::A5),
        _ => None,
    }
}

/// Base layout family of a defined Type (selects the typed header view).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BaseKind {
    /// 1 DW NOP.
    Nop,
    /// Memory-class request with a 32-bit address (Figure 2-40).
    Mem32,
    /// Memory-class request with a 64-bit address (Figure 2-39).
    Mem64,
    /// I/O request (Figure 2-41).
    Io,
    /// Configuration request (Figure 2-42).
    Cfg,
    /// Message (Figure 2-44).
    Msg,
    /// Completion (Figure 2-76).
    Cpl,
    /// Anything else: Reserved, prefix, suffix. The header bytes are carried raw.
    Raw,
}

/// The typed base layout of a Type.
pub fn base_kind(t: u8) -> BaseKind {
    use ty::*;
    match t {
        NOP => BaseKind::Nop,
        MRDLK32 | MRD32 | MWR32 | FETCHADD32 | SWAP32 | CAS32 | DMWR32 => BaseKind::Mem32,
        MRD64 | MRDLK64 | MWR64 | FETCHADD64 | SWAP64 | CAS64 | DMWR64 => BaseKind::Mem64,
        IORD | IOWR => BaseKind::Io,
        CFGRD0 | CFGRD1 | CFGWR0 | CFGWR1 => BaseKind::Cfg,
        48..=53 | 112..=117 => BaseKind::Msg,
        CPL | CPLLK | CPLD | CPLDLK => BaseKind::Cpl,
        _ => BaseKind::Raw,
    }
}

/// Trailer size in DW for TS[2:0] (p.130): 000 none, 001 1DW ECRC, 010 1, 011 2, 100 2, 101 3, 110 4, 111 5.
pub fn trailer_dw(ts: u8) -> usize {
    [0, 1, 1, 2, 2, 3, 4, 5][(ts & 7) as usize]
}

/// OHC size in DW for the OHC[4:0] field: A, B, C one DW each, plus E1/E2/E4.
pub fn ohc_dw(ohc: u8) -> usize {
    let e = match (ohc >> 3) & 3 {
        0 => 0,
        1 => 1,
        2 => 2,
        _ => 4,
    };
    (ohc & 1) as usize + ((ohc >> 1) & 1) as usize + ((ohc >> 2) & 1) as usize + e
}

/// Total TLP length in DW from its first DW (what the receiver does to find TLP boundaries without a per-TLP length on the
/// wire, 4.2.3.4.1 p.357). A prefix or NOP is 1 DW; an ordinary TLP is Header Base + OHC + payload + trailer (suffixes are not
/// counted: they are not announced by the header).
pub fn tlp_len_dw(dw0: [u8; 4]) -> usize {
    let t = dw0[0];
    let info = type_info(t);
    if info.fc == FcType::None && !info.data && info.hdr_dw == 1 {
        return 1;
    }
    let ohc = dw0[1] & 0x1f;
    let ts = dw0[2] >> 5;
    let len = (((dw0[2] & 3) as usize) << 8) | dw0[3] as usize;
    let len = if len == 0 { 1024 } else { len };
    let payload = if info.data { len } else { 0 };
    info.hdr_dw as usize + ohc_dw(ohc) + payload + trailer_dw(ts)
}
