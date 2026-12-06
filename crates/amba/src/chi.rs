// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AMBA CHI protocol checker (Issue E.b): every rule of `docs/ref/chi/rules.md` as a named [`Rule`] with its citation.
//!
//! The checker is **flit based** and simulator independent. A monitor (or a model) reports every flit that crosses a link
//! ([`Ev::Flit`]), every `LCRDV` pulse ([`Ev::Lcrd`]), every change of a `LINKACTIVE` pair ([`Ev::Active`]) and, optionally, the cache
//! state changes of the Request Nodes ([`Ev::State`]). The cycle number is supplied with each event. A *link* is one interface between
//! two nodes (RN to HN, or HN to SN); [`LinkCfg::req_dir`] says which direction carries the REQ channel (the Requester end).
//!
//! `E.b` = IHI0050 Issue E.b. Section and table numbers are that issue's.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// One protocol rule. IDs, issues and sources are in `docs/ref/chi/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    NoCredit,
    CreditOverflow,
    CreditSameCycle,
    FlitInactive,
    CreditInactive,
    CreditLeak,
    LinkStateSeq,
    FlitPend,
    UnknownCtl,
    ReservedOpcode,
    ReqSize,
    ReqAttrs,
    AllowRetryFirst,
    ResendBeforeCredit,
    ResendFields,
    TxnIdBusy,
    MaxOutstanding,
    PCrdReturnNoCredit,
    StartState,
    UnexpectedResp,
    RespNotForReq,
    DuplicateResp,
    ReadRespState,
    DatalessRespState,
    CompAckMissing,
    CompAckUnexpected,
    CopyBackCombined,
    WriteDataId,
    DbidUnique,
    CompDbidSame,
    WriteDataState,
    ByteEnables,
    DataBeats,
    SnpRespUnexpected,
    SnpRespKind,
    SnpTransition,
    SnpTxnIdBusy,
    UniqueNotExclusive,
    TwoDirtyOwners,
    ReqEndState,
    OutstandingAtEnd,
    RetFields,
    DirectIds,
    CompAckTarget,
    FwdSnoopFields,
    FwdDataIds,
    FwdRespRow,
    DwtResponses,
    WriteDataTarget,
    ExclOkay,
    ExclDirect,
    AtomicReq,
    AtomicResp,
    AtomicData,
    DvmReq,
    DvmSnoop,
    DvmSnoopResp,
    DvmSyncOrder,
    DvmCompOrder,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::NoCredit, "LNK-1", "E.b 14.2.1"),
    (Rule::CreditOverflow, "LNK-2", "E.b 14.2.1"),
    (Rule::CreditSameCycle, "LNK-3", "E.b 14.2.1 note"),
    (Rule::FlitInactive, "LNK-4", "E.b 14.5.1 Table 14-2"),
    (Rule::CreditInactive, "LNK-5", "E.b 14.5.1 Table 14-2"),
    (Rule::CreditLeak, "LNK-6", "E.b 14.5.1 Table 14-2, 14.2"),
    (Rule::LinkStateSeq, "LNK-7", "E.b 14.5.1 Fig 14-3, 14.1.3"),
    (Rule::FlitPend, "LNK-8", "E.b 14.4"),
    (Rule::UnknownCtl, "X-1", "PLAN.md D4 (defined here); E.b 14.2, 14.5"),
    (Rule::ReservedOpcode, "OPC-1", "E.b Tables 13-12 .. 13-16"),
    (Rule::ReqSize, "REQ-1", "E.b Tables 4-1, 4-7, 4-13"),
    (Rule::ReqAttrs, "REQ-2", "E.b Tables 4-1, 4-7, 4-13"),
    (Rule::AllowRetryFirst, "REQ-3", "E.b 2.11"),
    (Rule::ResendBeforeCredit, "REQ-4", "E.b 2.11.3"),
    (Rule::ResendFields, "REQ-5", "E.b 2.11, 2.11.2"),
    (Rule::TxnIdBusy, "REQ-6", "E.b 2.5.2"),
    (Rule::MaxOutstanding, "REQ-7", "E.b 2.11"),
    (Rule::PCrdReturnNoCredit, "REQ-8", "E.b 2.11.1"),
    (Rule::StartState, "REQ-9", "E.b Tables 4-4, 4-10, 4-16"),
    (Rule::UnexpectedResp, "RSP-1", "E.b 2.5, 4.5"),
    (Rule::RespNotForReq, "RSP-2", "E.b 4.5.1, 4.5.2"),
    (Rule::DuplicateResp, "RSP-3", "E.b 4.5.1"),
    (Rule::ReadRespState, "RSP-4", "E.b 4.5.1 Tables 4-5, 4-25"),
    (Rule::DatalessRespState, "RSP-5", "E.b 4.5.1 Tables 4-11, 4-26; 4.5.1"),
    (Rule::CompAckMissing, "RSP-6", "E.b 5.1, 4.2"),
    (Rule::CompAckUnexpected, "RSP-7", "E.b 5.1"),
    (Rule::CopyBackCombined, "RSP-8", "E.b 4.5.1"),
    (Rule::WriteDataId, "RSP-9", "E.b 2.5.9, 4.5.2"),
    (Rule::DbidUnique, "RSP-10", "E.b 2.5.9"),
    (Rule::CompDbidSame, "RSP-11", "E.b 2.5.9"),
    (Rule::WriteDataState, "RSP-12", "E.b 4.5.2 Table 4-27, Table 4-16"),
    (Rule::ByteEnables, "RSP-13", "E.b 4.2.3, 4.5.2"),
    (Rule::DataBeats, "RSP-14", "E.b 2.10.4 Table 2-15"),
    (Rule::SnpRespUnexpected, "SNP-1", "E.b 4.5.3"),
    (Rule::SnpRespKind, "SNP-2", "E.b 4.3, 4.5.3 Tables 4-28 .. 4-31, 4.8 Tables 4-41 .. 4-45"),
    (Rule::SnpTransition, "SNP-3", "E.b 4.8 Tables 4-41 .. 4-44"),
    (Rule::SnpTxnIdBusy, "SNP-4", "E.b 2.5.2, 4.5.3"),
    (Rule::UniqueNotExclusive, "ST-1", "E.b 4.1"),
    (Rule::TwoDirtyOwners, "ST-2", "E.b 4.1"),
    (Rule::ReqEndState, "ST-3", "E.b 4.2 Tables 4-5, 4-11"),
    (Rule::OutstandingAtEnd, "SYS-1", "hygiene"),
    (Rule::RetFields, "DMT-1", "E.b 2.5.3, 2.5.4"),
    (Rule::DirectIds, "DMT-2", "E.b 2.6.1 Figure 2-23, Table 3-1, 4.7.1 (Table 4-33 note)"),
    (Rule::CompAckTarget, "DMT-3", "E.b 2.6.1, Table 3-1"),
    (Rule::FwdSnoopFields, "DCT-1", "E.b 2.6.1 Figure 2-25, 4.3, 4.8.3 (SnpUniqueFwd), Table 4-24"),
    (Rule::FwdDataIds, "DCT-2", "E.b 2.6.1 Figure 2-25, Table 3-1"),
    (Rule::DwtResponses, "DWT-1", "E.b 2.3.2 (Immediate Write, DWT), 13.10.24 Table 13-21, Table 3-1"),
    (Rule::WriteDataTarget, "DWT-2", "E.b Table 3-1 (WriteData), 2.6.2"),
    (Rule::ExclOkay, "EXC-1", "E.b 6.3.1, 13.10.47"),
    (Rule::ExclDirect, "EXC-2", "E.b 6.3.1"),
    (Rule::AtomicReq, "ATM-1", "E.b 2.10.5 Table 2-16, 4.2.5"),
    (Rule::AtomicResp, "ATM-2", "E.b 2.3.3, 4.2.5, 4.7.4 Table 4-40"),
    (Rule::AtomicData, "ATM-3", "E.b 2.10.5, 4.2.5"),
    (Rule::DvmReq, "DVM-1", "E.b 8.1, Tables 8-1, 8-2, 8.2.2 Table 8-8"),
    (Rule::DvmSnoop, "DVM-2", "E.b 8.1.1, 8.1.3, Table 8-3, 8.2.2 Table 8-8"),
    (Rule::DvmSnoopResp, "DVM-3", "E.b 8.1.1, 8.1.3, Table 8-5"),
    (Rule::DvmSyncOrder, "DVM-4", "E.b 8.1.2"),
    (Rule::DvmCompOrder, "DVM-5", "E.b 8.1.1, 8.1.2"),
    (Rule::FwdRespRow, "DCT-3", "E.b 4.5.3 Tables 4-29, 4-31, 4.8.3 Tables 4-53, 4-54, 13.10.45"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID (`docs/ref/chi/rules.md`), e.g. `"LNK-1"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation.
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// opcodes (E.b Tables 13-12 .. 13-16)

/// REQ channel opcodes (`Opcode[6:0]`).
pub mod op {
    pub const REQ_LCRD_RETURN: u8 = 0x00;
    pub const READ_SHARED: u8 = 0x01;
    pub const READ_CLEAN: u8 = 0x02;
    pub const READ_ONCE: u8 = 0x03;
    pub const READ_NO_SNP: u8 = 0x04;
    pub const PCRD_RETURN: u8 = 0x05;
    pub const READ_UNIQUE: u8 = 0x07;
    pub const CLEAN_SHARED: u8 = 0x08;
    pub const CLEAN_SHARED_PERSIST: u8 = 0x27;
    pub const CLEAN_INVALID: u8 = 0x09;
    pub const MAKE_INVALID: u8 = 0x0A;
    pub const CLEAN_UNIQUE: u8 = 0x0B;
    pub const MAKE_UNIQUE: u8 = 0x0C;
    pub const EVICT: u8 = 0x0D;
    pub const WRITE_EVICT_FULL: u8 = 0x15;
    pub const WRITE_CLEAN_FULL: u8 = 0x17;
    pub const WRITE_UNIQUE_PTL: u8 = 0x18;
    pub const WRITE_UNIQUE_FULL: u8 = 0x19;
    pub const WRITE_BACK_PTL: u8 = 0x1A;
    pub const WRITE_BACK_FULL: u8 = 0x1B;
    pub const WRITE_NO_SNP_PTL: u8 = 0x1C;
    pub const WRITE_NO_SNP_FULL: u8 = 0x1D;
    pub const READ_NOT_SHARED_DIRTY: u8 = 0x26;
    pub const DVM_OP: u8 = 0x14;
    pub const PREFETCH_TGT: u8 = 0x3A;
    // RSP channel
    pub const RSP_LCRD_RETURN: u8 = 0x0;
    pub const SNP_RESP: u8 = 0x1;
    pub const COMP_ACK: u8 = 0x2;
    pub const RETRY_ACK: u8 = 0x3;
    pub const COMP: u8 = 0x4;
    pub const COMP_DBID_RESP: u8 = 0x5;
    pub const DBID_RESP: u8 = 0x6;
    pub const PCRD_GRANT: u8 = 0x7;
    pub const READ_RECEIPT: u8 = 0x8;
    pub const SNP_RESP_FWDED: u8 = 0x9;
    pub const RESP_SEP_DATA: u8 = 0xB;
    pub const DBID_RESP_ORD: u8 = 0xE;
    // SNP channel
    pub const SNP_SHARED: u8 = 0x01;
    pub const SNP_CLEAN: u8 = 0x02;
    pub const SNP_ONCE: u8 = 0x03;
    pub const SNP_NOT_SHARED_DIRTY: u8 = 0x04;
    pub const SNP_UNIQUE_STASH: u8 = 0x05;
    pub const SNP_MAKE_INVALID_STASH: u8 = 0x06;
    pub const SNP_UNIQUE: u8 = 0x07;
    pub const SNP_CLEAN_SHARED: u8 = 0x08;
    pub const SNP_CLEAN_INVALID: u8 = 0x09;
    pub const SNP_MAKE_INVALID: u8 = 0x0A;
    pub const SNP_STASH_UNIQUE: u8 = 0x0B;
    pub const SNP_STASH_SHARED: u8 = 0x0C;
    pub const SNP_DVM_OP: u8 = 0x0D;
    pub const SNP_SHARED_FWD: u8 = 0x11;
    pub const SNP_CLEAN_FWD: u8 = 0x12;
    pub const SNP_ONCE_FWD: u8 = 0x13;
    pub const SNP_NOT_SHARED_DIRTY_FWD: u8 = 0x14;
    pub const SNP_UNIQUE_FWD: u8 = 0x17;
    pub const SNP_QUERY: u8 = 0x10;
    // DAT channel
    pub const SNP_RESP_DATA: u8 = 0x1;
    pub const COPY_BACK_WR_DATA: u8 = 0x2;
    pub const NON_COPY_BACK_WR_DATA: u8 = 0x3;
    pub const COMP_DATA: u8 = 0x4;
    pub const SNP_RESP_DATA_PTL: u8 = 0x5;
    pub const SNP_RESP_DATA_FWDED: u8 = 0x6;
    pub const WRITE_DATA_CANCEL: u8 = 0x7;
    pub const DATA_SEP_RESP: u8 = 0xB;
    pub const NCB_WR_DATA_COMP_ACK: u8 = 0xC;
}

/// Request class (how the transaction flows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RClass {
    Read,
    Dataless,
    WriteNcb,
    WriteCb,
    /// DVM, stash, E-only requests: decoded, flow not checked.
    Ext,
    /// AtomicStore / Load / Swap / Compare (E.b 4.2.5).
    Atomic,
    /// DVMOp (E.b chapter 8): written like a Non-copy-back write with an 8-byte payload, answered by the Miscellaneous Node after the SnpDVMOp round.
    Dvm,
    PCrdReturn,
    Prefetch,
}

/// Class of a REQ opcode; `None` = Reserved (OPC-1).
pub fn req_class(opc: u8) -> Option<RClass> {
    use RClass::*;
    if opc & 0x40 != 0 {
        let low = opc & 0x3F;
        return matches!(low, 1 | 2 | 3 | 4 | 7 | 8 | 0xC | 0x10 | 0x11 | 0x12 | 0x14 | 0x16 | 0x18 | 0x19 | 0x1A | 0x1C | 0x1E | 0x20 | 0x21 | 0x22 | 0x24 | 0x26).then_some(Ext);
    }
    Some(match opc {
        0x00 => return Some(Ext),
        0x01 | 0x02 | 0x03 | 0x04 | 0x07 | 0x26 | 0x24 | 0x25 | 0x11 => Read,
        0x08..=0x0D | 0x13 | 0x27 => Dataless,
        0x05 => PCrdReturn,
        0x28..=0x39 => Atomic,
        0x14 => Dvm,
        0x20..=0x23 => Ext,
        0x15 | 0x17 | 0x1A | 0x1B => WriteCb,
        0x18 | 0x19 | 0x1C | 0x1D => WriteNcb,
        0x3A => Prefetch,
        _ => return None,
    })
}

/// AtomicStore / AtomicLoad / AtomicSwap / AtomicCompare (REQ opcodes 0x28 .. 0x39, E.b Table 13-12).
pub fn is_atomic(opc: u8) -> bool {
    (0x28..=0x39).contains(&opc)
}

pub fn is_atomic_store(opc: u8) -> bool {
    (0x28..=0x2F).contains(&opc)
}

/// (inbound bytes, outbound bytes, data beat and first lane of the inbound value, data beat and first lane of the outbound window) of an atomic request on a 32-byte data
/// channel (E.b 2.10.5): the outbound window is `Size` bytes aligned to `Size`; AtomicCompare returns half of it, at the addressed byte.
pub fn atomic_geom(opc: u8, addr: u64, size: u8) -> (usize, usize, (usize, usize), (usize, usize)) {
    let n_out = 1usize << size.min(5);
    let n_in = if opc == 0x39 { (n_out / 2).max(1) } else { n_out };
    let (wo, wi) = ((addr as usize & 63) & !(n_out - 1), (addr as usize & 63) & !(n_in - 1));
    (n_in, n_out, (wi / 32, wi % 32), (wo / 32, wo % 32))
}

/// The two SnpDVMOp parts of a DVMOp (E.b 8.2.2 Table 8-8): `req_addr` is `REQ.Addr` and `data` is `Data[63:0]` of the DVMOp's write data. Each part is
/// `(addr, fwd_nid, vmid_ext)`: `addr` holds `Snp.Addr[x]` at bit `x + 3` (the flit's `addr` is a byte address, `Snp.Addr[0]` is bit 3), `fwd_nid` the Range (part 1,
/// bit 0) or Num[4:0] (part 2) that Table 8-9 puts in `FwdNID`, `vmid_ext` the `VMIDExt` (VMID[15:8] in part 1, zero in part 2; the same packet bits as
/// `FwdTxnID`, E.b 13.10.43). Only the bits of the Snoop `Addr` field (`addr_bits` of the request address, less 3) are carried: higher fields of the table are dropped.
pub fn snp_dvm_parts(req_addr: u64, data: u64, addr_bits: u32) -> [(u64, u16, u8); 2] {
    let r = |hi: u32, lo: u32| (req_addr >> lo) & ((1u64 << (hi - lo + 1)) - 1);
    let d = |hi: u32, lo: u32| (data >> lo) & ((1u64 << (hi - lo + 1)) - 1);
    // fields common to both parts, taken from Req.Addr: Addr[10:4] -> Snp.Addr[7:1] (valid bits, Security, EL), Addr[40:11] -> Snp.Addr[37:8] (type, VMID[7:0], ASID, Staged, Leaf)
    let common_p1 = (r(10, 4) << 1) | (r(40, 11) << 8);
    // part 1: Snp.Addr[0] = 0; VA[46], VA[47], VA[48], VA[50], VA[52] = Data[44], [45], [46], [48], [50] in Snp.Addr[38..=42]
    let p1 = common_p1 | (d(44, 44) << 38) | (d(45, 45) << 39) | (d(46, 46) << 40) | (d(48, 48) << 41) | (d(50, 50) << 42);
    // part 2: Snp.Addr[0] = 1; Data[10:4] -> [7:1]; Data[40:11] -> [37:8]; Data[41..=43] -> [38..=40]; PA[50:48] = Data[48:46] -> [45:43]; PA[51] = Data[49] -> [46];
    // Snp.Addr[41] / [42] are VA[49] / VA[51] (Data[47] / Data[49]) of a virtual-address operation and PA[46] / PA[47] (Data[44] / Data[45]) of a Physical Instruction
    // Cache Invalidate (DVMOp type 0b010, Tables 8-8 and 8-26)
    let pici = r(13, 11) == 2;
    let (b41, b42) = if pici { (d(44, 44), d(45, 45)) } else { (d(47, 47), d(49, 49)) };
    let p2 = 1 | (d(10, 4) << 1) | (d(40, 11) << 8) | (d(43, 41) << 38) | (b41 << 41) | (b42 << 42) | (d(48, 46) << 43) | (d(49, 49) << 46);
    let keep = |s: u64| (s << 3) & ((1u64 << addr_bits) - 1);
    let range = r(41, 41) as u16;
    let num = (d(3, 0) | (r(42, 42) << 4)) as u16;
    [(keep(p1), range, d(63, 56) as u8), (keep(p2), num, 0)]
}

/// Name of a REQ opcode (coverage reports).
pub fn req_name(opc: u8) -> &'static str {
    match opc {
        0x14 => "DVMOp",
        0x28..=0x2F => "AtomicStore",
        0x30..=0x37 => "AtomicLoad",
        0x38 => "AtomicSwap",
        0x39 => "AtomicCompare",
        0x01 => "ReadShared",
        0x02 => "ReadClean",
        0x03 => "ReadOnce",
        0x04 => "ReadNoSnp",
        0x05 => "PCrdReturn",
        0x07 => "ReadUnique",
        0x08 => "CleanShared",
        0x09 => "CleanInvalid",
        0x0A => "MakeInvalid",
        0x0B => "CleanUnique",
        0x0C => "MakeUnique",
        0x0D => "Evict",
        0x15 => "WriteEvictFull",
        0x17 => "WriteCleanFull",
        0x18 => "WriteUniquePtl",
        0x19 => "WriteUniqueFull",
        0x1A => "WriteBackPtl",
        0x1B => "WriteBackFull",
        0x1C => "WriteNoSnpPtl",
        0x1D => "WriteNoSnpFull",
        0x26 => "ReadNotSharedDirty",
        _ => "other",
    }
}

fn rsp_valid(opc: u8) -> bool {
    matches!(opc, 0x0..=0xE | 0x10 | 0x11 | 0x14) && opc != 0xF
}
fn snp_valid(opc: u8) -> bool {
    matches!(opc, 0x00..=0x0D | 0x10..=0x17)
}
fn dat_valid(opc: u8) -> bool {
    matches!(opc, 0x0..=0x7 | 0xB | 0xC)
}

fn snp_name(opc: u8) -> &'static str {
    match opc {
        0x01 => "SnpShared",
        0x02 => "SnpClean",
        0x03 => "SnpOnce",
        0x04 => "SnpNotSharedDirty",
        0x07 => "SnpUnique",
        0x08 => "SnpCleanShared",
        0x09 => "SnpCleanInvalid",
        0x0A => "SnpMakeInvalid",
        0x11 => "SnpSharedFwd",
        0x12 => "SnpCleanFwd",
        0x13 => "SnpOnceFwd",
        0x14 => "SnpNotSharedDirtyFwd",
        0x17 => "SnpUniqueFwd",
        0x0D => "SnpDVMOp",
        _ => "SnpOther",
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// cache states and the tables that need them

/// CHI cache states (E.b 4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum St {
    I,
    UC,
    UCE,
    UD,
    UDP,
    SC,
    SD,
}

impl St {
    pub fn unique(self) -> bool {
        matches!(self, St::UC | St::UCE | St::UD | St::UDP)
    }
    pub fn dirty(self) -> bool {
        matches!(self, St::UD | St::UDP | St::SD)
    }
    pub fn valid(self) -> bool {
        self != St::I
    }
}

/// Permitted requester states when a request is sent (E.b Tables 4-4, 4-10, 4-16).
pub fn start_ok(opc: u8, s: St) -> bool {
    use St::*;
    match opc {
        op::READ_NO_SNP => s == I,
        op::READ_ONCE | op::READ_NOT_SHARED_DIRTY | op::READ_SHARED => matches!(s, I | UCE),
        op::READ_CLEAN | op::READ_UNIQUE => true,
        op::CLEAN_UNIQUE => s != UDP,
        op::MAKE_UNIQUE => matches!(s, UC | SD | SC | I | UCE),
        op::EVICT | op::CLEAN_INVALID | op::MAKE_INVALID => s == I,
        op::CLEAN_SHARED => matches!(s, UC | SC | I),
        op::WRITE_NO_SNP_PTL | op::WRITE_NO_SNP_FULL | op::WRITE_UNIQUE_PTL | op::WRITE_UNIQUE_FULL => s == I,
        op::WRITE_BACK_FULL | op::WRITE_CLEAN_FULL => matches!(s, UD | SD),
        op::WRITE_BACK_PTL => s == UDP,
        op::WRITE_EVICT_FULL => s == UC,
        _ => true,
    }
}

/// Permitted requester states at completion given the response `Resp` (E.b Tables 4-5, 4-11, 4-26 and 4.2.3).
pub fn final_ok(opc: u8, s: St, resp: u8) -> bool {
    use St::*;
    match opc {
        op::READ_NO_SNP | op::READ_ONCE => s == I,
        op::READ_CLEAN => matches!(s, UC | SC),
        op::READ_NOT_SHARED_DIRTY => matches!(s, UD | UC | SC) && state_of_data_resp(resp, s),
        op::READ_SHARED => matches!(s, UD | UC | SD | SC) && state_of_data_resp(resp, s),
        op::READ_UNIQUE => matches!(s, UD | UC) && state_of_data_resp(resp, s),
        op::CLEAN_UNIQUE => matches!(s, UD | UC | UCE),
        op::MAKE_UNIQUE => s == UD,
        op::CLEAN_SHARED => matches!(s, UC | SC | I),
        op::CLEAN_INVALID | op::MAKE_INVALID | op::EVICT => s == I,
        // I: a snoop took the line before the data was sent (CopyBackWrData_I)
        op::WRITE_CLEAN_FULL => matches!(s, UC | SC | I),
        op::WRITE_NO_SNP_PTL | op::WRITE_NO_SNP_FULL | op::WRITE_UNIQUE_PTL | op::WRITE_UNIQUE_FULL | op::WRITE_BACK_FULL | op::WRITE_BACK_PTL | op::WRITE_EVICT_FULL => s == I,
        _ => true,
    }
}

/// The final state a read response `Resp` (Table 4-25) allows.
fn state_of_data_resp(resp: u8, s: St) -> bool {
    use St::*;
    match resp & 7 {
        0b000 => s == I,
        0b001 => s == SC || s == I,
        0b010 => matches!(s, UC | UCE | SC | I),
        0b110 => matches!(s, UD | SD),
        0b111 => s == SD,
        _ => false,
    }
}

/// Snoop group for the Table 4-41 .. 4-44 transitions.
fn snoop_group(opc: u8) -> u8 {
    match opc {
        op::SNP_ONCE | op::SNP_ONCE_FWD => 0,
        op::SNP_CLEAN | op::SNP_SHARED | op::SNP_NOT_SHARED_DIRTY | op::SNP_SHARED_FWD | op::SNP_CLEAN_FWD | op::SNP_NOT_SHARED_DIRTY_FWD => 1,
        op::SNP_UNIQUE | op::SNP_UNIQUE_FWD => 2,
        op::SNP_CLEAN_SHARED => 3,
        op::SNP_CLEAN_INVALID | op::SNP_MAKE_INVALID => 4,
        _ => 5, // stash, SnpQuery, DVM
    }
}

/// Is `(from -> to)` with this response a row of Tables 4-41 .. 4-44? `dat` = response with data, `pd` = PassDirty.
pub fn snoop_row_ok(opc: u8, from: St, to: St, dat: bool, pd: bool, dngsd: bool) -> bool {
    use St::*;
    let g = snoop_group(opc);
    let ends_ok = match (g, from) {
        (_, I) => to == I,
        (0, UC) => matches!(to, UC | SC | I),
        (0, UCE) => matches!(to, UCE | I),
        (0, UD) => matches!(to, UD | SD | SC | I),
        (0, UDP) => matches!(to, UDP | I),
        (0, SC) => matches!(to, SC | I),
        (0, SD) => matches!(to, SD | SC | I),
        (1, UC) => matches!(to, SC | I),
        (1, UCE) | (1, UDP) => to == I,
        (1, UD) | (1, SD) => matches!(to, SC | I) || (to == SD && !dngsd),
        (1, SC) => matches!(to, SC | I),
        (3, UC) => matches!(to, UC | SC | I),
        (3, UCE) | (3, UDP) => to == I,
        (3, UD) => matches!(to, UC | SC | I),
        (3, SC) => matches!(to, SC | I),
        (3, SD) => matches!(to, SC | I),
        _ => to == I, // Unique, CleanInvalid, MakeInvalid
    };
    if !ends_ok {
        return false;
    }
    // dirty data must be returned (except SnpMakeInvalid) and PassDirty tracks the loss of dirtiness
    let dirty_from = from.dirty();
    if opc == op::SNP_MAKE_INVALID {
        return !dat;
    }
    if dirty_from && !dat {
        return false;
    }
    if pd != (dirty_from && !to.dirty()) {
        return false;
    }
    if from == UDP && !dat {
        return false;
    }
    true
}

/// Is `(Resp, FwdState)` a Forwarding snoop response permitted for forwarding snoop `opc` (E.b Tables 4-29, 4-31, 4-53, 4-54, 13-36)?
/// `dat` = `SnpRespData*Fwded` (DAT), otherwise `SnpResp*Fwded` (RSP).
pub fn fwd_row_ok(opc: u8, dat: bool, resp: u8, fwd: u8) -> bool {
    let (resp, fwd) = (resp & 7, fwd & 7);
    match opc {
        // the snoopee keeps no data for the Home, forwards Unique (Dirty with PassDirty to the Requester) and ends Invalid
        op::SNP_UNIQUE_FWD => !dat && resp == 0 && matches!(fwd, 0b010 | 0b110),
        op::SNP_SHARED_FWD | op::SNP_CLEAN_FWD | op::SNP_NOT_SHARED_DIRTY_FWD => {
            matches!((resp, fwd), (0b000 | 0b001 | 0b011, 0b001) | (0b000 | 0b001, 0b111)) || (dat && matches!((resp, fwd), (0b100 | 0b101, 0b001)))
        }
        _ => true,
    }
}

/// The Table 4-53 / 4-54 form of [`snoop_row_ok`] for a snoop whose data was forwarded to the Requester: the snoopee's Dirty line is
/// kept (final SD), passed to the Home (`pd_home`, with data) or passed to the Requester (`pd_req`), exactly one of the three.
pub fn snoop_row_ok_fwd(opc: u8, from: St, to: St, dat: bool, pd_home: bool, pd_req: bool, dngsd: bool) -> bool {
    // the end states and DoNotGoToSD are those of the non-forwarding twin; its data / PassDirty rules are replaced below
    if !snoop_row_ok(opc, from, to, true, from.dirty() && !to.dirty(), dngsd) {
        return false;
    }
    if pd_home && !dat {
        return false;
    }
    if from.dirty() {
        u8::from(to.dirty()) + u8::from(pd_home) + u8::from(pd_req) == 1
    } else {
        !pd_home && !pd_req
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// events

/// A CHI channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Ch {
    #[default]
    Req,
    Rsp,
    Snp,
    Dat,
}

impl Ch {
    pub const ALL: [Ch; 4] = [Ch::Req, Ch::Rsp, Ch::Snp, Ch::Dat];
    fn idx(self) -> usize {
        self as usize
    }
}

/// Direction of flit flow on a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    AtoB,
    BtoA,
}

impl Dir {
    fn idx(self) -> usize {
        self as usize
    }
}

/// One flit. Fields not used by a channel are zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flit {
    pub ch: Ch,
    pub src: u16,
    pub tgt: u16,
    pub txn: u16,
    /// Channel opcode (REQ: 7 bits).
    pub opcode: u8,
    /// `Resp[2:0]`.
    pub resp: u8,
    pub dbid: u16,
    pub data_id: u8,
    /// Byte enables of this beat.
    pub be: u64,
    pub pcrd: u8,
    pub addr: u64,
    /// Size encoding (bytes = 1 << size).
    pub size: u8,
    pub allow_retry: bool,
    pub order: u8,
    pub mem_attr: u8,
    pub snp_attr: bool,
    pub exp_ack: bool,
    pub excl: bool,
    pub ret_to_src: bool,
    pub dngsd: bool,
    /// Data payload of this beat (32 bytes as four words); not interpreted by the checker.
    pub data: [u64; 4],
    /// Unknown plane of `data` (bit set = that data bit is X / Z at the pins; the value bit reads 0). Not part of the flit layout: the
    /// foreign-module glue carries it beside the packed flit so unknown data passes through the nodes unchanged.
    pub xd: [u64; 4],
    /// REQ `ReturnNID` / `ReturnTxnID` (E.b 2.5.3, 2.5.4; Home to Subordinate only, zero elsewhere).
    pub ret_nid: u16,
    pub ret_txn: u16,
    /// DAT `HomeNID` (applicable in `CompData` / `DataSepResp`, E.b 2.5.5).
    pub home_nid: u16,
    /// SNP `FwdNID` / `FwdTxnID` (forwarding snoops, E.b 2.6.1).
    pub fwd_nid: u16,
    pub fwd_txn: u16,
    /// RSP `FwdState` (3 bits) / DAT `FwdState` (4 bits, E.b 13.10.45). In a REQ flit the `SnpAttr` bit is `DoDWT` for a write from Home to Subordinate (E.b 13.10.24).
    pub fwd_state: u8,
    /// RSP / DAT `RespErr` (0 Normal Okay, 1 Exclusive Okay, 2 Data Error, 3 Non-data Error; E.b 13.10.47).
    pub resp_err: u8,
}

/// Why a cache line changed state (cause of an [`Ev::State`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Completion of a request transaction with the opcode and the `Resp` of its data / completion response.
    Req { opc: u8, resp: u8 },
    /// A snoop answered with this response (`dat` = SnpRespData*, `resp` = Resp[2:0]).
    Snoop { opc: u8, dat: bool, resp: u8, dngsd: bool },
    /// A local store.
    Store,
}

/// One checker event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    Flit { link: usize, dir: Dir, flit: Flit },
    /// `LCRDV` pulse for the channel of direction `dir`.
    Lcrd { link: usize, dir: Dir, ch: Ch },
    /// `LINKACTIVEREQ` / `LINKACTIVEACK` of direction `dir` after a change.
    Active { link: usize, dir: Dir, req: bool, ack: bool },
    /// `FLITPEND` of channel `ch` of direction `dir` was high in this cycle (optional: a trace that never reports it is not checked for
    /// [`Rule::FlitPend`]).
    Pend { link: usize, dir: Dir, ch: Ch },
    /// An unknown (X / Z) bit on a link control signal (`FLITV`, `FLITPEND`, `LCRDV`, `LINKACTIVEREQ` / `ACK`) or on a field of a flit whose
    /// `FLITV` is set ([`Rule::UnknownCtl`]); `what` names the signal.
    Unknown { link: usize, what: String },
    /// Cache state report of Request Node `node` (optional).
    State { node: u16, addr: u64, from: St, to: St, why: Why },
}

/// One link (interface between two nodes).
#[derive(Clone, Copy, Debug)]
pub struct LinkCfg {
    /// Direction that carries the REQ channel (the Requester end is the source).
    pub req_dir: Dir,
    /// The link joins the Home to a Subordinate (REQ flits carry `ReturnNID` / `DoDWT`, E.b 2.5.3, 13.10.24).
    pub sn_link: bool,
}

/// Checker configuration.
#[derive(Clone, Debug)]
pub struct ChiCfg {
    pub links: Vec<LinkCfg>,
    /// Request Node links that receive `SnpDVMOp` (RN-F / RN-D); 0 = unknown (the completeness of the snoop round is not checked, DVM-5).
    pub dvm_links: u32,
    /// Data channel width in bytes (32 = 256 bit: a line is two beats).
    pub data_bytes: usize,
}

impl ChiCfg {
    pub fn new(links: Vec<LinkCfg>, data_bytes: usize) -> Self {
        ChiCfg { links, data_bytes, dvm_links: 0 }
    }
}

/// One reported violation.
#[derive(Clone, Debug)]
pub struct Violation {
    pub cycle: u64,
    pub rule: Rule,
    pub link: Option<usize>,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CHI {} {:?} ({}) at cycle {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle)?;
        if let Some(l) = self.link {
            write!(f, " link {l}")?;
        }
        write!(f, ": {}", self.msg)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker

#[derive(Clone, Debug)]
struct Pend {
    /// The last two cycles in which `FLITPEND` was reported high (`u64::MAX` = never).
    cur: u64,
    prev: u64,
}

impl Default for Pend {
    fn default() -> Self {
        Pend { cur: u64::MAX, prev: u64::MAX }
    }
}

#[derive(Clone, Debug, Default)]
struct Credit {
    held: u32,
    last_cycle: u64,
    last_n: u32,
}

#[derive(Clone, Debug)]
#[derive(Default)]
struct LinkDir {
    req: bool,
    ack: bool,
    credits: [Credit; 4],
    pend: [Pend; 4],
}


impl LinkDir {
    fn running(&self) -> bool {
        self.req && self.ack
    }
}

#[derive(Clone, Debug)]
struct Tx {
    flit: Flit,
    class: RClass,
    comp: bool,
    dbid: Option<u16>,
    dbid_resp: bool,
    data_mask: u8,
    data_resp: Option<u8>,
    wdata_mask: u8,
    wdata_done: bool,
    acked: bool,
    /// `HomeNID` of the data the transaction received (the target of its `CompAck`).
    home: Option<u16>,
    /// `SrcID` of the `DBIDResp` / `CompDBIDResp`: the target of the write data.
    dbid_src: Option<u16>,
    /// The 8-byte payload of a DVMOp (its write data).
    dvm_payload: Option<u64>,
    /// The key the `DBID` of a write response was registered under (the Requester is its target, which is not the SrcID of a request the Home sent for it).
    dbid_key: Option<TKey>,
}

#[derive(Clone, Debug)]
struct Retry {
    link: usize,
    flit: Flit,
    pcrd: u8,
}

#[derive(Clone, Debug)]
struct Snp {
    opc: u8,
    data_mask: u8,
    /// SrcID of the snoop (the Home).
    src: u16,
    /// `FwdNID` / `FwdTxnID` of a forwarding snoop.
    fwd: Option<(u16, u16)>,
    /// SnpDVMOp: the parts seen (bit 0 = Addr[0] clear, bit 1 = set) and the DVMOp request they carry.
    dvm_mask: u8,
    dvm_key: Option<TKey>,
    /// The data the snoopee forwarded to the Requester: beats seen, `Resp`, complete.
    fdata_mask: u8,
    fdata_resp: Option<u8>,
    fdata_done: bool,
    /// The snoop response was a Forwarded one (done, with its `FwdState`).
    resp_done: bool,
    fwd_state: Option<u8>,
}

type TKey = (usize, u16, u16);

/// The CHI protocol checker. Feed it [`Ev`] events; read [`Checker::violations`].
pub struct Checker {
    cfg: ChiCfg,
    cycle: u64,
    dirs: Vec<[LinkDir; 2]>,
    active: BTreeMap<TKey, Tx>,
    dbids: BTreeMap<TKey, TKey>,
    retries: Vec<Retry>,
    grants: BTreeMap<TKey, u32>,
    snoops: BTreeMap<(usize, u16), Snp>,
    reported: BTreeMap<(u16, u64), St>,
    /// Direct responses of a Subordinate: (link, `ReturnNID`, `ReturnTxnID`) of a Home to Subordinate request -> that request.
    ret_index: BTreeMap<TKey, TKey>,
    /// Requests that already got a Forwarding snoop (one RN-F only, E.b 4.3).
    fwd_seen: BTreeSet<TKey>,
    /// The snoops of each DVMOp request: (link, TxnID, answered).
    dvm_snoops: BTreeMap<TKey, Vec<(usize, u16, bool)>>,
    saw_state: bool,
    saw_pend: bool,
    /// Every event with its cycle, in order, when a test or a replay driver switches it on (`Some`).
    pub tap: Option<Vec<(u64, Ev)>>,
    pub violations: Vec<Violation>,
    /// Event counts per request / snoop name (coverage assertions).
    pub counts: BTreeMap<&'static str, u64>,
}

impl Checker {
    pub fn new(cfg: ChiCfg) -> Self {
        let n = cfg.links.len();
        Checker {
            cfg,
            cycle: 0,
            dirs: (0..n).map(|_| [LinkDir::default(), LinkDir::default()]).collect(),
            active: BTreeMap::new(),
            dbids: BTreeMap::new(),
            retries: Vec::new(),
            grants: BTreeMap::new(),
            snoops: BTreeMap::new(),
            reported: BTreeMap::new(),
            ret_index: BTreeMap::new(),
            fwd_seen: BTreeSet::new(),
            dvm_snoops: BTreeMap::new(),
            saw_state: false,
            saw_pend: false,
            violations: Vec::new(),
            tap: None,
            counts: BTreeMap::new(),
        }
    }
    pub fn cfg(&self) -> &ChiCfg {
        &self.cfg
    }
    /// The Request Node links that receive SnpDVMOp (bit per link); enables the completeness check of DVM-5.
    pub fn set_dvm_links(&mut self, mask: u32) {
        self.cfg.dvm_links = mask;
    }
    pub fn fired(&self, r: Rule) -> bool {
        self.violations.iter().any(|v| v.rule == r)
    }
    pub fn fired_count(&self, r: Rule) -> usize {
        self.violations.iter().filter(|v| v.rule == r).count()
    }
    #[cfg_attr(feature = "mutation", track_caller)]
    fn viol(&mut self, rule: Rule, link: Option<usize>, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(Violation { cycle: self.cycle, rule, link, msg });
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
            Ev::Lcrd { link, dir, ch } => self.on_lcrd(link, dir, ch),
            Ev::Active { link, dir, req, ack } => self.on_active(link, dir, req, ack),
            Ev::Flit { link, dir, flit } => self.on_flit(link, dir, flit),
            Ev::Pend { link, dir, ch } => self.on_pend(link, dir, ch),
            Ev::Unknown { link, what } => self.viol(Rule::UnknownCtl, Some(link), format!("unknown value on {what}")),
            Ev::State { node, addr, from, to, why } => self.on_state(node, addr, from, to, why),
        }
    }

    fn on_lcrd(&mut self, link: usize, dir: Dir, ch: Ch) {
        let cycle = self.cycle;
        let d = &mut self.dirs[link][dir.idx()];
        let running = d.running();
        let c = &mut d.credits[ch.idx()];
        c.held += 1;
        if c.last_cycle == cycle {
            c.last_n += 1;
        } else {
            c.last_cycle = cycle;
            c.last_n = 1;
        }
        let held = c.held;
        if !running && !(d.ack && !d.req) {
            self.viol(Rule::CreditInactive, Some(link), format!("L-credit on {ch:?} while the link is not RUN"));
        }
        if u64::from(held) > crate::lim("chi_credit_max", 15) {
            self.viol(Rule::CreditOverflow, Some(link), format!("{held} credits outstanding on {ch:?}"));
        }
    }

    fn on_active(&mut self, link: usize, dir: Dir, req: bool, ack: bool) {
        let d = &mut self.dirs[link][dir.idx()];
        let prev = (d.req, d.ack);
        d.req = req;
        d.ack = ack;
        let ok = matches!((prev, (req, ack)), ((false, false), (true, false)) | ((true, false), (true, true)) | ((true, true), (false, true)) | ((false, true), (false, false)))
            || prev == (req, ack);
        let held: Vec<u32> = d.credits.iter().map(|c| c.held).collect();
        if !ok {
            self.viol(Rule::LinkStateSeq, Some(link), format!("LINKACTIVE {prev:?} -> {:?}", (req, ack)));
        }
        if (req, ack) == (false, false) && prev != (false, false) && held.iter().any(|h| *h > 0) {
            self.viol(Rule::CreditLeak, Some(link), format!("link reached STOP with credits held {held:?}"));
        }
    }

    fn on_pend(&mut self, link: usize, dir: Dir, ch: Ch) {
        self.saw_pend = true;
        let cycle = self.cycle;
        let p = &mut self.dirs[link][dir.idx()].pend[ch.idx()];
        if p.cur != cycle {
            p.prev = p.cur;
            p.cur = cycle;
        }
    }

    fn on_flit(&mut self, link: usize, dir: Dir, f: Flit) {
        let cycle = self.cycle;
        if self.saw_pend {
            // E.b 14.4: FLITPEND is asserted exactly one cycle before a flit is sent
            let p = &self.dirs[link][dir.idx()].pend[f.ch.idx()];
            let ok = p.cur.wrapping_add(1) == cycle || (p.cur == cycle && p.prev.wrapping_add(1) == cycle);
            if !ok {
                self.viol(Rule::FlitPend, Some(link), format!("{:?} flit without FLITPEND in the cycle before", f.ch));
            }
        }
        // link layer
        let d = &mut self.dirs[link][dir.idx()];
        let running = d.running();
        let state_ok = running || (!d.req && d.ack);
        let c = &mut d.credits[f.ch.idx()];
        let mut lnk = None;
        if c.held == 0 {
            lnk = Some((Rule::NoCredit, format!("{:?} flit with no L-credit", f.ch)));
        } else {
            let same = if c.last_cycle == cycle { c.last_n } else { 0 };
            if c.held <= same {
                lnk = Some((Rule::CreditSameCycle, format!("{:?} flit uses a credit received this cycle", f.ch)));
            }
            c.held -= 1;
        }
        if let Some((r, m)) = lnk {
            self.viol(r, Some(link), m);
        }
        if !state_ok {
            self.viol(Rule::FlitInactive, Some(link), format!("{:?} flit while the link is not active", f.ch));
        }
        if f.opcode == 0 {
            return; // link flit: carries no protocol content (E.b 13.11)
        }
        let valid = match f.ch {
            Ch::Req => req_class(f.opcode).is_some(),
            Ch::Rsp => rsp_valid(f.opcode),
            Ch::Snp => snp_valid(f.opcode),
            Ch::Dat => dat_valid(f.opcode),
        };
        if !valid {
            self.viol(Rule::ReservedOpcode, Some(link), format!("{:?} opcode {:#x}", f.ch, f.opcode));
            return;
        }
        let from_req = dir == self.cfg.links[link].req_dir;
        match f.ch {
            Ch::Req => self.on_req(link, f),
            Ch::Snp => self.on_snp(link, f),
            Ch::Rsp | Ch::Dat => {
                if from_req {
                    self.on_requester_resp(link, f)
                } else {
                    self.on_completer_resp(link, f)
                }
            }
        }
    }

    // ----- requests -------------------------------------------------------------------------------------------------------------

    fn on_req(&mut self, link: usize, f: Flit) {
        let Some(class) = req_class(f.opcode) else { return };
        self.bump(req_name(f.opcode));
        if class == RClass::PCrdReturn {
            let k = (link, f.src, u16::from(f.pcrd));
            match self.grants.get_mut(&k) {
                Some(n) if *n > 0 => *n -= 1,
                _ => self.viol(Rule::PCrdReturnNoCredit, Some(link), format!("PCrdReturn type {} with no PCrdGrant held", f.pcrd)),
            }
            return;
        }
        if class == RClass::Prefetch {
            return;
        }
        self.check_req_fields(link, &f);
        self.check_return_fields(link, &f);
        if class == RClass::Atomic {
            self.check_atomic_req(link, &f);
        }
        if class == RClass::Dvm {
            self.check_dvm_req(link, &f);
        }

        // retry protocol
        if !f.allow_retry {
            match self.retries.iter().position(|r| r.link == link && r.flit.src == f.src && r.flit.addr == f.addr && r.flit.opcode == f.opcode) {
                None => {
                    let pending = self.active.values().any(|t| t.flit.src == f.src && t.flit.addr == f.addr && t.flit.opcode == f.opcode);
                    if pending {
                        self.viol(Rule::ResendBeforeCredit, Some(link), format!("{} resent before its RetryAck", req_name(f.opcode)));
                    } else {
                        self.viol(Rule::AllowRetryFirst, Some(link), format!("{} with AllowRetry=0 and no pending retry", req_name(f.opcode)));
                    }
                }
                Some(i) => {
                    let r = self.retries.remove(i);
                    let held = self.grants.get(&(link, f.src, u16::from(r.pcrd))).copied().unwrap_or(0);
                    if held == 0 {
                        self.viol(Rule::ResendBeforeCredit, Some(link), format!("resend of {} before a PCrdGrant of type {}", req_name(f.opcode), r.pcrd));
                    } else if let Some(n) = self.grants.get_mut(&(link, f.src, u16::from(r.pcrd))) {
                        *n -= 1;
                    }
                    let same = f.size == r.flit.size && f.mem_attr == r.flit.mem_attr && f.snp_attr == r.flit.snp_attr && f.order == r.flit.order && f.exp_ack == r.flit.exp_ack && f.excl == r.flit.excl;
                    if f.pcrd != r.pcrd || !same {
                        self.viol(Rule::ResendFields, Some(link), format!("resend of {} pcrd {} (RetryAck {}), same fields {same}", req_name(f.opcode), f.pcrd, r.pcrd));
                    }
                }
            }
        } else if f.pcrd != 0 {
            self.viol(Rule::AllowRetryFirst, Some(link), format!("first attempt with PCrdType {}", f.pcrd));
        }

        // requester state (only when the model / monitor reports cache states); a resend after RetryAck may find the line gone (E.b 2.11)
        if self.saw_state && (f.allow_retry || class != RClass::WriteCb) {
            let s = self.reported.get(&(f.src, f.addr >> 6)).copied().unwrap_or(St::I);
            if !start_ok(f.opcode, s) {
                self.viol(Rule::StartState, Some(link), format!("{} from state {s:?}", req_name(f.opcode)));
            }
        }
        if class == RClass::Ext {
            return;
        }

        // identifiers
        let key = (link, f.src, f.txn);
        if self.active.contains_key(&key) {
            self.viol(Rule::TxnIdBusy, Some(link), format!("TxnID {:#x} of node {} reused while outstanding", f.txn, f.src));
        }
        self.dvm_snoops.remove(&key);
        let n = self.active.keys().filter(|k| k.0 == link && k.1 == f.src).count();
        if n as u64 >= crate::lim("chi_max_outstanding", 1024) {
            self.viol(Rule::MaxOutstanding, Some(link), format!("{} outstanding transactions", n + 1));
        }
        let dwt = f.snp_attr && matches!(f.opcode, op::WRITE_NO_SNP_PTL | op::WRITE_NO_SNP_FULL);
        if self.cfg.links[link].sn_link && f.ret_nid != f.src && (matches!(f.opcode, op::READ_NO_SNP) || dwt) {
            self.ret_index.insert((link, f.ret_nid, f.ret_txn), key);
        }
        self.active.insert(key, Tx { flit: f, class, comp: false, dbid: None, dbid_resp: false, data_mask: 0, data_resp: None, wdata_mask: 0, wdata_done: false, acked: false, home: None, dbid_src: None, dbid_key: None, dvm_payload: None });
    }

    /// DMT-1: `ReturnNID` / `ReturnTxnID` are zero except in the Home to Subordinate requests that use them, where they name the Home
    /// (this request's SrcID / TxnID) or the original Requester (a request that is outstanding at another link).
    fn check_return_fields(&mut self, link: usize, f: &Flit) {
        use op::*;
        let o = f.opcode;
        let sn = self.cfg.links[link].sn_link;
        let applicable = sn && (matches!(o, READ_NO_SNP | 0x11) || is_atomic(o) || (matches!(o, WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL) && f.snp_attr));
        if !applicable {
            if f.ret_nid != 0 || f.ret_txn != 0 {
                self.viol(Rule::RetFields, Some(link), format!("{} with ReturnNID {} / ReturnTxnID {:#x}: inapplicable, must be zero", req_name(o), f.ret_nid, f.ret_txn));
            }
            return;
        }
        let home = f.ret_nid == f.src && f.ret_txn == f.txn;
        // E.b 2.5.3 / 2.5.4: the data of a non-store atomic comes back to the Home with the Home's TxnID; an AtomicStore may carry any value
        if is_atomic(o) {
            if !is_atomic_store(o) && !home {
                self.viol(Rule::RetFields, Some(link), format!("{}: ReturnNID {} / ReturnTxnID {:#x} must be the Home's own SrcID / TxnID", req_name(o), f.ret_nid, f.ret_txn));
            }
            return;
        }
        let requester = self.active.iter().any(|(k, t)| k.0 != link && k.1 == f.ret_nid && k.2 == f.ret_txn && matches!(t.class, RClass::Read | RClass::WriteNcb));
        let excl_req = !home && self.active.iter().any(|(k, t)| k.0 != link && k.1 == f.ret_nid && k.2 == f.ret_txn && t.flit.excl);
        if excl_req {
            self.viol(Rule::ExclDirect, Some(link), format!("{}: the data of an Exclusive read goes straight from the Subordinate (ReturnNID {})", req_name(o), f.ret_nid));
        }
        if !home && !requester {
            self.viol(Rule::RetFields, Some(link), format!("{}: ReturnNID {} / ReturnTxnID {:#x} name neither the Home nor an outstanding Requester", req_name(o), f.ret_nid, f.ret_txn));
        }
    }

    /// ATM-1: the Size of an atomic is 1, 2, 4 or 8 bytes (AtomicCompare: 2 .. 32), its address is aligned to the data size (AtomicCompare: to half of Size, the
    /// compare value), and it has no `ExpCompAck` (E.b 2.10.5 Table 2-16, 4.2.5).
    fn check_atomic_req(&mut self, link: usize, f: &Flit) {
        let o = f.opcode;
        let cmp = o == 0x39;
        let (lo, hi) = if cmp { (1, 5) } else { (0, 3) };
        let mut bad = Vec::new();
        if f.size < lo || f.size > hi {
            bad.push(format!("Size {} bytes", 1u32 << f.size.min(7)));
        } else {
            let al = if cmp { 1u64 << (f.size - 1) } else { 1u64 << f.size };
            if f.addr & (al - 1) != 0 {
                bad.push(format!("address {:#x} not aligned to {al} bytes", f.addr));
            }
        }
        if f.exp_ack {
            bad.push("ExpCompAck set".to_string());
        }
        if !bad.is_empty() {
            self.viol(Rule::AtomicReq, Some(link), format!("{}: {}", req_name(o), bad.join("; ")));
        }
    }

    /// DVM-1 (request) and DVM-4: a DVMOp is 8 bytes, has Addr[3] = 0, a defined type in Addr[13:11], no ExpCompAck / Excl, cacheable attributes of zero; a Sync
    /// is only sent after every earlier DVMOp of the Requester got its Comp (E.b 8.1, Table 8-1, 8.1.2, Table 8-8).
    fn check_dvm_req(&mut self, link: usize, f: &Flit) {
        let mut bad = Vec::new();
        let ty = (f.addr >> 11) & 7;
        if f.size != 3 {
            bad.push(format!("Size {}", f.size));
        }
        if f.addr >> 3 & 1 != 0 {
            bad.push("Addr[3] set".to_string());
        }
        if ty > crate::lim("chi_dvm_type_max", 4) {
            bad.push(format!("DVMOp type {ty} is reserved"));
        }
        // Table 8-7 / 8-8: Addr[41] is Range (zero in a non-TLBI) and Addr[42] Num[4], inapplicable and zero in every DVMOp that is not a TLBI (E.b 8.2.2)
        if ty != 0 && f.addr >> 41 & 3 != 0 {
            bad.push("Range / Num[4] set in a non-TLBI DVMOp".to_string());
        }
        if f.exp_ack || f.excl || f.mem_attr != 0 {
            bad.push("ExpCompAck / Excl / MemAttr not zero".to_string());
        }
        if !bad.is_empty() {
            self.viol(Rule::DvmReq, Some(link), format!("DVMOp: {}", bad.join("; ")));
        }
        if ty == 4 && self.active.iter().any(|(k, t)| k.0 == link && k.1 == f.src && t.class == RClass::Dvm) {
            self.viol(Rule::DvmSyncOrder, Some(link), format!("DVMOp(Sync) from node {} while an earlier DVMOp has no Comp yet", f.src));
        }
    }

    fn check_req_fields(&mut self, link: usize, f: &Flit) {
        use op::*;
        let o = f.opcode;
        if o == DVM_OP {
            return;
        }
        let atomic = is_atomic(o);
        let line_sized = !atomic && !matches!(o, READ_NO_SNP | WRITE_UNIQUE_PTL | WRITE_NO_SNP_PTL | WRITE_BACK_PTL | 0x11);
        if u64::from(f.size) > crate::lim("chi_size_max", 6) || (line_sized && f.size != 6) {
            self.viol(Rule::ReqSize, Some(link), format!("{} Size {}", req_name(o), f.size));
        }
        // an atomic from the Home to a Subordinate has SnpAttr 0 (E.b 2.9.4)
        let snoopable = !matches!(o, READ_NO_SNP | WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL | CLEAN_SHARED | CLEAN_INVALID | MAKE_INVALID | 0x11 | 0x13 | 0x27) && !(atomic && self.cfg.links[link].sn_link);
        let mut bad = Vec::new();
        // the SnpAttr bit of a write from Home to Subordinate is DoDWT (E.b 13.10.24)
        let dodwt = self.cfg.links[link].sn_link && matches!(o, WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL);
        if matches!(o, READ_NO_SNP | WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL) && f.snp_attr && !dodwt {
            bad.push("SnpAttr=1 on a non-snoopable request");
        }
        if atomic && self.cfg.links[link].sn_link && f.snp_attr {
            bad.push("SnpAttr=1 on an atomic to a Subordinate");
        }
        if snoopable && !f.snp_attr {
            bad.push("SnpAttr=0 on a snoopable request");
        }
        if snoopable && f.snp_attr && !matches!(f.mem_attr, 0b0101 | 0b1101) {
            bad.push("snoopable request without Cacheable MemAttr");
        }
        let need_ack = matches!(o, READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | READ_UNIQUE | CLEAN_UNIQUE | MAKE_UNIQUE);
        let no_ack = matches!(o, EVICT | CLEAN_SHARED | CLEAN_INVALID | MAKE_INVALID | WRITE_BACK_FULL | WRITE_BACK_PTL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL);
        if (need_ack && !f.exp_ack) || (no_ack && f.exp_ack) {
            bad.push("ExpCompAck not as the request requires");
        }
        // the bit of Excl is SnoopMe in an atomic
        let excl_ok = atomic || matches!(o, READ_NO_SNP | READ_CLEAN | READ_NOT_SHARED_DIRTY | READ_SHARED | CLEAN_UNIQUE | WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL);
        if f.excl && !excl_ok {
            bad.push("Excl on a request that does not take it");
        }
        let order_ok = match o {
            READ_ONCE | WRITE_UNIQUE_PTL | WRITE_UNIQUE_FULL => matches!(f.order, 0 | 2),
            READ_NO_SNP | WRITE_NO_SNP_PTL | WRITE_NO_SNP_FULL => true,
            _ => f.order == 0,
        };
        if !order_ok {
            bad.push("Order not permitted for the request");
        }
        if !bad.is_empty() {
            self.viol(Rule::ReqAttrs, Some(link), format!("{}: {}", req_name(o), bad.join("; ")));
        }
    }

    // ----- responses ------------------------------------------------------------------------------------------------------------

    fn on_completer_resp(&mut self, link: usize, f: Flit) {
        use op::*;
        if f.ch == Ch::Rsp && f.opcode == PCRD_GRANT {
            *self.grants.entry((link, f.tgt, u16::from(f.pcrd))).or_insert(0) += 1;
            return;
        }
        if f.ch == Ch::Rsp && matches!(f.opcode, SNP_RESP | SNP_RESP_FWDED) {
            return;
        }
        let mut key = (link, f.tgt, f.txn);
        let direct = self.ret_index.get(&key).copied();
        if let Some(k) = direct {
            key = k;
        }
        let Some(mut tx) = self.active.remove(&key) else {
            self.viol(Rule::UnexpectedResp, Some(link), format!("{:?} opcode {:#x} for unknown transaction (tgt {}, txn {:#x})", f.ch, f.opcode, f.tgt, f.txn));
            return;
        };
        let name = req_name(tx.flit.opcode);
        // EXC-1: Exclusive Okay is only given to a transaction that has the Excl attribute set (E.b 6.3.1)
        if f.resp_err & 3 == 1 && !tx.flit.excl {
            self.viol(Rule::ExclOkay, Some(link), format!("{name} without Excl answered with Exclusive Okay (opcode {:#x})", f.opcode));
        }
        if direct.is_some() {
            self.check_direct(link, &tx, &f);
        }
        let mut keep = true;
        match (f.ch, f.opcode) {
            (Ch::Rsp, RETRY_ACK) => {
                if !tx.flit.allow_retry {
                    self.viol(Rule::RespNotForReq, Some(link), format!("RetryAck for {name} with AllowRetry=0"));
                }
                self.retries.push(Retry { link, flit: tx.flit.clone(), pcrd: f.pcrd });
                keep = false;
            }
            (Ch::Rsp, READ_RECEIPT) => {
                if tx.class != RClass::Read {
                    self.viol(Rule::RespNotForReq, Some(link), format!("ReadReceipt for {name}"));
                }
            }
            (Ch::Rsp, COMP) | (Ch::Rsp, COMP_DBID_RESP) | (Ch::Rsp, DBID_RESP) | (Ch::Rsp, DBID_RESP_ORD) => {
                self.on_write_completion(link, &mut tx, &f, name);
            }
            (Ch::Rsp, RESP_SEP_DATA) | (Ch::Dat, COMP_DATA) | (Ch::Dat, DATA_SEP_RESP) => {
                if tx.class != RClass::Read && tx.class != RClass::Ext && !(tx.class == RClass::Atomic && f.ch == Ch::Dat) {
                    self.viol(Rule::RespNotForReq, Some(link), format!("{:?} opcode {:#x} for {name}", f.ch, f.opcode));
                } else if tx.class == RClass::Read {
                    self.on_read_data(link, &mut tx, &f, name);
                } else if tx.class == RClass::Atomic {
                    self.on_atomic_data(link, &mut tx, &f, name);
                }
            }
            _ => {
                if tx.class != RClass::Ext {
                    self.viol(Rule::RespNotForReq, Some(link), format!("{:?} opcode {:#x} for {name}", f.ch, f.opcode));
                }
            }
        }
        if keep {
            self.settle(key, tx);
        }
    }

    /// DVM-5: the Comp of a Sync DVMOp is sent after every recipient of its SnpDVMOp answered (and, when the recipients are known, after all of them were
    /// snooped), E.b 8.1.1 / 8.1.2.
    fn check_dvm_comp(&mut self, link: usize, tx: &Tx) {
        if (tx.flit.addr >> 11) & 7 != 4 {
            return;
        }
        let key = (link, tx.flit.src, tx.flit.txn);
        let snooped = self.dvm_snoops.get(&key).cloned().unwrap_or_default();
        let mut bad = Vec::new();
        if snooped.iter().any(|s| !s.2) {
            bad.push("a SnpDVMOp of it is still unanswered".to_string());
        }
        let want = self.cfg.dvm_links & !(1u32 << link);
        let have = snooped.iter().fold(0u32, |m, s| m | 1 << s.0);
        if want != 0 && have & want != want {
            bad.push(format!("Request Nodes {:#b} were not snooped", want & !have));
        }
        if !bad.is_empty() {
            self.viol(Rule::DvmCompOrder, Some(link), format!("Comp of DVMOp(Sync) of node {}: {}", tx.flit.src, bad.join("; ")));
        }
    }

    /// ATM-2: the data of AtomicLoad / Swap / Compare: CompData_I (the value is not cached), one packet carrying the original value, byte enables on exactly that
    /// value at the position the address gives it (E.b 2.10.5, 4.2.5, 4.7.4 Table 4-40).
    fn on_atomic_data(&mut self, link: usize, tx: &mut Tx, f: &Flit, name: &str) {
        let o = tx.flit.opcode;
        let mut bad = Vec::new();
        if is_atomic_store(o) {
            bad.push("CompData for an AtomicStore".to_string());
        }
        if f.resp & 7 != 0 {
            bad.push(format!("CompData with Resp {:#b}, the atomic's data is not cached (I)", f.resp & 7));
        }
        let (n_in, _, (beat, lane), _) = atomic_geom(o, tx.flit.addr, tx.flit.size);
        let (want, id_ok) = self.atomic_packet_be(f.data_id, beat * 32 + lane, n_in);
        if f.be != want || !id_ok {
            bad.push(format!("DataID {} BE {:#x}, expected BE {want:#x} (a packet holding the {n_in}-byte value) for the {}-byte channel", f.data_id, f.be, self.cfg.data_bytes));
        }
        if tx.comp {
            bad.push("second CompData".to_string());
        }
        if !bad.is_empty() {
            self.viol(Rule::AtomicResp, Some(link), format!("{name}: {}", bad.join("; ")));
        }
        tx.comp = true;
    }

    /// DMT-2: a response the Subordinate sends to the node named by `ReturnNID`: SrcID is the request's target, `HomeNID` / `DBID` are the
    /// request's SrcID / TxnID, and the data carries UC (E.b 2.6.1 Figure 2-23, Table 3-1, 4.7.1).
    fn check_direct(&mut self, link: usize, tx: &Tx, f: &Flit) {
        use op::*;
        let mut bad = Vec::new();
        if f.src != tx.flit.tgt {
            bad.push(format!("SrcID {} is not the Subordinate {} the request went to", f.src, tx.flit.tgt));
        }
        if f.ch == Ch::Dat && matches!(f.opcode, COMP_DATA | DATA_SEP_RESP) {
            if f.home_nid != tx.flit.src {
                bad.push(format!("HomeNID {} is not the request's SrcID {}", f.home_nid, tx.flit.src));
            }
            if f.dbid != tx.flit.txn {
                bad.push(format!("DBID {:#x} is not the request's TxnID {:#x}", f.dbid, tx.flit.txn));
            }
            if f.resp & 7 != 0b010 {
                bad.push(format!("direct data carries Resp {:#b}, not UC", f.resp));
            }
        }
        if !bad.is_empty() {
            self.viol(Rule::DirectIds, Some(link), format!("{}: {}", req_name(tx.flit.opcode), bad.join("; ")));
        }
        // DWT-1: DoDWT = 1 is answered with a DBIDResp to ReturnNID and a separate Comp to the Home, never with a CompDBIDResp
        if f.ch == Ch::Rsp && f.opcode == COMP_DBID_RESP {
            self.viol(Rule::DwtResponses, Some(link), format!("{} with DoDWT = 1 answered by CompDBIDResp to the ReturnNID", req_name(tx.flit.opcode)));
        }
    }

    fn on_write_completion(&mut self, link: usize, tx: &mut Tx, f: &Flit, name: &str) {
        use op::*;
        let class = tx.class;
        let is_comp = matches!(f.opcode, COMP | COMP_DBID_RESP);
        let has_dbid = matches!(f.opcode, DBID_RESP | DBID_RESP_ORD | COMP_DBID_RESP);
        let ok_class = match f.opcode {
            COMP => matches!(class, RClass::Dataless | RClass::WriteNcb | RClass::Atomic | RClass::Dvm),
            _ => matches!(class, RClass::WriteNcb | RClass::WriteCb | RClass::Atomic | RClass::Dvm),
        };
        // ATM-2: AtomicStore completes with Comp, the other atomics with CompData (E.b 2.3.3)
        if class == RClass::Atomic && is_comp && !is_atomic_store(tx.flit.opcode) {
            self.viol(Rule::AtomicResp, Some(link), format!("{name} completed with Comp / CompDBIDResp instead of CompData"));
        }
        if class == RClass::WriteCb && matches!(f.opcode, COMP | DBID_RESP | DBID_RESP_ORD) {
            self.viol(Rule::CopyBackCombined, Some(link), format!("{name} answered with opcode {:#x} instead of CompDBIDResp", f.opcode));
            return;
        }
        if !ok_class {
            self.viol(Rule::RespNotForReq, Some(link), format!("RSP opcode {:#x} for {name}", f.opcode));
            return;
        }
        if (is_comp && tx.comp) || (has_dbid && tx.dbid_resp) {
            self.viol(Rule::DuplicateResp, Some(link), format!("second completion / DBIDResp for {name}"));
            return;
        }
        if is_comp {
            tx.comp = true;
            if class == RClass::Dvm {
                self.check_dvm_comp(link, tx);
            }
            let ok = match tx.flit.opcode {
                // an Exclusive CleanUnique that failed (Normal Okay) changes no state: any Resp (E.b 6.3.3)
                CLEAN_UNIQUE => (tx.flit.excl && f.resp_err & 3 != 1) || matches!(f.resp & 7, 0b010 | 0b110),
                MAKE_UNIQUE => f.resp & 7 == 0b110,
                _ => f.resp & 7 == 0 || class == RClass::Dataless && !matches!(tx.flit.opcode, EVICT),
            };
            if !ok {
                self.viol(Rule::DatalessRespState, Some(link), format!("{name} completed with Resp {:#b}", f.resp));
            }
        }
        let key = (link, f.tgt, f.dbid);
        let me = (link, tx.flit.src, tx.flit.txn);
        if class != RClass::Dataless
            && let Some(prev) = tx.dbid
                && prev != f.dbid {
                    self.viol(Rule::CompDbidSame, Some(link), format!("DBID {} differs from the other response's DBID {prev}", f.dbid));
                }
        if has_dbid {
            if f.opcode == COMP_DBID_RESP && tx.flit.snp_attr && self.cfg.links[link].sn_link && class == RClass::WriteNcb {
                self.viol(Rule::DwtResponses, Some(link), format!("{name} with DoDWT = 1 answered by CompDBIDResp"));
            }
            tx.dbid_src = Some(f.src);
            tx.dbid_key = Some((link, f.tgt, f.dbid));
            tx.dbid_resp = true;
            tx.dbid = Some(f.dbid);
            if self.dbids.get(&key).is_some_and(|o| *o != me) {
                self.viol(Rule::DbidUnique, Some(link), format!("DBID {} already live for node {}", f.dbid, f.tgt));
            }
            self.dbids.insert(key, me);
        } else if tx.dbid.is_none() {
            tx.dbid = Some(f.dbid);
            if class == RClass::Dataless && tx.flit.exp_ack {
                self.dbids.insert(key, me);
            }
        }
    }

    /// The byte enables a packet of `DataID` id must carry for the byte window `[lo, lo + n)` of the line, and whether the packet is a legal one of this channel that
    /// holds a byte of the window (E.b 2.10.4 Table 2-15: a packet starts at byte `16 * DataID` and is `data_bytes` wide; 2.10.5: the window is all valid data).
    fn atomic_packet_be(&self, id: u8, lo: usize, n: usize) -> (u64, bool) {
        let (db, start) = (self.cfg.data_bytes, usize::from(id) * 16);
        let be = (0..db.min(64)).fold(0u64, |m, k| if (lo..lo + n).contains(&(start + k)) { m | 1 << k } else { m });
        (be, id < 4 && usize::from(id) % (db / 16).max(1) == 0 && be != 0)
    }

    /// Track one data beat; returns `Some(complete)` or `None` on a beat error.
    fn data_beat(&mut self, link: usize, mask: &mut u8, resp: &mut Option<u8>, f: &Flit, size: u8, addr: Option<u64>) -> Option<bool> {
        let bytes = 1usize << size.min(6);
        let db = self.cfg.data_bytes;
        let nbeats = (bytes / db).max(1);
        // DataID is Addr[5:4] of the packet's lowest byte (E.b 2.10.4, Table 2-15): a packet of `db` bytes spans `step` 16-byte chunks, so the legal DataIDs of
        // a channel are the multiples of `step` below 4 (128 bit: 0..=3, 256 bit: 0 and 2, 512 bit: 0)
        let step = (db / 16).max(1);
        let id = usize::from(f.data_id);
        let id_ok = id < 4
            && id % step == 0
            && match addr {
                // the packets of the transfer lie in its container: the Size-aligned (at least one packet wide) part of the line that holds Addr
                Some(a) => {
                    let span = bytes.max(db);
                    let lo = ((a as usize & 63) & !(span - 1)) >> 4;
                    (lo..lo + span / 16).contains(&id)
                }
                None => true,
            };
        let bit = 1u8 << (id / step).min(7);
        if !id_ok || *mask & bit != 0 {
            self.viol(Rule::DataBeats, Some(link), format!("data beat DataID {} (mask {:#b})", f.data_id, *mask));
            return None;
        }
        if let Some(r) = *resp
            && r != f.resp {
                self.viol(Rule::DataBeats, Some(link), format!("Resp changes between beats of one transfer: {r:#b} -> {:#b}", f.resp));
            }
        *resp = Some(f.resp);
        *mask |= bit;
        Some(mask.count_ones() as usize == nbeats)
    }

    fn on_read_data(&mut self, link: usize, tx: &mut Tx, f: &Flit, name: &str) {
        use op::*;
        let o = tx.flit.opcode;
        let allowed: &[u8] = match o {
            READ_NO_SNP | READ_ONCE => &[0b000, 0b010],
            READ_CLEAN => &[0b001, 0b010],
            READ_NOT_SHARED_DIRTY => &[0b001, 0b010, 0b110],
            READ_SHARED => &[0b001, 0b010, 0b110, 0b111],
            READ_UNIQUE => &[0b010, 0b110],
            _ => &[0, 1, 2, 6, 7],
        };
        if !allowed.contains(&(f.resp & 7)) {
            self.viol(Rule::ReadRespState, Some(link), format!("{name} answered with Resp {:#b}", f.resp));
        }
        if f.ch == Ch::Dat {
            tx.home = Some(f.home_nid);
            let (mut mask, mut resp) = (tx.data_mask, tx.data_resp);
            if let Some(done) = self.data_beat(link, &mut mask, &mut resp, f, tx.flit.size, Some(tx.flit.addr)) {
                tx.data_mask = mask;
                tx.data_resp = resp;
                if done {
                    tx.comp = true;
                }
            }
        }
        if tx.flit.exp_ack && tx.dbid.is_none() {
            let key = (link, tx.flit.src, f.dbid);
            if let Some(other) = self.dbids.get(&key)
                && *other != (link, tx.flit.src, tx.flit.txn) {
                    self.viol(Rule::DbidUnique, Some(link), format!("DBID {} already live for node {}", f.dbid, tx.flit.src));
                }
            tx.dbid = Some(f.dbid);
            self.dbids.insert(key, (link, tx.flit.src, tx.flit.txn));
        }
    }

    fn on_requester_resp(&mut self, link: usize, f: Flit) {
        use op::*;
        if f.ch == Ch::Rsp && matches!(f.opcode, SNP_RESP | SNP_RESP_FWDED) || f.ch == Ch::Dat && matches!(f.opcode, SNP_RESP_DATA | SNP_RESP_DATA_PTL | SNP_RESP_DATA_FWDED) {
            self.on_snp_resp(link, f);
            return;
        }
        if f.ch == Ch::Dat && f.opcode == COMP_DATA {
            self.on_fwd_data(link, f);
            return;
        }
        if f.ch == Ch::Rsp && f.opcode != COMP_ACK {
            self.viol(Rule::RespNotForReq, Some(link), format!("RSP opcode {:#x} sent by a Requester", f.opcode));
            return;
        }
        let Some(&tkey) = self.dbids.get(&(link, f.src, f.txn)) else {
            let rule = if f.ch == Ch::Dat { Rule::WriteDataId } else { Rule::UnexpectedResp };
            self.viol(rule, Some(link), format!("{:?} opcode {:#x} with TxnID {:#x} matching no DBID of node {}", f.ch, f.opcode, f.txn, f.src));
            return;
        };
        let Some(mut tx) = self.active.remove(&tkey) else { return };
        let name = req_name(tx.flit.opcode);
        match (f.ch, f.opcode) {
            (Ch::Rsp, COMP_ACK) => {
                if !tx.flit.exp_ack {
                    self.viol(Rule::CompAckUnexpected, Some(link), format!("CompAck for {name} with ExpCompAck=0"));
                } else if tx.acked {
                    self.viol(Rule::DuplicateResp, Some(link), format!("second CompAck for {name}"));
                }
                if let Some(h) = tx.home
                    && f.tgt != h
                {
                    self.viol(Rule::CompAckTarget, Some(link), format!("CompAck for {name} sent to node {} but the data's HomeNID is {h}", f.tgt));
                }
                tx.acked = true;
            }
            (Ch::Dat, NON_COPY_BACK_WR_DATA) | (Ch::Dat, WRITE_DATA_CANCEL) | (Ch::Dat, COPY_BACK_WR_DATA) | (Ch::Dat, NCB_WR_DATA_COMP_ACK) => {
                self.on_write_data(link, &mut tx, &f, name);
            }
            _ => self.viol(Rule::RespNotForReq, Some(link), format!("DAT opcode {:#x} sent by a Requester", f.opcode)),
        }
        self.settle(tkey, tx);
    }

    fn on_write_data(&mut self, link: usize, tx: &mut Tx, f: &Flit, name: &str) {
        use op::*;
        let o = tx.flit.opcode;
        let cb = tx.class == RClass::WriteCb;
        let ok_op = if cb { f.opcode == COPY_BACK_WR_DATA } else if matches!(tx.class, RClass::Atomic | RClass::Dvm) { f.opcode == NON_COPY_BACK_WR_DATA } else { tx.class == RClass::WriteNcb && matches!(f.opcode, NON_COPY_BACK_WR_DATA | WRITE_DATA_CANCEL | NCB_WR_DATA_COMP_ACK) };
        if !ok_op {
            self.viol(Rule::RespNotForReq, Some(link), format!("write data opcode {:#x} for {name}", f.opcode));
            return;
        }
        if tx.wdata_done {
            self.viol(Rule::WriteDataId, Some(link), format!("write data of {name} sent twice"));
            return;
        }
        if !tx.dbid_resp {
            self.viol(Rule::WriteDataId, Some(link), format!("write data of {name} before DBIDResp"));
        } else if let Some(s) = tx.dbid_src
            && f.tgt != s
        {
            self.viol(Rule::WriteDataTarget, Some(link), format!("write data of {name} sent to node {} but the DBIDResp came from node {s}", f.tgt));
        }
        if f.opcode == NCB_WR_DATA_COMP_ACK {
            if !tx.flit.exp_ack {
                self.viol(Rule::CompAckUnexpected, Some(link), format!("NCBWrDataCompAck for {name} with ExpCompAck=0"));
            }
            tx.acked = true;
        }
        // state / byte enables
        let state_ok = match f.opcode {
            COPY_BACK_WR_DATA => match o {
                WRITE_EVICT_FULL => matches!(f.resp & 7, 0b000..=0b010),
                _ => matches!(f.resp & 7, 0b000 | 0b001 | 0b010 | 0b110 | 0b111),
            },
            _ => f.resp & 7 == 0,
        };
        if !state_ok {
            self.viol(Rule::WriteDataState, Some(link), format!("{name}: {:#x} with Resp {:#b}", f.opcode, f.resp));
        }
        // DVM-1: the payload of a DVMOp is 8 bytes: DataID 0 and only BE[7:0] (E.b Table 8-2)
        if tx.class == RClass::Dvm {
            if f.be != 0xFF || f.data_id != 0 {
                self.viol(Rule::DvmReq, Some(link), format!("{name}: payload DataID {} BE {:#x}, expected DataID 0 BE 0xff", f.data_id, f.be));
            }
            // Table 8-2 / 8-8: Data[55:51] is unused and "unused bits must be zero"; Num[3:0] (Data[3:0], no address bit shares them) is inapplicable and zero in
            // every DVMOp that is not a TLBI (E.b 8.2.2, Level Hint in TLBI Operations; Scale, TTL and TG share Data[9:4] with address bits and are not checked)
            let (tlbi, d) = ((tx.flit.addr >> 11) & 7 == 0, f.data[0]);
            if d >> 51 & 0x1F != 0 || (!tlbi && d & 0xF != 0) {
                self.viol(Rule::DvmReq, Some(link), format!("{name}: payload {d:#x} has unused bits (Data[55:51]) or Num[3:0] of a non-TLBI DVMOp set"));
            }
            tx.dvm_payload = Some(d);
        }
        // ATM-3: the byte enables of an atomic's data are exactly its outbound window (all valid data, E.b 2.10.5, 4.2.5)
        if tx.class == RClass::Atomic {
            let (_, n_out, _, (beat, lane)) = atomic_geom(o, tx.flit.addr, tx.flit.size);
            let (want, id_ok) = self.atomic_packet_be(f.data_id, beat * 32 + lane, n_out);
            if f.be != want || !id_ok {
                self.viol(Rule::AtomicData, Some(link), format!("{name}: DataID {} BE {:#x}, expected BE {want:#x} (a packet holding the {n_out}-byte window) for the {}-byte channel", f.data_id, f.be, self.cfg.data_bytes));
            }
        }
        let beat_mask = if self.cfg.data_bytes >= 64 { u64::MAX } else { (1u64 << self.cfg.data_bytes) - 1 };
        let full = matches!(o, WRITE_NO_SNP_FULL | WRITE_UNIQUE_FULL | WRITE_BACK_FULL | WRITE_CLEAN_FULL | WRITE_EVICT_FULL);
        let be_ok = if f.opcode == WRITE_DATA_CANCEL {
            f.be == 0
        } else if full && !(f.opcode == COPY_BACK_WR_DATA && f.resp & 7 == 0) {
            f.be & beat_mask == beat_mask
        } else {
            true
        };
        if !be_ok {
            self.viol(Rule::ByteEnables, Some(link), format!("{name}: byte enables {:#x} on {:#x}", f.be, f.opcode));
        }
        // E.b 2.10.3: byte enables outside the data window of Addr and Size (the Size-aligned container of Addr) must be deasserted
        if f.opcode != COPY_BACK_WR_DATA && tx.flit.size < 6 && tx.class != RClass::Dvm {
            let (sz, db) = (1u64 << tx.flit.size, self.cfg.data_bytes as u64);
            let (lo, beat) = (tx.flit.addr & !(sz - 1), (tx.flit.addr & !63) + u64::from(f.data_id) * 16);
            let bad = (0..db.min(64)).any(|k| f.be >> k & 1 != 0 && !(lo..lo + sz).contains(&(beat + k)));
            if bad {
                self.viol(Rule::ByteEnables, Some(link), format!("{name}: byte enables {:#x} outside the window of Addr {:#x} Size {}", f.be, tx.flit.addr, tx.flit.size));
            }
        }
        let (mut mask, mut resp) = (tx.wdata_mask, None);
        let addr = if tx.class == RClass::Dvm { None } else { Some(tx.flit.addr) };
        if let Some(done) = self.data_beat(link, &mut mask, &mut resp, f, tx.flit.size, addr) {
            tx.wdata_mask = mask;
            if done {
                tx.wdata_done = true;
                // the data of an atomic is in: the DBID is free again (its CompData may still be on its way, E.b 2.5.9)
                if tx.class == RClass::Atomic
                    && let Some(k) = tx.dbid_key.take()
                {
                    self.dbids.remove(&k);
                    tx.dbid = None;
                }
            }
        }
    }

    /// Completion test: remove the transaction when nothing more is expected, else put it back.
    fn settle(&mut self, key: TKey, tx: Tx) {
        let done = match tx.class {
            RClass::Read => tx.comp && (!tx.flit.exp_ack || tx.acked),
            RClass::Dataless => tx.comp && (!tx.flit.exp_ack || tx.acked),
            RClass::WriteNcb => tx.comp && tx.dbid_resp && tx.wdata_done && (!tx.flit.exp_ack || tx.acked),
            RClass::WriteCb => tx.comp && tx.wdata_done,
            RClass::Atomic => tx.comp && tx.dbid_resp && tx.wdata_done,
            RClass::Dvm => tx.comp && tx.dbid_resp && tx.wdata_done,
            _ => false,
        };
        if done {
            self.ret_index.retain(|_, v| *v != key);
            self.dvm_snoops.remove(&key);
            self.fwd_seen.remove(&key);
            if let Some(k) = tx.dbid_key {
                self.dbids.remove(&k);
            } else if let Some(d) = tx.dbid {
                self.dbids.remove(&(key.0, tx.flit.src, d));
            }
        } else {
            self.active.insert(key, tx);
        }
    }

    // ----- snoops ---------------------------------------------------------------------------------------------------------------

    /// One part of a SnpDVMOp (E.b 8.1.1, 8.1.3, Table 8-8): both parts carry the same TxnID, Addr[0] (flit bit 3) tells them apart, the payload of both is the
    /// request's packed as Table 8-8 gives ([`snp_dvm_parts`]), RetToSrc / DoNotGoToSD are zero (DVM-2).
    fn on_dvm_snoop(&mut self, link: usize, f: Flit) {
        let part = ((f.addr >> 3) & 1) as u8;
        let mut bad = Vec::new();
        if f.ret_to_src || f.dngsd {
            bad.push("RetToSrc / DoNotGoToSD set".to_string());
        }
        let mut s = self.snoops.remove(&(link, f.txn)).unwrap_or(Snp { opc: f.opcode, data_mask: 0, src: f.src, fwd: None, dvm_mask: 0, dvm_key: None, fdata_mask: 0, fdata_resp: None, fdata_done: false, resp_done: false, fwd_state: None });
        if s.opc != f.opcode {
            bad.push(format!("TxnID {:#x} already used by another snoop", f.txn));
        }
        if s.dvm_mask & (1 << part) != 0 {
            bad.push(format!("part {} sent twice", part + 1));
        }
        s.dvm_mask |= 1 << part;
        // the request this part belongs to: the part is exactly what E.b Tables 8-8 / 8-9 make of that request's address and data (Addr, FwdNID = Range / Num, VMIDExt)
        let is_part = |t: &Tx| {
            t.class == RClass::Dvm
                && t.dvm_payload.is_some_and(|p| {
                    let (a, n, v) = snp_dvm_parts(t.flit.addr, p, crate::chi_pin::ADDR_BITS)[usize::from(part)];
                    (f.addr, f.fwd_nid, f.fwd_txn) == (a, n, u16::from(v))
                })
        };
        if s.dvm_key.is_none() {
            let hit = self.active.iter().find(|(k, t)| k.0 != link && is_part(t));
            s.dvm_key = hit.map(|(k, _)| *k);
            match s.dvm_key {
                Some(k) => self.dvm_snoops.entry(k).or_default().push((link, f.txn, false)),
                None => bad.push("its payload matches no DVMOp whose data the Miscellaneous Node holds".to_string()),
            }
        } else if let Some(k) = s.dvm_key
            && !self.active.get(&k).is_some_and(is_part)
        {
            bad.push(format!("part {} does not carry the payload of its DVMOp", part + 1));
        }
        if !bad.is_empty() {
            self.viol(Rule::DvmSnoop, Some(link), format!("SnpDVMOp part {}: {}", part + 1, bad.join("; ")));
        }
        self.snoops.insert((link, f.txn), s);
    }

    /// DVM-3: the answer to a SnpDVMOp is one `SnpResp` (RSP, Resp I) per transaction, sent after both parts arrived (E.b 8.1.1, 8.1.3, Table 8-5).
    fn on_dvm_snoop_resp(&mut self, link: usize, f: &Flit, s: &Snp) {
        let mut bad = Vec::new();
        if f.ch != Ch::Rsp || f.opcode != op::SNP_RESP || f.resp != 0 {
            bad.push(format!("{:?} opcode {:#x} Resp {:#b}: a SnpDVMOp is answered with SnpResp_I", f.ch, f.opcode, f.resp));
        }
        if s.dvm_mask != 0b11 {
            bad.push(format!("answered after part mask {:#b}: both parts must arrive first", s.dvm_mask));
        }
        if !bad.is_empty() {
            self.viol(Rule::DvmSnoopResp, Some(link), bad.join("; "));
        }
        if let Some(k) = s.dvm_key
            && let Some(v) = self.dvm_snoops.get_mut(&k)
            && let Some(e) = v.iter_mut().find(|e| e.0 == link && e.1 == f.txn)
        {
            e.2 = true;
        }
        self.snoops.remove(&(link, f.txn));
    }

    fn on_snp(&mut self, link: usize, f: Flit) {
        self.bump(snp_name(f.opcode));
        if f.opcode == op::SNP_DVM_OP {
            return self.on_dvm_snoop(link, f);
        }
        if self.snoops.contains_key(&(link, f.txn)) {
            self.viol(Rule::SnpTxnIdBusy, Some(link), format!("snoop TxnID {:#x} reused while unanswered", f.txn));
        }
        let fwd_op = matches!(f.opcode, op::SNP_SHARED_FWD | op::SNP_CLEAN_FWD | op::SNP_ONCE_FWD | op::SNP_NOT_SHARED_DIRTY_FWD | op::SNP_UNIQUE_FWD);
        // DCT-1: FwdNID / FwdTxnID of a Forwarding snoop are the SrcID / TxnID of the read it serves (not exclusive, one snoop per request)
        if fwd_op {
            let req = self.active.iter().find(|(k, t)| k.1 == f.fwd_nid && k.2 == f.fwd_txn && k.0 != link && t.class == RClass::Read).map(|(k, t)| (*k, t.flit.excl));
            match req {
                None => self.viol(Rule::FwdSnoopFields, Some(link), format!("{}: FwdNID {} / FwdTxnID {:#x} name no outstanding read", snp_name(f.opcode), f.fwd_nid, f.fwd_txn)),
                Some((k, excl)) => {
                    if excl {
                        self.viol(Rule::ExclDirect, Some(link), format!("{} for an Exclusive read (E.b 6.3.1: no DCT when it passes)", snp_name(f.opcode)));
                    }
                    if !self.fwd_seen.insert(k) {
                        self.viol(Rule::FwdSnoopFields, Some(link), format!("second Forwarding snoop for the read of node {} txn {:#x}", k.1, k.2));
                    }
                }
            }
            if f.opcode == op::SNP_UNIQUE_FWD && f.ret_to_src {
                self.viol(Rule::FwdSnoopFields, Some(link), "SnpUniqueFwd with RetToSrc set".to_string());
            }
        } else if f.fwd_nid != 0 || f.fwd_txn != 0 {
            self.viol(Rule::FwdSnoopFields, Some(link), format!("{} carries FwdNID {} / FwdTxnID {:#x}", snp_name(f.opcode), f.fwd_nid, f.fwd_txn));
        }
        let s = Snp { opc: f.opcode, data_mask: 0, src: f.src, fwd: fwd_op.then_some((f.fwd_nid, f.fwd_txn)), dvm_mask: 0, dvm_key: None, fdata_mask: 0, fdata_resp: None, fdata_done: false, resp_done: false, fwd_state: None };
        self.snoops.insert((link, f.txn), s);
    }

    /// DCT-2: `CompData` sent by a snooped RN-F to the Requester: TgtID / TxnID are the snoop's FwdNID / FwdTxnID, `HomeNID` its SrcID, `DBID` its
    /// TxnID (E.b 2.6.1 Figure 2-25); it matches the `FwdState` of the snoop response (DCT-3).
    fn on_fwd_data(&mut self, link: usize, f: Flit) {
        let key = (link, f.dbid);
        let Some(mut s) = self.snoops.remove(&key) else {
            self.viol(Rule::FwdDataIds, Some(link), format!("CompData from a Request Node whose DBID {:#x} names no snoop", f.dbid));
            return;
        };
        let Some((nid, txn)) = s.fwd else {
            self.viol(Rule::FwdDataIds, Some(link), format!("CompData forwarded for a snoop ({}) that is not a Forwarding snoop", snp_name(s.opc)));
            self.snoops.insert(key, s);
            return;
        };
        let mut bad = Vec::new();
        if f.tgt != nid || f.txn != txn {
            bad.push(format!("TgtID {} / TxnID {:#x} are not the snoop's FwdNID {nid} / FwdTxnID {txn:#x}", f.tgt, f.txn));
        }
        if f.home_nid != s.src {
            bad.push(format!("HomeNID {} is not the snoop's SrcID {}", f.home_nid, s.src));
        }
        if !bad.is_empty() {
            self.viol(Rule::FwdDataIds, Some(link), format!("{}: {}", snp_name(s.opc), bad.join("; ")));
        }
        let (mut mask, mut resp) = (s.fdata_mask, s.fdata_resp);
        if let Some(done) = self.data_beat(link, &mut mask, &mut resp, &f, 6, None) {
            s.fdata_mask = mask;
            s.fdata_resp = resp;
            s.fdata_done = done;
        }
        self.finish_fwd_snoop(link, f.dbid, s);
    }

    /// The Forwarding snoop of `(link, txn)` is over once its response and the forwarded data are both seen (in either order).
    fn finish_fwd_snoop(&mut self, link: usize, txn: u16, s: Snp) {
        if s.resp_done && s.fdata_done {
            if s.fdata_resp.map(|r| r & 7) != s.fwd_state {
                self.viol(Rule::FwdRespRow, Some(link), format!("{}: CompData forwarded with Resp {:?} but the response says FwdState {:?}", snp_name(s.opc), s.fdata_resp, s.fwd_state));
            }
        } else {
            self.snoops.insert((link, txn), s);
        }
    }

    fn on_snp_resp(&mut self, link: usize, f: Flit) {
        use op::*;
        let Some(s) = self.snoops.get(&(link, f.txn)).cloned() else {
            self.viol(Rule::SnpRespUnexpected, Some(link), format!("{:?} opcode {:#x} answers no snoop (TxnID {:#x})", f.ch, f.opcode, f.txn));
            return;
        };
        if s.opc == op::SNP_DVM_OP {
            return self.on_dvm_snoop_resp(link, &f, &s);
        }
        let dat = f.ch == Ch::Dat;
        let fwded = (f.ch == Ch::Rsp && f.opcode == SNP_RESP_FWDED) || (dat && f.opcode == SNP_RESP_DATA_FWDED);
        if fwded && s.fwd.is_none() {
            self.viol(Rule::FwdRespRow, Some(link), format!("forwarded response to the non-forwarding {}", snp_name(s.opc)));
        } else if fwded && !fwd_row_ok(s.opc, dat, f.resp, f.fwd_state) {
            self.viol(Rule::FwdRespRow, Some(link), format!("{}: Resp {:#b} / FwdState {:#b} is no row of Tables 4-29, 4-31, 4-53, 4-54", snp_name(s.opc), f.resp & 7, f.fwd_state & 7));
        }
        let state = f.resp & 3;
        let pd = f.resp & 4 != 0;
        let mut bad = Vec::new();
        if pd && !dat {
            bad.push("PassDirty without data");
        }
        if dat && matches!(s.opc, SNP_MAKE_INVALID | SNP_MAKE_INVALID_STASH | SNP_STASH_UNIQUE | SNP_STASH_SHARED | SNP_QUERY) {
            bad.push("data for a snoop that must not return it");
        }
        match snoop_group(s.opc) {
            1 if state == 2 => bad.push("Unique final state for a Clean / Shared snoop"),
            2 | 4 if state != 0 => bad.push("valid final state for an invalidating snoop"),
            3 if state == 3 => bad.push("Dirty final state for SnpCleanShared"),
            _ => {}
        }
        if !bad.is_empty() {
            self.viol(Rule::SnpRespKind, Some(link), format!("{}: {}", snp_name(s.opc), bad.join("; ")));
        }
        if dat {
            let mut mask = s.data_mask;
            let mut resp = None;
            let done = self.data_beat(link, &mut mask, &mut resp, &f, 6, None);
            if done == Some(false) {
                if let Some(e) = self.snoops.get_mut(&(link, f.txn)) {
                    e.data_mask = mask;
                }
                return;
            }
        }
        if fwded && s.fwd.is_some() {
            // the response is in; the forwarded CompData may follow (or have come before)
            if let Some(mut e) = self.snoops.remove(&(link, f.txn)) {
                e.resp_done = true;
                e.fwd_state = Some(f.fwd_state & 7);
                self.finish_fwd_snoop(link, f.txn, e);
            }
            return;
        }
        self.snoops.remove(&(link, f.txn));
    }

    // ----- state reports --------------------------------------------------------------------------------------------------------

    fn on_state(&mut self, node: u16, addr: u64, from: St, to: St, why: Why) {
        let line = addr >> 6;
        self.saw_state = true;
        match why {
            Why::Req { opc, resp } => {
                if !final_ok(opc, to, resp) {
                    self.viol(Rule::ReqEndState, None, format!("{} ended {from:?} -> {to:?} with Resp {resp:#b}", req_name(opc)));
                }
            }
            Why::Snoop { opc, dat, resp, dngsd } => {
                // bit 3 of the reported `resp`: the data was forwarded to the Requester; bit 4: and its Dirty ownership passed with it
                let ok = if resp & 8 != 0 { snoop_row_ok_fwd(opc, from, to, dat, resp & 4 != 0, resp & 0x10 != 0, dngsd) } else { snoop_row_ok(opc, from, to, dat, resp & 4 != 0, dngsd) };
                if !ok {
                    self.viol(Rule::SnpTransition, None, format!("{} {from:?} -> {to:?} (data {dat}, Resp {resp:#b})", snp_name(opc)));
                }
            }
            Why::Store => {}
        }
        if to == St::I {
            self.reported.remove(&(node, line));
        } else {
            self.reported.insert((node, line), to);
        }
        let holders: Vec<(u16, St)> = self.reported.iter().filter(|((_, l), _)| *l == line).map(|((n, _), s)| (*n, *s)).collect();
        if holders.len() as u64 > crate::lim("chi_swmr_holders", 1) && holders.iter().any(|(_, s)| s.unique()) {
            self.viol(Rule::UniqueNotExclusive, None, format!("line {line:#x} held {holders:?}"));
        }
        if holders.iter().filter(|(_, s)| s.dirty()).count() as u64 > crate::lim("chi_dirty_max", 1) {
            self.viol(Rule::TwoDirtyOwners, None, format!("line {line:#x} held {holders:?}"));
        }
    }

    /// End of the run: everything still outstanding is reported (SYS-1, RSP-6, LNK-6 on stopped links).
    pub fn finish(&mut self) {
        let mut keys: Vec<TKey> = self.active.keys().copied().collect();
        keys.sort();
        for k in keys {
            let tx = &self.active[&k];
            let name = req_name(tx.flit.opcode);
            let waiting_ack = tx.flit.exp_ack && !tx.acked && tx.comp;
            if waiting_ack {
                self.viol(Rule::CompAckMissing, Some(k.0), format!("{name} (node {}, txn {:#x}) never received its CompAck", k.1, k.2));
            } else {
                self.viol(Rule::OutstandingAtEnd, Some(k.0), format!("{name} (node {}, txn {:#x}) never completed", k.1, k.2));
            }
        }
        if !self.retries.is_empty() {
            self.viol(Rule::OutstandingAtEnd, None, format!("{} retried requests never resent", self.retries.len()));
        }
        if !self.snoops.is_empty() {
            self.viol(Rule::OutstandingAtEnd, None, format!("{} snoops never answered", self.snoops.len()));
        }
        let credits: u32 = self.grants.values().sum();
        if credits > 0 {
            self.viol(Rule::OutstandingAtEnd, None, format!("{credits} PCrdGrant credits never used or returned"));
        }
        for l in 0..self.dirs.len() {
            for d in 0..2 {
                let s = &self.dirs[l][d];
                if !s.req && !s.ack && s.credits.iter().any(|c| c.held > 0) {
                    self.viol(Rule::CreditLeak, Some(l), "stopped link holds credits at the end".to_string());
                }
            }
        }
    }
}
