// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-TL: a from-scratch AXI4-Stream protocol checker for the four `pcie4_uscale_plus` user interfaces (CQ/CC/RQ/RC),
//! gate CHK-TL of `docs/design/pcie-tl-shell.md`.
//!
//! Feed one [`Sample`] per clock edge (the values present at the edge: `tvalid`/`tready`/`tdata`/`tkeep`/`tlast`/`tuser` of
//! all four interfaces plus the sideband ports) to [`Checker::sample`]; read back [`Checker::violations`] and
//! [`Checker::summary`]. Every rule is a named [`Rule`] whose doc comment cites its PG213 source (section numbers are those
//! of `docs/ref/pg213-axis.md`). The checker is passive and direction-agnostic: it checks the model-driven interfaces (CQ,
//! RC) and the user-driven ones (CC, RQ) with the same framing rules, so a violation by the shell or by the user's RTL is
//! reported alike.
//!
//! Evaluation points. Cross-cycle handshake rules and X/Z rules run every cycle. Per-beat content rules (tkeep, tuser
//! fields, parity) run when a beat transfers (`tvalid && tready`); packet rules (descriptor, length, byte enables, limits,
//! split completions, tags, credits) run when the `tlast` beat transfers. A beat that is never accepted is therefore only
//! covered by the handshake and X rules. After a per-beat tkeep violation the packet is no longer interpreted (its
//! packet-level rules are skipped) so one defect is reported once. With `AxiConfig::straddle` an interface has no
//! packets: a stream deframer (`straddle.rs`, rules S1-S15 of `STRADDLE.md`) cuts TLPs out of the beats using the
//! `is_sop*`/`is_eop*` markers, the marker rules are the `Straddle*` [`Rule`]s, and the per-packet rules run when each TLP
//! ends (reported at the beat it ends in).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::bits::{desc_bits, get_bits};
use crate::straddle::{BadKind, Decoder};
use crate::tlprules::{edge_first, edge_last, first_lower_bits, msg_rule_at, read_byte_count};
use pcie_rev::SpecRev;
use crate::tuser::{field, tuser_width};
use crate::{
    Alignment, AxiConfig, Beat, CcDesc, Error, Interface, RcDesc, RequestType, Width, payload_start, rq_descriptor_tag,
};

/// One protocol rule. The doc comment of each variant gives its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    // ---- handshake (every cycle)
    /// `tvalid` dropped before its beat was accepted: "The sender must hold data and `tvalid` while `tready` is low"
    /// (section 3.2).
    TvalidDrop,
    /// `tvalid` low in the middle of a packet: "`tvalid` of the sender stays asserted for the whole packet", deasserting it
    /// mid-packet on CC/RQ is an error and the core nullifies the TLP (section 3.2; tables 1.2-1.5 "held high for whole
    /// packet").
    TvalidMidPacket,
    /// `tdata` changed while `tvalid && !tready` (section 3.2: do not change `tdata` while `tready` is low).
    StableTdata,
    /// `tkeep` changed while `tvalid && !tready` (section 3.2).
    StableTkeep,
    /// `tlast` changed while `tvalid && !tready` (section 3.2).
    StableTlast,
    /// `tuser` changed while `tvalid && !tready` (section 3.2 "tuser sampled fields"; section 3.5: `discontinue` must hold
    /// until `tready`). The whole vector is compared, the AXI4-Stream stability rule.
    StableTuser,
    // ---- four-state
    /// X/Z on `tvalid` (any cycle). Decision TL7 of the design doc.
    XTvalid,
    /// X/Z on `tready`: the handshake is undefined (not stated by PG213; AXI4-Stream requires driven handshakes).
    XTready,
    /// X/Z on `tdata` while `tvalid` is high (TL7).
    XTdata,
    /// X/Z on `tkeep` while `tvalid` is high (TL7).
    XTkeep,
    /// X/Z on `tlast` while `tvalid` is high (TL7).
    XTlast,
    /// X/Z on `tuser` while `tvalid` is high (TL7).
    XTuser,
    /// X/Z on a sideband port (np_req, np_req_count, rq_tag*, rq_seq_num*, cfg_max_*); TL7 applied to the sideband.
    XSideband,
    /// A sample vector (`tdata`/`tuser` words) does not have the length the configured width implies. A testbench bug.
    BadSampleShape,
    // ---- tkeep / framing (per beat)
    /// `tkeep` zero, or not contiguous from bit 0: "Bits are 1 contiguously from the first descriptor Dword ..." (3.2).
    TkeepNotContiguous,
    /// `tkeep` bits set above the width (64/128-bit: "[7:2]/[7:4] driven 0", tables 1.2, 1.3, 1.5).
    TkeepAboveWidth,
    /// Partial `tkeep` before the last beat: "A bit may be 0 only in the last beat" (3.2).
    TkeepPartialBeforeLast,
    // ---- descriptor / length (per packet)
    /// The packet ends before its descriptor (16 B CQ/RQ, 12 B CC/RC) is complete: the descriptor is first (3.2, 3.3).
    DescriptorTruncated,
    /// Request Type[3:0] of a CQ/RQ descriptor is the reserved 1111 (section 2.1).
    BadRequestType,
    /// Dword Count of a memory/I-O/atomic/locked request is 0 or above 1024 (sections 2.2, 2.4; 3.2 zero-length = count 1).
    BadDwordCount,
    /// Payload DWs (counted across beats, plus the alignment mode's gap) differ from the descriptor's Dword Count: the
    /// packet length must be `payload start + count` (3.1, 3.2, 3.3). RC with an error code other than 0/1 and RC
    /// address-aligned offsets are checked loosely, see README.
    LengthMismatch,
    /// A gap DW between descriptor and payload (address-aligned mode) is not null: "Gaps are null-filled" (3.1).
    GapNotNull,
    /// RQ `addr_offset` out of range: must be 0 in Dword-aligned mode and below the bus's DWs per beat (below 4 at 512
    /// bits) in address-aligned mode (tables 1.4 `addr_offset`; 3.1; README KNOWN_GAPS 3).
    AddrOffsetRange,
    /// CQ/RC start-of-packet flag (`sop` / `is_sop[0]` / `is_sof_0`) not exactly on the first beat of a packet
    /// (tables 1.2, 1.5; 3.3 "`is_sop[0]` / `sop` marks the beat carrying the first descriptor byte").
    SopMismatch,
    /// CQ 512-bit `is_eop[0]`/`is_eop0_ptr` do not mark the last beat and its last DW (table 1.2, `is_eop`).
    EopMismatch,
    /// A straddle-only tuser field is non-zero while straddle is off: second-TLP/pointer fields "always 0" otherwise
    /// (tables 1.2-1.5; 3.4).
    StraddleFieldNonZero,
    /// Unused tuser bits not 0 at 64/128 bits (`byte_en`, and `parity` when checked: "[31:16] fixed 0", "[31:8] fixed 0";
    /// tables 1.2, 1.5).
    TuserUnusedNonZero,
    /// Odd parity per byte of `tdata` wrong (tables 1.2-1.5). Checked only when [`AxiConfig::parity`] is set; RC covers the
    /// descriptor bytes and the `byte_en` bytes only (3.7).
    ParityError,
    // ---- byte enables
    /// 1-DW request (memory/I-O/config) with `last_be` non-zero: "For 1-Dword memory read or write drive 0" (table 1.4;
    /// 3.2).
    LastBeOnSingleDw,
    /// Memory request of 2 or more DWs with `first_be` or `last_be` zero (PCIe Base Specification; PG213 3.2 only allows the
    /// all-zero form for the zero-length 1-DW case).
    BeZeroOnMultiDw,
    /// Memory request of 3 or more DWs whose `first_be`/`last_be` are not contiguous edge patterns (3.2 "otherwise they must
    /// be contiguous"). 1- and 2-DW requests may be non-contiguous.
    BeNotContiguous,
    /// CQ atomic or message-with-payload without `first_be = last_be = 1111` (table 1.2). Vendor rule: the Base Specification
    /// (2.2.7.1) makes the AtomicOp byte enables Reserved, so any value is legal on the wire.
    AtomicMsgBeNotOnes,
    /// I/O or Configuration request whose Dword Count is not 1: "Length[9:0] must be 00 0000 0001b" (PCIe Base 6.0, 2.2.7.1).
    IoCfgLength,
    /// I/O or Configuration request with TC other than 0 or Attr[1:0] other than 00: "TC[2:0] must be 000b", "Attr[1:0] must be
    /// 00b" (PCIe Base 6.0, 2.2.7.1).
    IoCfgTcAttr,
    /// I/O request with an address above 4 GB: I/O requests "use 32-bit Addressing" (PCIe Base 6.0, 2.2.7.1, Figure 2-32).
    IoAddr32,
    /// AtomicOp Dword Count not an architected operand size: FetchAdd/Swap 1 or 2 DW, CAS 2, 4 or 8 DW (PCIe Base 6.0, 2.2.7.1,
    /// Table 2-15; a Completer treats any other length as a Malformed TLP).
    AtomicLength,
    /// AtomicOp address not naturally aligned to the operand size (CAS: half the Length): "must be naturally aligned with the
    /// operand size" (PCIe Base 6.0, 2.2.7.1).
    AtomicAlign,
    /// Message request breaking a rule of its message code: TC other than 0 (INTx, PM, error, Unlock, Set_Slot_Power_Limit, LTR,
    /// OBFF: 2.2.8.1-2.2.8.5, 2.2.8.8, 2.2.8.9), routing r[2:0] other than the code's (Tables 2-21, 2-23, 2-24, 2-26, 2-27), or a payload
    /// where the message has none / not exactly 1 DW (Set_Slot_Power_Limit).
    MsgRule,
    /// `byte_en` (CQ/RC) set for a descriptor, gap or beyond-`tkeep` byte: "not set for descriptor bytes" (tables 1.2, 1.5;
    /// 3.2).
    ByteEnOnNonPayload,
    /// `byte_en` ones not contiguous: required for CQ payloads over 2 DWs and for RC payloads (tables 1.2, 1.5; 3.2).
    ByteEnNotContiguous,
    // ---- size limits (RQ/CC)
    /// RQ memory/locked read larger than `cfg_max_read_req` (3.2/4.5; table 5.3).
    RqReadTooLarge,
    /// RQ memory write larger than `cfg_max_payload` (3.2: "must not exceed the configured maximum payload size", 4.5).
    RqWriteTooLarge,
    /// RQ memory request crossing a 4 KB boundary (3.2 for writes; reads from the PCIe Base Specification).
    Rq4kCrossing,
    /// `cfg_max_payload` above 3 or `cfg_max_read_req` above 5: reserved encodings (table 5.3).
    CfgEncoding,
    /// CC completion payload larger than `cfg_max_payload` (3.3: data "is split by user logic when it exceeds the maximum
    /// payload").
    CcTooLarge,
    // ---- completions
    /// CC/RC data completion whose Dword Count is larger than its Byte Count and Lower Address allow (PCIe Base
    /// Specification; PG213 3.3 split completions).
    CplDwordCount,
    /// A Split Completion of a tag whose Byte Count is not the previous completion's Byte Count minus the bytes it carried
    /// (3.3 "Split Completions of the same request must be in order"; PCIe Base Specification byte count rule).
    SplitByteCount,
    /// A Split Completion of a tag whose Lower Address is not the previous completion's address plus its bytes (3.3).
    SplitLowerAddr,
    /// Completion Status is a Reserved encoding: only 000 SC, 001 UR, 010 RRS (the former CRS) and 100 CA are defined (PCIe Base
    /// 6.0, 2.2.9.1, Table 2-37).
    CplStatusReserved,
    /// Completion without data and Successful status (the completion of an I/O or Configuration write) whose Byte Count is not 4
    /// or whose Lower Address is not 0: "For all other types of Completions, the Byte Count value must be 4" and the Lower Address
    /// "is set to all 0's for all remaining types" (PCIe Base 6.0, 2.2.9.1).
    CplNoDataFields,
    /// Split Completion of a Memory Read that does not end on an RCB boundary although more data follows: "The first Completion
    /// must ... end at ... an integer multiple of RCB bytes", all Completions between are an integer multiple of RCB (PCIe Base 6.0,
    /// 2.3.1.1). The checker uses RCB 64 B (the smallest RCB; [`Checker::set_rcb`] raises it to 128 B).
    SplitRcb,
    /// First Completion of a request the checker saw whose Byte Count differs from what the request implies: Table 2-40 for Memory
    /// Reads (Length and byte enables), 4 for I/O and Configuration, the operand size for AtomicOps (PCIe Base 6.0, 2.2.9.1, 2.3.1.1).
    CplFirstByteCount,
    /// First Completion of a Memory Read whose Lower Address differs from request address[6:2] ++ Table 2-41(First DW BE), or
    /// of an I/O/Configuration request whose Lower Address is not 0 (PCIe Base 6.0, 2.2.9.1, 2.3.1.1).
    CplFirstLowerAddr,
    /// Completion whose TC or Attr[1:0] differs from the request's: "Completion headers must supply the same values for the ...
    /// Traffic Class [and] Attribute" (PCIe Base 6.0, 2.2.9.1; IDO may differ, Attr[1:0] RO only for ATS).
    CplTcAttr,
    /// Completion whose type does not fit the request: data returned for an I/O or Configuration write, no data for a read or
    /// AtomicOp completed Successfully, or other than 1 DW for an I/O or Configuration read (PCIe Base 6.0, 2.3.1, Table 2-45).
    CplKind,
    /// A received data payload (CQ write or message data, RC completion) larger than the configured Max_Payload_Size: "must not
    /// exceed ... Rx_MPS_Limit" (PCIe Base 6.0, 2.2.2).
    RxTooLarge,
    /// A Non-Posted request of the application (RQ) that no Completion has answered within the upper bound of the Completion Timeout
    /// range of the revision and of the programmed Device Control 2 Completion Timeout Value (`Checker::set_cto`): Base 1.0 "The Completion
    /// Timeout timer must expire if a Request is not completed in 50 ms", 2.0 on the ranges A to D (2.8, 7.8.16); the requester must have
    /// terminated the request by then.
    CplTimeout,
    /// RC `request_completed` (descriptor bit 30) inconsistent with the Byte Count: set exactly on the completion that
    /// delivers the last byte (3.7: "marks the final completion of a request"). Normal, status-OK data completions only.
    RcRequestCompleted,
    // ---- discontinue
    /// CQ/RC `discontinue` on a beat that is not `tlast`: "asserted only in the `tlast` cycle" (3.5; tables 1.2, 1.5).
    DiscontinueNotLast,
    /// CQ/RC `discontinue` on a TLP without payload: "never asserted for TLPs without payload" (3.5).
    DiscontinueNoPayload,
    /// RQ `discontinue` in the first beat: "May be asserted in any cycle except the first" (table 1.4; 3.5).
    RqDiscontinueFirstBeat,
    /// RQ `discontinue` on a non-posted TLP: "Not valid for non-posted TLPs" (table 1.4; 3.5).
    RqDiscontinueNonPosted,
    // ---- flow control, tags, sequence numbers
    /// The model delivered a non-posted CQ request while the user's `pcie_cq_np_req` credit counter was 0 (4.1; counter
    /// reproduced literally from the text, evaluated against the value at the packet's first beat).
    NpWithoutCredit,
    /// `pcie_cq_np_req_count` above 32: "Current credit count, max 32" (4.1).
    NpReqCountRange,
    /// Client-managed tags: a non-posted RQ request reused a tag whose completion has not been fully returned on RC
    /// (`request_completed` seen): "do not reuse until Request Completed is set" (3.7, 4.3).
    ClientTagReuse,
    /// Core-managed tags: the core reported (`pcie_rq_tag_vld*`) a tag that is still outstanding: "the tag is not reused
    /// until all completions arrive or the request times out" (3.7, 4.3).
    CoreTagReuse,
    /// Core-managed tags: the user started a non-posted RQ request while `pcie_rq_tag_av` was 0: "At zero stop sending
    /// non-posted packets" (4.2).
    RqNpWhileTagAvZero,
    /// `pcie_rq_tag_vld1` without `pcie_rq_tag_vld0`: "`vld1` is never asserted without `vld0`" (4.3).
    TagVld1WithoutVld0,
    /// `pcie_rq_seq_num_vld*` reported a sequence number no outstanding posted RQ request carries (4.4: the core reports the
    /// number of a posted request it has accepted).
    SeqNumUnissued,
    // ---- straddle (STRADDLE.md)
    /// Straddle, CQ/RC (core-driven): `tkeep` not all ones or `tlast` set: "tkeep all 1s and tlast 0 (core-driven CQ/RC)"
    /// (3.4; table 1.2 `m_axis_cq_tlast/tkeep`, 1.5 `m_axis_rc_tlast/tkeep`).
    StraddleTkeepTlast,
    /// Straddle: `is_sop` (CQ/CC/RQ: 10 prohibited; RC: other than 0000/0001/0011/0111/1111) or RC 256 `is_sof_1` without
    /// `is_sof_0` and `is_eof_0[0]` (tables 1.2-1.5; 3.4).
    StraddleSopEncoding,
    /// Straddle: a start pointer outside its range: CQ/CC/RQ `is_sop*_ptr` 01/11 reserved and `is_sop1_ptr` = lane 32 only;
    /// RC `is_sop1_ptr` >= 1, `is_sop2_ptr` >= 2, `is_sop3_ptr` = 3; pointers must ascend (tables 1.2-1.5; 3.4).
    StraddleSopPointer,
    /// Straddle: `is_eop` encoding as for [`Rule::StraddleSopEncoding`]; RC 256 `is_eof_1[0]` without `is_eof_0[0]` and
    /// `is_sof_1` (tables 1.2-1.5; 3.4).
    StraddleEopEncoding,
    /// Straddle: an end pointer outside its range: CQ `is_eop1_ptr` 11..15, CC/RQ 10..15, RC 512 `is_eop1/2/3_ptr`
    /// 6../10../14.., RC 256 `is_eof_1[3:1]` 6 or 7; pointers must ascend (3.4).
    StraddleEopPointer,
    /// Straddle: a TLP starts in the upper half (CQ/CC/RQ lane 32; RC 256 lane 16) without a TLP ending in the lower half
    /// of the same beat: "A TLP starts at lane 32 only if the previous TLP ends in this beat" (3.4).
    StraddleUpperStart,
    /// Straddle: the markers are inconsistent with the stream: a TLP starts while the previous one is still open, or an end
    /// is marked where no TLP is open (3.4 "continuous stream ... boundaries come only from `is_sop*`/`is_eop*`").
    StraddleOrder,
    /// Straddle: more TLP starts or ends in a beat than the configured mode allows (2, or 4 at RC 512; 3.4).
    StraddleCount,
    /// Straddle `discontinue`: no TLP ends in the beat, or a TLP starts after the terminated one in the same beat, or more
    /// than one TLP starts in it (3.4 "no new TLP starts in the same beat in which a TLP is terminated by `discontinue`";
    /// attribution to the last ending TLP is defined here, STRADDLE.md S14).
    StraddleDiscontinue,
    /// `pcie_rq_tag_vld0` and `vld1` together although RQ straddle is off: "`vld0`+`vld1` together (straddle only)", without
    /// straddle "only `tag0` is used" (4.3). (`vld1` alone is [`Rule::TagVld1WithoutVld0`].)
    TagVld1WithoutStraddle,
    // ---- end of run
    /// [`Checker::finish`] found a packet that never reached its `tlast` beat.
    UnterminatedPacket,
}

impl Rule {
    /// Every rule, in declaration order (the version-history gate of `docs/ref/pcie-versions.md` enumerates them).
    pub const ALL: &[Rule] = &[
        Rule::TvalidDrop,
        Rule::TvalidMidPacket,
        Rule::StableTdata,
        Rule::StableTkeep,
        Rule::StableTlast,
        Rule::StableTuser,
        Rule::XTvalid,
        Rule::XTready,
        Rule::XTdata,
        Rule::XTkeep,
        Rule::XTlast,
        Rule::XTuser,
        Rule::XSideband,
        Rule::BadSampleShape,
        Rule::TkeepNotContiguous,
        Rule::TkeepAboveWidth,
        Rule::TkeepPartialBeforeLast,
        Rule::DescriptorTruncated,
        Rule::BadRequestType,
        Rule::BadDwordCount,
        Rule::LengthMismatch,
        Rule::GapNotNull,
        Rule::AddrOffsetRange,
        Rule::SopMismatch,
        Rule::EopMismatch,
        Rule::StraddleFieldNonZero,
        Rule::TuserUnusedNonZero,
        Rule::ParityError,
        Rule::LastBeOnSingleDw,
        Rule::BeZeroOnMultiDw,
        Rule::BeNotContiguous,
        Rule::AtomicMsgBeNotOnes,
        Rule::IoCfgLength,
        Rule::IoCfgTcAttr,
        Rule::IoAddr32,
        Rule::AtomicLength,
        Rule::AtomicAlign,
        Rule::MsgRule,
        Rule::ByteEnOnNonPayload,
        Rule::ByteEnNotContiguous,
        Rule::RqReadTooLarge,
        Rule::RqWriteTooLarge,
        Rule::Rq4kCrossing,
        Rule::CfgEncoding,
        Rule::CcTooLarge,
        Rule::CplDwordCount,
        Rule::SplitByteCount,
        Rule::SplitLowerAddr,
        Rule::CplStatusReserved,
        Rule::CplNoDataFields,
        Rule::SplitRcb,
        Rule::CplFirstByteCount,
        Rule::CplFirstLowerAddr,
        Rule::CplTcAttr,
        Rule::CplKind,
        Rule::RxTooLarge,
        Rule::CplTimeout,
        Rule::RcRequestCompleted,
        Rule::DiscontinueNotLast,
        Rule::DiscontinueNoPayload,
        Rule::RqDiscontinueFirstBeat,
        Rule::RqDiscontinueNonPosted,
        Rule::NpWithoutCredit,
        Rule::NpReqCountRange,
        Rule::ClientTagReuse,
        Rule::CoreTagReuse,
        Rule::RqNpWhileTagAvZero,
        Rule::TagVld1WithoutVld0,
        Rule::SeqNumUnissued,
        Rule::StraddleTkeepTlast,
        Rule::StraddleSopEncoding,
        Rule::StraddleSopPointer,
        Rule::StraddleEopEncoding,
        Rule::StraddleEopPointer,
        Rule::StraddleUpperStart,
        Rule::StraddleOrder,
        Rule::StraddleCount,
        Rule::StraddleDiscontinue,
        Rule::TagVld1WithoutStraddle,
        Rule::UnterminatedPacket,
    ];
}

/// One reported violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: Rule,
    /// The interface the rule belongs to (sideband rules: CQ for `pcie_cq_np_req*`, RQ for the rest).
    pub interface: Interface,
    /// Zero-based index of the sample (clock edge).
    pub cycle: u64,
    /// Index within the packet of the beat the violation was detected on (packet rules: the `tlast` beat).
    pub beat: usize,
    pub detail: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} {:?} cycle {} beat {}: {}", self.rule, self.interface, self.cycle, self.beat, self.detail)
    }
}

/// Per-signal four-state flags of one AXI interface: `true` = the signal has an X or Z bit this cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AxisX {
    pub tvalid: bool,
    pub tready: bool,
    pub tdata: bool,
    pub tkeep: bool,
    pub tlast: bool,
    pub tuser: bool,
}

/// The signals of one AXI4-Stream interface at one clock edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AxisSample {
    pub tvalid: bool,
    pub tready: bool,
    /// `width/64` words, as [`Beat::tdata`].
    pub tdata: Vec<u64>,
    pub tkeep: u32,
    pub tlast: bool,
    /// `ceil(tuser_width/64)` words, as [`Beat::tuser`].
    pub tuser: Vec<u64>,
    pub has_x: AxisX,
}

impl AxisSample {
    /// `tvalid` low, `tready` high, everything else zero, sized for `cfg`/`iface`.
    pub fn idle(cfg: &AxiConfig, iface: Interface) -> Self {
        AxisSample {
            tvalid: false,
            tready: true,
            tdata: vec![0; cfg.width.bits() / 64],
            tkeep: 0,
            tlast: false,
            tuser: vec![0; tuser_width(iface, cfg.width).div_ceil(64)],
            has_x: AxisX::default(),
        }
    }

    /// `tvalid` high with the beat's signals.
    pub fn with_beat(beat: &Beat, tready: bool) -> Self {
        AxisSample {
            tvalid: true,
            tready,
            tdata: beat.tdata.clone(),
            tkeep: beat.tkeep,
            tlast: beat.tlast,
            tuser: beat.tuser.clone(),
            has_x: AxisX::default(),
        }
    }
}

/// Four-state flags of the sideband ports (`true` = X/Z present).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SidebandX {
    pub np_req: bool,
    pub np_req_count: bool,
    pub rq_tag_av: bool,
    pub rq_tag0: bool,
    pub rq_tag1: bool,
    pub rq_tag_vld0: bool,
    pub rq_tag_vld1: bool,
    pub rq_seq_num0: bool,
    pub rq_seq_num1: bool,
    pub rq_seq_num_vld0: bool,
    pub rq_seq_num_vld1: bool,
    pub cfg_max_payload: bool,
    pub cfg_max_read_req: bool,
}

/// The sideband ports the checker watches (PG213 section 4, 5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sideband {
    /// 2 bits, user to core.
    pub pcie_cq_np_req: u8,
    /// 6 bits, core to user.
    pub pcie_cq_np_req_count: u8,
    /// 4 bits.
    pub pcie_rq_tag_av: u8,
    pub pcie_rq_tag0: u8,
    pub pcie_rq_tag1: u8,
    pub pcie_rq_tag_vld0: bool,
    pub pcie_rq_tag_vld1: bool,
    /// 6 bits.
    pub pcie_rq_seq_num0: u8,
    pub pcie_rq_seq_num1: u8,
    pub pcie_rq_seq_num_vld0: bool,
    pub pcie_rq_seq_num_vld1: bool,
    /// 2 bits: 0..=3 = 128/256/512/1024 B.
    pub cfg_max_payload: u8,
    /// 3 bits: 0..=5 = 128..4096 B.
    pub cfg_max_read_req: u8,
    pub has_x: SidebandX,
}

impl Default for Sideband {
    /// Quiet sideband: no credits, 15 free tags, 128 B payload and read request, nothing valid.
    fn default() -> Self {
        Sideband {
            pcie_cq_np_req: 0,
            pcie_cq_np_req_count: 0,
            pcie_rq_tag_av: 15,
            pcie_rq_tag0: 0,
            pcie_rq_tag1: 0,
            pcie_rq_tag_vld0: false,
            pcie_rq_tag_vld1: false,
            pcie_rq_seq_num0: 0,
            pcie_rq_seq_num1: 0,
            pcie_rq_seq_num_vld0: false,
            pcie_rq_seq_num_vld1: false,
            cfg_max_payload: 0,
            cfg_max_read_req: 0,
            has_x: SidebandX::default(),
        }
    }
}

/// Everything the checker sees at one clock edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub cq: AxisSample,
    pub cc: AxisSample,
    pub rq: AxisSample,
    pub rc: AxisSample,
    pub side: Sideband,
}

impl Sample {
    pub fn axis(&self, i: Interface) -> &AxisSample {
        match i {
            Interface::Cq => &self.cq,
            Interface::Cc => &self.cc,
            Interface::Rq => &self.rq,
            Interface::Rc => &self.rc,
        }
    }

    pub fn axis_mut(&mut self, i: Interface) -> &mut AxisSample {
        match i {
            Interface::Cq => &mut self.cq,
            Interface::Cc => &mut self.cc,
            Interface::Rq => &mut self.rq,
            Interface::Rc => &mut self.rc,
        }
    }
}

/// Configuration of all four interfaces plus the tag mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckerConfig {
    pub cq: AxiConfig,
    pub cc: AxiConfig,
    pub rq: AxiConfig,
    pub rc: AxiConfig,
    /// `axisten_if_enable_client_tag`: tags come from the RQ descriptor (client-managed) instead of the core.
    pub client_tags: bool,
}

impl CheckerConfig {
    /// The same configuration on all four interfaces, core-managed tags.
    pub fn uniform(cfg: AxiConfig) -> Self {
        CheckerConfig { cq: cfg, cc: cfg, rq: cfg, rc: cfg, client_tags: false }
    }

    pub fn axi(&self, i: Interface) -> AxiConfig {
        match i {
            Interface::Cq => self.cq,
            Interface::Cc => self.cc,
            Interface::Rq => self.rq,
            Interface::Rc => self.rc,
        }
    }
}

const IFACES: [Interface; 4] = [Interface::Cq, Interface::Cc, Interface::Rq, Interface::Rc];

fn idx(i: Interface) -> usize {
    match i {
        Interface::Cq => 0,
        Interface::Cc => 1,
        Interface::Rq => 2,
        Interface::Rc => 3,
    }
}

/// Offsets are taken modulo this many DWs in address-aligned mode (as `beats.rs`).
fn offset_mod(w: Width) -> usize {
    if w == Width::W512 { 4 } else { w.dws() }
}

fn fv(i: Interface, w: Width, tuser: &[u64], name: &str) -> u64 {
    field(i, w, name).map_or(0, |f| get_bits(tuser, f.lo, f.width))
}

#[derive(Clone, Debug)]
struct Stall {
    tdata: Vec<u64>,
    tkeep: u32,
    tlast: bool,
    tuser: Vec<u64>,
}

/// Sideband values latched at a packet's first beat.
#[derive(Clone, Copy, Debug, Default)]
struct Snap {
    mps: Option<u32>,
    mrr: Option<u32>,
    tag_av: Option<u8>,
    credit: u32,
}

#[derive(Clone, Debug)]
struct Chan {
    iface: Interface,
    cfg: AxiConfig,
    /// Set when the previous cycle presented `tvalid && !tready`.
    prev: Option<Stall>,
    in_packet: bool,
    beats: usize,
    dws: Vec<u32>,
    bm: Vec<u8>,
    first_tuser: Vec<u64>,
    disc: bool,
    bad_framing: bool,
    snap: Snap,
    /// Straddle: the stream deframer (None without straddle).
    dec: Option<Decoder>,
    /// Straddle: ordinal of the current TLP among the starts of its first beat.
    slot: usize,
    /// Straddle: sideband snapshot per beat, kept while a TLP started in that beat is open.
    snaps: BTreeMap<usize, Snap>,
}

impl Chan {
    fn new(cfg: AxiConfig, iface: Interface, dec: Option<Decoder>) -> Self {
        Chan {
            dec,
            slot: 0,
            snaps: BTreeMap::new(),
            iface,
            cfg,
            prev: None,
            in_packet: false,
            beats: 0,
            dws: Vec::new(),
            bm: Vec::new(),
            first_tuser: Vec::new(),
            disc: false,
            bad_framing: false,
            snap: Snap::default(),
        }
    }

    fn reset_packet(&mut self) {
        self.in_packet = false;
        self.beats = 0;
        self.dws.clear();
        self.bm.clear();
        self.disc = false;
        self.bad_framing = false;
    }
}

/// What a non-posted request the checker saw implies for its completion(s) (PCIe Base 6.0, 2.2.9.1, 2.3.1, 2.3.1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PKind {
    /// Memory (or locked) read: Table 2-40 byte count, Table 2-41 lower address, Split Completions allowed.
    MemRead,
    IoCfgRead,
    IoCfgWrite,
    Atomic,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    kind: PKind,
    /// Byte Count of the first Completion.
    total: u32,
    /// Lower Address of the first Completion (bits 6:0; unused for atomics).
    lower: u32,
    tc: u8,
    /// Attr[1:0].
    attr: u8,
}

#[derive(Clone, Copy, Debug)]
struct Split {
    remaining: u32,
    next_lower: u32,
}

/// The Completion Timeout the application's requester is configured with (Device Control 2 and the user clock), for [`Rule::CplTimeout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cto {
    /// Device Control 2 bits 3:0, the Completion Timeout Value.
    pub value: u8,
    /// Device Control 2 bit 4: Completion Timeout Disable.
    pub disable: bool,
    /// The user clock the samples are taken at, in kHz.
    pub clk_khz: u32,
}

/// The protocol checker.
#[derive(Clone, Debug)]
pub struct Checker {
    cfg: CheckerConfig,
    cycle: u64,
    ch: Vec<Chan>,
    v: Vec<Violation>,
    /// The user's `pcie_cq_np_req` credit counter (4.1).
    np_credit: u32,
    np_delivered: u32,
    /// Tags of outstanding non-posted requests (client tags: from RQ descriptors; core tags: from `pcie_rq_tag*`).
    outstanding: BTreeSet<u8>,
    /// Posted RQ requests accepted but whose sequence number has not been reported yet.
    seq_pending: BTreeMap<u8, u32>,
    /// Split-completion chains keyed by (requester id, tag): index 0 CC, 1 RC.
    split: [BTreeMap<(u16, u8), Split>; 2],
    /// Read Completion Boundary in bytes (64 or 128).
    rcb: u32,
    /// The Base Specification revision whose rules and limits are checked (default 6.0).
    spec_rev: SpecRev,
    /// Non-posted requests whose completion is still expected: index 0 CQ requests (key requester id, tag; completed on CC),
    /// 1 RQ requests with client-managed tags (key (0, tag); completed on RC).
    pend: [BTreeMap<(u16, u8), Pend>; 2],
    /// The Completion Timeout configuration (None: [`Rule::CplTimeout`] is not observed).
    cto: Option<Cto>,
    /// The sample at which each outstanding non-posted RQ request was accepted (key: tag).
    np_since: BTreeMap<u8, u64>,
}

impl Checker {
    /// One checker for four interfaces of the same configuration, core-managed tags. With straddle the same constraints
    /// as the packers apply (`Error::StraddleUnsupported` / `Error::BadField`); use [`Checker::with_config`] to enable
    /// straddle only on the interfaces that have a form of it.
    pub fn new(cfg: AxiConfig) -> Result<Self, Error> {
        Self::with_config(CheckerConfig::uniform(cfg))
    }

    pub fn with_config(cfg: CheckerConfig) -> Result<Self, Error> {
        let mut ch = Vec::new();
        for i in IFACES {
            let c = cfg.axi(i);
            let dec = if c.straddle { Some(Decoder::new(&c, i)?) } else { None };
            ch.push(Chan::new(c, i, dec));
        }
        Ok(Checker {
            ch,
            cfg,
            cycle: 0,
            v: Vec::new(),
            np_credit: 0,
            np_delivered: 0,
            outstanding: BTreeSet::new(),
            seq_pending: BTreeMap::new(),
            split: [BTreeMap::new(), BTreeMap::new()],
            rcb: 64,
            spec_rev: SpecRev::V6_0,
            pend: [BTreeMap::new(), BTreeMap::new()],
            cto: None,
            np_since: BTreeMap::new(),
        })
    }

    /// Read Completion Boundary of the link partner / root complex, 64 or 128 bytes (default 64, the smallest and so never
    /// a false report; PCIe Base 6.0 2.3.1.1).
    /// Check against Base Specification revision `rev` (default 6.0, the behaviour before this setting existed): a rule that did not exist
    /// at `rev` is off (`pcie_rev::HISTORY`), the message codes and AtomicOp types are those of `rev`.
    pub fn set_spec_rev(&mut self, rev: SpecRev) {
        self.spec_rev = rev;
    }

    /// Observe the Completion Timeout of the application's requester ([`Rule::CplTimeout`]): a request still outstanding after the upper bound of
    /// the range `cto.value` selects at the checker's revision is reported once. `None` (the default) switches the observation off.
    pub fn set_cto(&mut self, cto: Option<Cto>) {
        self.cto = cto;
    }

    fn cto_check(&mut self) {
        let Some(c) = self.cto else { return };
        if c.disable || c.clk_khz == 0 || self.np_since.is_empty() {
            return;
        }
        let Some((_, hi_us)) = self.spec_rev.limits().cto_bounds_us(c.value) else { return };
        let cycles_per_us_x1000 = u64::from(c.clk_khz); // cycles per 1000 us
        let due: Vec<u8> = self.np_since.iter().filter(|(_, t0)| (self.cycle - **t0) * 1000 > hi_us * cycles_per_us_x1000).map(|(&t, _)| t).collect();
        for tag in due {
            let t0 = self.np_since.remove(&tag).unwrap();
            let us = (self.cycle - t0) * 1000 / cycles_per_us_x1000;
            self.report(Rule::CplTimeout, Interface::Rq, 0, format!("non-posted request tag {tag:#x} not completed after {us} us, the Completion Timeout of Base {} for value {:04b} ends at {hi_us} us", self.spec_rev, c.value));
        }
    }

    pub fn spec_rev(&self) -> SpecRev {
        self.spec_rev
    }

    pub fn set_rcb(&mut self, bytes: u32) {
        assert!(bytes == 64 || bytes == 128, "RCB is 64 or 128 bytes");
        self.rcb = bytes;
    }

    /// An idle sample (all interfaces `tvalid` low, `tready` high, quiet sideband) sized for this checker.
    pub fn idle_sample(&self) -> Sample {
        Sample {
            cq: AxisSample::idle(&self.cfg.cq, Interface::Cq),
            cc: AxisSample::idle(&self.cfg.cc, Interface::Cc),
            rq: AxisSample::idle(&self.cfg.rq, Interface::Rq),
            rc: AxisSample::idle(&self.cfg.rc, Interface::Rc),
            side: Sideband::default(),
        }
    }

    /// A reset of the design (`user_reset`): forgets packets, credits, tags and sequence numbers; keeps the violations.
    pub fn reset(&mut self) {
        for c in &mut self.ch {
            c.prev = None;
            c.reset_packet();
            c.snaps.clear();
            if let Some(d) = c.dec.as_mut() {
                d.reset();
            }
        }
        self.np_credit = 0;
        self.outstanding.clear();
        self.np_since.clear();
        self.seq_pending.clear();
        self.split = [BTreeMap::new(), BTreeMap::new()];
        self.pend = [BTreeMap::new(), BTreeMap::new()];
    }

    pub fn violations(&self) -> &[Violation] {
        &self.v
    }

    /// Number of samples seen.
    pub fn cycles(&self) -> u64 {
        self.cycle
    }

    /// One line: the violation count per rule, or a PASS line.
    pub fn summary(&self) -> String {
        if self.v.is_empty() {
            return format!("CHK-TL: PASS, 0 violations in {} cycles", self.cycle);
        }
        let mut per: BTreeMap<Rule, usize> = BTreeMap::new();
        for x in &self.v {
            *per.entry(x.rule).or_default() += 1;
        }
        let list: Vec<String> = per.iter().map(|(r, n)| format!("{r:?} x{n}")).collect();
        let f = &self.v[0];
        format!(
            "CHK-TL: FAIL, {} violations in {} cycles ({}); first: {:?} on {:?} at cycle {} beat {}",
            self.v.len(),
            self.cycle,
            list.join(", "),
            f.rule,
            f.interface,
            f.cycle,
            f.beat
        )
    }

    /// End of run: reports packets that never reached `tlast`.
    pub fn finish(&mut self) {
        for i in IFACES {
            let (inp, beats) = (self.ch[idx(i)].in_packet, self.ch[idx(i)].beats);
            if inp {
                self.report(Rule::UnterminatedPacket, i, beats, format!("{beats} beat(s) transferred, no tlast"));
            }
        }
    }

    fn report(&mut self, rule: Rule, interface: Interface, beat: usize, detail: String) {
        if self.spec_rev != SpecRev::V6_0 && !pcie_rev::applies(&format!("CHK-TL:{rule:?}"), self.spec_rev) {
            return;
        }
        self.v.push(Violation { rule, interface, cycle: self.cycle, beat, detail });
    }

    /// Process one clock edge.
    pub fn sample(&mut self, s: &Sample) {
        self.np_delivered = 0;
        // RQ before RC: a tag released by the final RC beat cannot be reused in the same cycle.
        for i in IFACES {
            let c = self.cfg.axi(i);
            let mut ch = std::mem::replace(&mut self.ch[idx(i)], Chan::new(c, i, None));
            self.channel(&mut ch, s.axis(i), &s.side);
            self.ch[idx(i)] = ch;
        }
        self.sideband(&s.side);
        self.cycle += 1;
        self.cto_check();
    }

    fn channel(&mut self, ch: &mut Chan, s: &AxisSample, side: &Sideband) {
        let (i, w) = (ch.iface, ch.cfg.width);
        if s.tdata.len() != w.bits() / 64 || s.tuser.len() != tuser_width(i, w).div_ceil(64) {
            self.report(
                Rule::BadSampleShape,
                i,
                ch.beats,
                format!("tdata {} words (want {}), tuser {} words", s.tdata.len(), w.bits() / 64, s.tuser.len()),
            );
            ch.prev = None;
            return;
        }
        if s.has_x.tvalid {
            self.report(Rule::XTvalid, i, ch.beats, "tvalid is X/Z".into());
            ch.prev = None;
            return;
        }
        if s.has_x.tready {
            self.report(Rule::XTready, i, ch.beats, "tready is X/Z".into());
            ch.prev = None;
            return;
        }
        if !s.tvalid {
            if ch.prev.is_some() {
                self.report(Rule::TvalidDrop, i, ch.beats, "tvalid fell before the beat was accepted".into());
            } else if ch.in_packet {
                self.report(Rule::TvalidMidPacket, i, ch.beats, "tvalid low inside a packet".into());
            }
            ch.prev = None;
            return;
        }
        let mut xbad = false;
        for (flag, rule, name) in [
            (s.has_x.tdata, Rule::XTdata, "tdata"),
            (s.has_x.tkeep, Rule::XTkeep, "tkeep"),
            (s.has_x.tlast, Rule::XTlast, "tlast"),
            (s.has_x.tuser, Rule::XTuser, "tuser"),
        ] {
            if flag {
                xbad = true;
                self.report(rule, i, ch.beats, format!("{name} has X/Z while tvalid"));
            }
        }
        if xbad {
            ch.prev = None;
            if s.tready {
                // The beat's content is unknown: abandon the packet rather than guess at it.
                ch.reset_packet();
                ch.snaps.clear();
                if let Some(d) = ch.dec.as_mut() {
                    d.reset();
                }
            }
            return;
        }
        if let Some(p) = ch.prev.take() {
            for (bad, rule, name) in [
                (p.tdata != s.tdata, Rule::StableTdata, "tdata"),
                (p.tkeep != s.tkeep, Rule::StableTkeep, "tkeep"),
                (p.tlast != s.tlast, Rule::StableTlast, "tlast"),
                (p.tuser != s.tuser, Rule::StableTuser, "tuser"),
            ] {
                if bad {
                    self.report(rule, i, ch.beats, format!("{name} changed while tvalid && !tready"));
                }
            }
        }
        if s.tready {
            self.transfer(ch, s, side);
        } else {
            ch.prev = Some(Stall { tdata: s.tdata.clone(), tkeep: s.tkeep, tlast: s.tlast, tuser: s.tuser.clone() });
        }
    }

    /// A beat transfers (`tvalid && tready`).
    fn snap_of(&self, side: &Sideband) -> Snap {
        Snap {
            mps: (!side.has_x.cfg_max_payload && side.cfg_max_payload <= 3).then(|| 128u32 << side.cfg_max_payload),
            mrr: (!side.has_x.cfg_max_read_req && side.cfg_max_read_req <= 5).then(|| 128u32 << side.cfg_max_read_req),
            tag_av: (!side.has_x.rq_tag_av).then_some(side.pcie_rq_tag_av),
            credit: self.np_credit,
        }
    }

    /// A beat of a straddle-enabled interface transfers: check the markers, cut TLPs out of the stream, and run the packet
    /// rules on each TLP that ends in the beat (STRADDLE.md S2-S15).
    fn transfer_straddle(&mut self, ch: &mut Chan, s: &AxisSample, side: &Sideband) {
        let (i, w) = (ch.iface, ch.cfg.width);
        let Some(mut dec) = ch.dec.take() else { return };
        let (beat, dws) = (dec.beats_in(), w.dws());
        let full = ((1u64 << dws) - 1) as u32;
        if matches!(i, Interface::Cq | Interface::Rc) && (s.tkeep != full || s.tlast) {
            self.report(
                Rule::StraddleTkeepTlast,
                i,
                beat,
                format!("tkeep {:#x}, tlast {} (want all ones and 0)", s.tkeep, s.tlast),
            );
        }
        ch.snaps.insert(beat, self.snap_of(side));
        if i == Interface::Rq && fv(i, w, &s.tuser, "addr_offset") != 0 {
            self.report(Rule::AddrOffsetRange, i, beat, "addr_offset non-zero in Dword-aligned straddle mode".into());
        }
        let b = crate::Beat { tdata: s.tdata.clone(), tkeep: s.tkeep, tlast: s.tlast, tuser: s.tuser.clone() };
        let res = dec.push(&b);
        // ---- parity (all bytes, except RC bytes that are neither descriptor nor byte_en-valid, as in the packet path)
        if ch.cfg.parity
            && let Some(pf) = field(i, w, "parity")
        {
            let got = get_bits(&s.tuser, pf.lo, 4 * dws);
            let be = field(i, w, "byte_en").map_or(0, |f| get_bits(&s.tuser, f.lo, 4 * dws));
            let dmask = dec.desc_mask();
            for b in 0..4 * dws {
                if i == Interface::Rc && (dmask >> (b / 4)) & 1 == 0 && (be >> b) & 1 == 0 {
                    continue;
                }
                let byte = (s.tdata[b / 8] >> (8 * (b % 8))) as u8;
                if (got >> b) & 1 != u64::from(byte.count_ones().is_multiple_of(2)) {
                    self.report(Rule::ParityError, i, beat, format!("parity bit for byte {b} of the beat is wrong"));
                    break;
                }
            }
        }
        match res {
            Err(bad) => {
                let rule = match bad.kind {
                    BadKind::SopEncoding => Rule::StraddleSopEncoding,
                    BadKind::SopPointer => Rule::StraddleSopPointer,
                    BadKind::EopEncoding => Rule::StraddleEopEncoding,
                    BadKind::EopPointer => Rule::StraddleEopPointer,
                    BadKind::UpperStart => Rule::StraddleUpperStart,
                    BadKind::Order => Rule::StraddleOrder,
                    BadKind::Count => Rule::StraddleCount,
                    BadKind::Discontinue => Rule::StraddleDiscontinue,
                };
                self.report(rule, i, beat, bad.msg.to_string());
                ch.snaps.clear();
            }
            Ok(closed) => {
                for c in closed {
                    ch.dws = c.dws;
                    ch.bm = c.bm;
                    ch.first_tuser = c.tuser;
                    ch.slot = c.slot;
                    ch.disc = c.disc;
                    ch.bad_framing = false;
                    ch.snap = ch.snaps.get(&c.start_beat).copied().unwrap_or_default();
                    if i == Interface::Rq && c.disc && c.start_beat == c.end_beat {
                        self.report(Rule::RqDiscontinueFirstBeat, i, beat, "discontinue in the TLP's only beat".into());
                    }
                    self.end_packet(ch, beat, side);
                    ch.reset_packet();
                }
                let keep = dec.open_start_beat().unwrap_or(beat + 1);
                ch.snaps.retain(|&k, _| k >= keep);
            }
        }
        ch.slot = 0;
        ch.beats = dec.beats_in();
        ch.in_packet = dec.is_open();
        ch.dec = Some(dec);
    }

    fn transfer(&mut self, ch: &mut Chan, s: &AxisSample, side: &Sideband) {
        if ch.dec.is_some() {
            self.transfer_straddle(ch, s, side);
            return;
        }
        let (i, w) = (ch.iface, ch.cfg.width);
        let (dws, beat, first, wide) = (w.dws(), ch.beats, ch.beats == 0, w == Width::W512);
        let full = ((1u64 << dws) - 1) as u32;

        // ---- tkeep
        let low = s.tkeep & full;
        let k = low.count_ones() as usize;
        let contiguous = low != 0 && u64::from(low) == (1u64 << k) - 1;
        if s.tkeep & !full != 0 {
            ch.bad_framing = true;
            self.report(Rule::TkeepAboveWidth, i, beat, format!("tkeep {:#x} has bits above DW {}", s.tkeep, dws - 1));
        }
        if !contiguous {
            ch.bad_framing = true;
            self.report(Rule::TkeepNotContiguous, i, beat, format!("tkeep {:#x}", s.tkeep));
        } else if !s.tlast && k != dws {
            ch.bad_framing = true;
            self.report(Rule::TkeepPartialBeforeLast, i, beat, format!("tkeep {:#x} on a beat that is not last", s.tkeep));
        }

        // ---- first beat: latch the sideband and the first tuser
        if first {
            ch.first_tuser = s.tuser.clone();
            ch.snap = Snap {
                mps: (!side.has_x.cfg_max_payload && side.cfg_max_payload <= 3).then(|| 128u32 << side.cfg_max_payload),
                mrr: (!side.has_x.cfg_max_read_req && side.cfg_max_read_req <= 5)
                    .then(|| 128u32 << side.cfg_max_read_req),
                tag_av: (!side.has_x.rq_tag_av).then_some(side.pcie_rq_tag_av),
                credit: self.np_credit,
            };
            if i == Interface::Rq {
                let off = fv(i, w, &s.tuser, "addr_offset") as usize;
                let bad = match ch.cfg.align {
                    Alignment::DwordAligned => off != 0,
                    Alignment::AddressAligned => off >= offset_mod(w),
                };
                if bad {
                    self.report(Rule::AddrOffsetRange, i, beat, format!("addr_offset {off} in {:?} at {w:?}", ch.cfg.align));
                }
            }
        }

        // ---- sop/eop markers
        let sop_name = match (i, wide) {
            (Interface::Cq, false) => Some("sop"),
            (Interface::Cq, true) | (Interface::Rc, true) => Some("is_sop"),
            (Interface::Rc, false) => Some("is_sof_0"),
            _ => None,
        };
        if let Some(n) = sop_name {
            let v = fv(i, w, &s.tuser, n) & 1 != 0;
            if v != first {
                self.report(Rule::SopMismatch, i, beat, format!("{n} = {v} on beat {beat}"));
            }
        }
        if i == Interface::Cq && wide {
            let eop = fv(i, w, &s.tuser, "is_eop") & 1 != 0;
            let ptr = fv(i, w, &s.tuser, "is_eop0_ptr") as usize;
            if eop != s.tlast || (s.tlast && contiguous && ptr != k - 1) {
                self.report(
                    Rule::EopMismatch,
                    i,
                    beat,
                    format!("is_eop[0] = {eop}, is_eop0_ptr = {ptr}, tlast = {}, last DW = {}", s.tlast, k.wrapping_sub(1)),
                );
            }
        }

        // ---- straddle-only fields must be 0
        let zero: &[(&str, u32, bool)] = match (i, wide) {
            (Interface::Cq, true) => &[
                ("is_sop", 1, false),
                ("is_sop0_ptr", 0, false),
                ("is_sop1_ptr", 0, false),
                ("is_eop", 1, false),
                ("is_eop1_ptr", 0, false),
                ("first_be", 4, true),
                ("last_be", 4, true),
            ],
            (Interface::Rq, true) => &[
                ("is_sop", 1, false),
                ("is_sop0_ptr", 0, false),
                ("is_sop1_ptr", 0, false),
                ("is_eop", 1, false),
                ("is_eop1_ptr", 0, false),
                ("first_be", 4, true),
                ("last_be", 4, true),
            ],
            (Interface::Cc, true) => &[
                ("is_sop", 1, false),
                ("is_sop0_ptr", 0, false),
                ("is_sop1_ptr", 0, false),
                ("is_eop", 1, false),
                ("is_eop1_ptr", 0, false),
            ],
            (Interface::Rc, true) => &[
                ("is_sop", 1, false),
                ("is_sop0_ptr", 0, false),
                ("is_sop1_ptr", 0, false),
                ("is_sop2_ptr", 0, false),
                ("is_sop3_ptr", 0, false),
            ],
            (Interface::Rc, false) => &[("is_sof_1", 0, false), ("is_eof_1", 0, false)],
            _ => &[],
        };
        for &(name, shift, first_only) in zero {
            if (first_only && !first) || fv(i, w, &s.tuser, name) >> shift == 0 {
                continue;
            }
            self.report(Rule::StraddleFieldNonZero, i, beat, format!("{name} non-zero without straddle"));
        }

        // ---- unused tuser bits at 64/128 bits
        if !wide {
            let mut names = vec!["byte_en"];
            if ch.cfg.parity {
                names.push("parity");
            }
            for n in names {
                if let Some(f) = field(i, w, n)
                    && f.width > 4 * dws
                    && get_bits(&s.tuser, f.lo + 4 * dws, f.width - 4 * dws) != 0
                {
                    self.report(Rule::TuserUnusedNonZero, i, beat, format!("{n} bits {}..{} not 0", 4 * dws, f.width - 1));
                }
            }
        }

        // ---- byte_en per DW, and beyond-tkeep bits
        let be_field = field(i, w, "byte_en");
        let be = be_field.map_or(0, |f| get_bits(&s.tuser, f.lo, 4 * dws));
        if be_field.is_some() && contiguous && k < dws && be >> (4 * k) != 0 {
            self.report(Rule::ByteEnOnNonPayload, i, beat, format!("byte_en {be:#x} set beyond tkeep"));
        }

        // ---- parity
        if ch.cfg.parity
            && contiguous
            && let Some(pf) = field(i, w, "parity")
        {
            let got = get_bits(&s.tuser, pf.lo, 4 * dws);
            for b in 0..4 * k {
                if i == Interface::Rc && beat * 4 * dws + b >= 12 && (be >> b) & 1 == 0 {
                    continue;
                }
                let byte = (s.tdata[b / 8] >> (8 * (b % 8))) as u8;
                if (got >> b) & 1 != u64::from(byte.count_ones().is_multiple_of(2)) {
                    self.report(Rule::ParityError, i, beat, format!("parity bit for byte {b} of the beat is wrong"));
                    break;
                }
            }
        }

        // ---- discontinue
        let disc = fv(i, w, &s.tuser, "discontinue") != 0;
        if disc {
            ch.disc = true;
            match i {
                Interface::Cq | Interface::Rc if !s.tlast => {
                    self.report(Rule::DiscontinueNotLast, i, beat, "discontinue before the last beat".into());
                }
                Interface::Rq if first => {
                    self.report(Rule::RqDiscontinueFirstBeat, i, beat, "discontinue in the first beat".into());
                }
                _ => {}
            }
        }

        // ---- accumulate
        if contiguous {
            for j in 0..k {
                ch.dws.push((s.tdata[j / 2] >> (32 * (j % 2))) as u32);
                ch.bm.push(((be >> (4 * j)) & 0xf) as u8);
            }
        }
        ch.beats += 1;
        ch.in_packet = !s.tlast;
        if s.tlast {
            self.end_packet(ch, beat, side);
            ch.reset_packet();
        }
    }

    /// The first payload DW of a TLP of `plen` payload DWs, or the matching candidates: see callers.
    fn check_length(&mut self, ch: &Chan, beat: usize, desc_dws: usize, cands: &[(usize, usize)]) -> Option<(usize, usize)> {
        let total = ch.dws.len();
        let Some(&(start, plen)) = cands.iter().find(|&&(s, p)| s + p == total) else {
            let want: Vec<String> = cands.iter().map(|&(s, p)| format!("{} (start {s}, payload {p})", s + p)).collect();
            self.report(
                Rule::LengthMismatch,
                ch.iface,
                beat,
                format!("{total} DWs on the wire, descriptor implies {}", want.join(" or ")),
            );
            return None;
        };
        if let Some(j) = (desc_dws..start).find(|&j| ch.dws[j] != 0) {
            self.report(Rule::GapNotNull, ch.iface, beat, format!("gap DW {j} = {:#x}", ch.dws[j]));
        }
        Some((start, plen))
    }

    /// Byte-enable placement and contiguity once the payload start is known.
    fn check_byte_en(&mut self, ch: &Chan, beat: usize, lb: usize, plen: usize, contig_needed: bool) {
        if field(ch.iface, ch.cfg.width, "byte_en").is_none() {
            return;
        }
        let total = ch.dws.len();
        let lb = if plen == 0 { total } else { lb };
        if let Some(j) = (0..lb.min(total)).find(|&j| ch.bm[j] != 0) {
            self.report(Rule::ByteEnOnNonPayload, ch.iface, beat, format!("byte_en {:#x} on non-payload DW {j}", ch.bm[j]));
        }
        if contig_needed {
            let ones: Vec<usize> = (lb * 4..total * 4).filter(|&b| (ch.bm[b / 4] >> (b % 4)) & 1 != 0).collect();
            if let (Some(&lo), Some(&hi)) = (ones.first(), ones.last())
                && hi - lo + 1 != ones.len()
            {
                self.report(Rule::ByteEnNotContiguous, ch.iface, beat, format!("{} ones span bytes {lo}..={hi}", ones.len()));
            }
        }
    }

    /// Byte-enable rules of PCIe Base 6.0 2.2.5.1. `addr` is the request address (bit 2 decides "QW aligned").
    #[allow(clippy::too_many_arguments)]
    fn check_be(&mut self, i: Interface, beat: usize, rt: RequestType, count: usize, first: u8, last: u8, addr: u64) {
        let atomic = matches!(rt, RequestType::FetchAdd | RequestType::Swap | RequestType::CompareSwap);
        let msg_data = rt.is_message() && count > 0;
        if i == Interface::Cq && (atomic || msg_data) {
            if first != 0xf || last != 0xf {
                self.report(Rule::AtomicMsgBeNotOnes, i, beat, format!("first_be {first:#x}, last_be {last:#x}"));
            }
            return;
        }
        if atomic || rt.is_message() || count == 0 {
            return;
        }
        let memlike = matches!(rt, RequestType::MemRead | RequestType::MemWrite | RequestType::LockedRead);
        if count == 1 {
            if last != 0 {
                self.report(Rule::LastBeOnSingleDw, i, beat, format!("1-DW request with last_be {last:#x}"));
            }
        } else if memlike {
            if first == 0 || last == 0 {
                self.report(Rule::BeZeroOnMultiDw, i, beat, format!("{count}-DW request, first_be {first:#x}, last_be {last:#x}"));
            } else if (count >= 3 || (count == 2 && addr & 4 != 0)) && (!edge_first(first) || !edge_last(last)) {
                self.report(Rule::BeNotContiguous, i, beat, format!("{count}-DW request, first_be {first:#x}, last_be {last:#x}"));
            }
        }
    }

    /// Request-header rules of PCIe Base 6.0 2.2.7.1 / 2.2.8 that the descriptor shows, and the pending-completion bookkeeping.
    fn check_request_fields(&mut self, ch: &Chan, beat: usize, rt: RequestType, count: usize, d: &[u32; 4], addr: u64) {
        let i = ch.iface;
        let (tc, attr) = (((d[3] >> 25) & 7) as u8, ((d[3] >> 28) & 3) as u8);
        let io = matches!(rt, RequestType::IoRead | RequestType::IoWrite);
        if io || rt.is_config() {
            if count != 1 {
                self.report(Rule::IoCfgLength, i, beat, format!("{rt:?} with Dword Count {count}"));
            }
            if tc != 0 || attr != 0 {
                self.report(Rule::IoCfgTcAttr, i, beat, format!("{rt:?} with TC {tc}, Attr[1:0] {attr:#b}"));
            }
        }
        if io && addr >> 32 != 0 {
            self.report(Rule::IoAddr32, i, beat, format!("I/O request at {addr:#x}"));
        }
        let atomic = matches!(rt, RequestType::FetchAdd | RequestType::Swap | RequestType::CompareSwap);
        if atomic {
            let cas = rt == RequestType::CompareSwap;
            if (cas && !matches!(count, 2 | 4 | 8)) || (!cas && !matches!(count, 1 | 2)) {
                self.report(Rule::AtomicLength, i, beat, format!("{rt:?} with Dword Count {count}"));
            } else {
                let op = if cas { count * 2 } else { count * 4 } as u64;
                if !addr.is_multiple_of(op) {
                    self.report(Rule::AtomicAlign, i, beat, format!("{rt:?} operand of {op} B at {addr:#x}"));
                }
            }
        }
        if rt == RequestType::Message {
            let (code, route) = (((d[3] >> 8) & 0xff) as u8, ((d[3] >> 16) & 7) as u8);
            if let Some((want_route, want_dws)) = msg_rule_at(code, self.spec_rev) {
                if tc != 0 {
                    self.report(Rule::MsgRule, i, beat, format!("message {code:#04x} with TC {tc}"));
                }
                if route != want_route {
                    self.report(Rule::MsgRule, i, beat, format!("message {code:#04x} routed {route:#05b}, want {want_route:#05b}"));
                }
                if count != want_dws {
                    self.report(Rule::MsgRule, i, beat, format!("message {code:#04x} with {count} payload DW(s), want {want_dws}"));
                }
            }
        }
        // ---- expected completion
        let np_read = matches!(rt, RequestType::MemRead | RequestType::LockedRead);
        let kind = match rt {
            _ if np_read => Some(PKind::MemRead),
            RequestType::IoRead | RequestType::Cfg0Read | RequestType::Cfg1Read => Some(PKind::IoCfgRead),
            RequestType::IoWrite | RequestType::Cfg0Write | RequestType::Cfg1Write => Some(PKind::IoCfgWrite),
            _ if atomic => Some(PKind::Atomic),
            _ => None,
        };
        let Some(kind) = kind else { return };
        let (first, last) = {
            let nib = |name: &str| field(i, ch.cfg.width, name).map_or(0, |f| get_bits(&ch.first_tuser, f.lo + 4 * ch.slot, 4)) as u8;
            (nib("first_be"), nib("last_be"))
        };
        let (total, lower) = match kind {
            PKind::MemRead => (read_byte_count(count, first, last), ((addr as u32) & 0x7c) | first_lower_bits(first)),
            PKind::IoCfgRead | PKind::IoCfgWrite => (4, 0),
            PKind::Atomic => ((if rt == RequestType::CompareSwap { count * 2 } else { count * 4 }) as u32, 0),
        };
        let (rid, tag) = ((d[2] >> 16) as u16, d[3] as u8);
        match i {
            Interface::Cq => {
                self.pend[0].insert((rid, tag), Pend { kind, total, lower, tc, attr });
            }
            _ if self.cfg.client_tags && !ch.disc => {
                self.pend[1].insert((0, tag), Pend { kind, total, lower, tc, attr });
            }
            _ => {}
        }
    }

    /// First completion of a request the checker saw: the fields it implies (PCIe Base 6.0 2.2.9.1, 2.3.1.1, Tables 2-40/2-41).
    #[allow(clippy::too_many_arguments)]
    fn check_first(&mut self, i: Interface, beat: usize, p: Pend, status: u8, dc: u32, bc: u32, lower: u32, tc: u8, attr: u8) {
        let bc = if bc == 0 { 4096 } else { bc };
        if tc != p.tc || attr & 3 != p.attr {
            self.report(Rule::CplTcAttr, i, beat, format!("completion TC {tc}, Attr {:#b}; request TC {}, Attr {:#b}", attr & 3, p.tc, p.attr));
        }
        if status == 0 {
            let bad = match p.kind {
                PKind::IoCfgWrite => dc != 0,
                PKind::IoCfgRead => dc != 1,
                PKind::Atomic | PKind::MemRead => dc == 0,
            };
            if bad {
                self.report(Rule::CplKind, i, beat, format!("{:?} request answered by a successful completion of {dc} DW", p.kind));
            }
        }
        // Error completions of a read must carry the remaining bytes as if successful (2.3.1.1); other kinds: Table 2-45 values.
        if p.kind == PKind::MemRead || status == 0 {
            if bc != p.total {
                self.report(Rule::CplFirstByteCount, i, beat, format!("first completion Byte Count {bc}, the request implies {}", p.total));
            }
            if p.kind != PKind::Atomic && lower & 0x7f != p.lower {
                self.report(Rule::CplFirstLowerAddr, i, beat, format!("first completion Lower Address {:#x}, the request implies {:#x}", lower & 0x7f, p.lower));
            }
        }
    }

    /// Split-completion chain on CC (index 0) or RC (index 1).
    fn split_track(&mut self, i: Interface, beat: usize, key: (u16, u8), bc: u32, lower: u32, dc: u32) {
        let l2 = lower & 3;
        let bc = if bc == 0 { 4096 } else { bc };
        let valid = bc.min((dc * 4).saturating_sub(l2));
        let m = usize::from(i == Interface::Rc);
        if let Some(e) = self.split[m].get(&key).copied() {
            if bc != e.remaining {
                self.report(
                    Rule::SplitByteCount,
                    i,
                    beat,
                    format!("tag {:#x}: byte count {bc}, previous completion left {}", key.1, e.remaining),
                );
            }
            if lower != e.next_lower {
                self.report(
                    Rule::SplitLowerAddr,
                    i,
                    beat,
                    format!("tag {:#x}: lower address {lower:#x}, expected {:#x}", key.1, e.next_lower),
                );
            }
        }
        let rem = bc - valid;
        if rem != 0 && (lower + valid) & (self.rcb - 1) != 0 {
            self.report(
                Rule::SplitRcb,
                i,
                beat,
                format!("tag {:#x}: completion ends at address offset {:#x}, not on an RCB ({} B) boundary, {rem} B still to come", key.1, (lower + valid) & 0x7f, self.rcb),
            );
        }
        if rem == 0 {
            self.split[m].remove(&key);
        } else {
            self.split[m].insert(key, Split { remaining: rem, next_lower: (lower + valid) & 0x7f });
        }
    }

    /// Rules every completion shares, plus the comparison with the request when the checker saw it. Call before `split_track`.
    #[allow(clippy::too_many_arguments)]
    fn completion_common(&mut self, i: Interface, beat: usize, key: (u16, u8), status: u8, dc: u32, bc: u32, lower: u32, tc: u8, attr: u8) {
        if !matches!(status, 0 | 1 | 2 | 4) {
            self.report(Rule::CplStatusReserved, i, beat, format!("Completion Status {status:#05b}"));
        }
        if status == 0 && dc == 0 && (bc != 4 || lower & 0x7f != 0) {
            self.report(Rule::CplNoDataFields, i, beat, format!("completion without data: Byte Count {bc}, Lower Address {:#x}", lower & 0x7f));
        }
        let m = usize::from(i == Interface::Rc);
        let pk = if m == 1 { (0, key.1) } else { key };
        if let Some(p) = self.pend[m].get(&pk).copied()
            && !self.split[m].contains_key(&key)
        {
            self.check_first(i, beat, p, status, dc, bc, lower, tc, attr);
        }
    }

    /// After `split_track`: forget the request once its last completion has been seen.
    fn completion_done(&mut self, i: Interface, key: (u16, u8), status: u8) {
        let m = usize::from(i == Interface::Rc);
        let pk = if m == 1 { (0, key.1) } else { key };
        let chain = self.split[m].contains_key(&key);
        if let Some(p) = self.pend[m].get(&pk)
            && (p.kind != PKind::MemRead || status != 0 || !chain)
        {
            self.pend[m].remove(&pk);
        }
    }

    /// Dword count vs byte count of one data completion (CC or RC).
    fn check_cpl_dc(&mut self, i: Interface, beat: usize, bc: u32, lower: u32, dc: u32) {
        let bc = if bc == 0 { 4096 } else { bc };
        let l2 = lower & 3;
        if dc * 4 >= l2 + bc && dc != (l2 + bc).div_ceil(4) {
            self.report(
                Rule::CplDwordCount,
                i,
                beat,
                format!("dword count {dc}, byte count {bc}, lower address {lower:#x}: final completion needs {}", (l2 + bc).div_ceil(4)),
            );
        }
    }

    /// The `tlast` beat of a packet transferred.
    fn end_packet(&mut self, ch: &mut Chan, beat: usize, side: &Sideband) {
        if ch.bad_framing {
            return;
        }
        let i = ch.iface;
        let total = ch.dws.len();
        let user_driven = matches!(i, Interface::Cc | Interface::Rq);
        let desc_dws = if matches!(i, Interface::Cq | Interface::Rq) { 4 } else { 3 };
        let cut = user_driven && ch.disc;
        if total < desc_dws {
            if !cut {
                self.report(Rule::DescriptorTruncated, i, beat, format!("{total} DWs, descriptor needs {desc_dws}"));
            }
            return;
        }
        if ch.disc && matches!(i, Interface::Cq | Interface::Rc) && total <= desc_dws {
            self.report(Rule::DiscontinueNoPayload, i, beat, "discontinue on a TLP without payload".into());
        }
        match i {
            Interface::Cq | Interface::Rq => self.end_request(ch, beat, cut),
            Interface::Cc => self.end_cc(ch, beat, cut, side),
            Interface::Rc => self.end_rc(ch, beat),
        }
    }

    fn end_request(&mut self, ch: &mut Chan, beat: usize, cut: bool) {
        let (i, w, align) = (ch.iface, ch.cfg.width, ch.cfg.align);
        let d: [u32; 4] = [ch.dws[0], ch.dws[1], ch.dws[2], ch.dws[3]];
        let Some(rt) = RequestType::from_bits(desc_bits(&d, 75, 4) as u8) else {
            self.report(Rule::BadRequestType, i, beat, "Request Type 1111".into());
            return;
        };
        let count = desc_bits(&d, 64, 11) as usize;
        if rt.has_address() && (count == 0 || count > 1024) {
            self.report(Rule::BadDwordCount, i, beat, format!("{rt:?} with Dword Count {count}"));
        }
        let plen = if rt.carries_data() || (rt.is_message() && count > 0) { count } else { 0 };
        if !cut {
            let off = match (i, align) {
                (_, Alignment::DwordAligned) => 0,
                (Interface::Cq, Alignment::AddressAligned) => {
                    if rt.has_address() { (d[0] >> 2) as usize % offset_mod(w) } else { 0 }
                }
                (_, Alignment::AddressAligned) => fv(i, w, &ch.first_tuser, "addr_offset") as usize,
            };
            let cand = if plen == 0 {
                Some((4, 0))
            } else {
                payload_start(w, align, 4, off).ok().map(|s| (s, plen))
            };
            // An out-of-range RQ offset was reported on the first beat; the length cannot be derived from it.
            if let Some(c) = cand
                && let Some((start, plen)) = self.check_length(ch, beat, 4, &[c])
                && i == Interface::Cq
            {
                self.check_byte_en(ch, beat, start, plen, plen > 2);
            }
        }
        let nib = |name: &str| {
            field(i, w, name).map_or(0, |f| get_bits(&ch.first_tuser, f.lo + 4 * ch.slot, 4)) as u8
        };
        let (first, last) = (nib("first_be"), nib("last_be"));
        let addr = if rt.has_address() { (u64::from(d[1]) << 32) | u64::from(d[0] & !3) } else { 0 };
        self.check_be(i, beat, rt, count, first, last, addr);
        self.check_request_fields(ch, beat, rt, count, &d, addr);

        let np = !(rt == RequestType::MemWrite || rt.is_message());
        if i == Interface::Cq
            && plen > 0
            && let Some(m) = ch.snap.mps
            && plen as u32 * 4 > m
        {
            self.report(Rule::RxTooLarge, i, beat, format!("{} B {rt:?} payload, cfg_max_payload {m} B", plen * 4));
        }
        if i == Interface::Cq {
            if np {
                if ch.snap.credit == 0 {
                    self.report(Rule::NpWithoutCredit, i, beat, format!("{rt:?} delivered with pcie_cq_np_req credit 0"));
                }
                self.np_delivered += 1;
            }
            return;
        }
        // ---- RQ
        let bytes = count as u32 * 4;
        if matches!(rt, RequestType::MemRead | RequestType::LockedRead)
            && let Some(m) = ch.snap.mrr
            && bytes > m
        {
            self.report(Rule::RqReadTooLarge, i, beat, format!("{bytes} B read, cfg_max_read_req {m} B"));
        }
        if rt == RequestType::MemWrite
            && let Some(m) = ch.snap.mps
            && bytes > m
        {
            self.report(Rule::RqWriteTooLarge, i, beat, format!("{bytes} B write, cfg_max_payload {m} B"));
        }
        if matches!(rt, RequestType::MemRead | RequestType::MemWrite | RequestType::LockedRead) && count > 0 {
            let addr = (u64::from(d[1]) << 32) | u64::from(d[0] & !3);
            let end = addr + u64::from(bytes);
            if addr >> 12 != (end - 1) >> 12 {
                self.report(Rule::Rq4kCrossing, i, beat, format!("{bytes} B at {addr:#x}"));
            }
        }
        if ch.disc {
            if np {
                self.report(Rule::RqDiscontinueNonPosted, i, beat, format!("discontinue on non-posted {rt:?}"));
            }
            return;
        }
        let seq = if w == Width::W512 {
            fv(i, w, &ch.first_tuser, if ch.slot == 0 { "seq_num0" } else { "seq_num1" })
        } else {
            fv(i, w, &ch.first_tuser, "seq_num_lo") | fv(i, w, &ch.first_tuser, "seq_num_hi") << 4
        };
        if np {
            if self.cfg.client_tags {
                let tag = rq_descriptor_tag(&d);
                if !self.outstanding.insert(tag) {
                    self.report(Rule::ClientTagReuse, i, beat, format!("tag {tag:#x} reused before its completion returned"));
                } else {
                    self.np_since.insert(tag, self.cycle);
                }
            } else if ch.snap.tag_av == Some(0) {
                self.report(Rule::RqNpWhileTagAvZero, i, beat, format!("{rt:?} started with pcie_rq_tag_av = 0"));
            }
            // a non-zero sequence number on a non-posted request is echoed too (the shell's documented choice, see core.rs)
            if seq != 0 {
                *self.seq_pending.entry(seq as u8).or_default() += 1;
            }
        } else {
            *self.seq_pending.entry(seq as u8).or_default() += 1;
        }
    }

    fn end_cc(&mut self, ch: &mut Chan, beat: usize, cut: bool, side: &Sideband) {
        let (i, w, align) = (ch.iface, ch.cfg.width, ch.cfg.align);
        let cd = CcDesc::unpack(&[ch.dws[0], ch.dws[1], ch.dws[2]]);
        let dc = usize::from(cd.dword_count);
        if let Some(m) = (!side.has_x.cfg_max_payload && side.cfg_max_payload <= 3).then(|| 128u32 << side.cfg_max_payload)
            && u32::from(cd.dword_count) * 4 > m
        {
            self.report(Rule::CcTooLarge, i, beat, format!("{} B completion, cfg_max_payload {m} B", dc * 4));
        }
        if cut {
            return;
        }
        // Error completions (UR/CA) carry 5 DWs of header log after the descriptor (3.3; README KNOWN_GAPS 12).
        let lens: Vec<usize> = if cd.status == 0 { vec![dc] } else { vec![dc, 5] };
        // Address-aligned: only memory/I-O read completions use A mod w; the checker cannot tell them apart, so both the
        // lane-0 and the lower-address placement are accepted.
        let lower_off = ((u32::from(cd.lower_addr) >> 2) as usize) % offset_mod(w);
        let offs: Vec<usize> = if align == Alignment::DwordAligned { vec![0] } else { vec![0, lower_off] };
        let mut cands = Vec::new();
        for &p in &lens {
            if p == 0 {
                cands.push((3, 0));
            } else {
                cands.extend(offs.iter().filter_map(|&o| payload_start(w, align, 3, o).ok().map(|s| (s, p))));
            }
        }
        self.check_length(ch, beat, 3, &cands);
        let key = (cd.requester_id, cd.tag);
        self.completion_common(i, beat, key, cd.status, dc as u32, u32::from(cd.byte_count), u32::from(cd.lower_addr), cd.tc, cd.attr);
        if cd.status == 0 && dc > 0 {
            let (bc, lower) = (u32::from(cd.byte_count), u32::from(cd.lower_addr));
            self.check_cpl_dc(i, beat, bc, lower, dc as u32);
            self.split_track(i, beat, key, bc, lower & 0x7f, dc as u32);
        }
        self.completion_done(i, key, cd.status);
    }

    fn end_rc(&mut self, ch: &mut Chan, beat: usize) {
        let (i, w, align) = (ch.iface, ch.cfg.width, ch.cfg.align);
        let rd = RcDesc::unpack(&[ch.dws[0], ch.dws[1], ch.dws[2]]);
        let dc = usize::from(rd.dword_count);
        let payload_ok = matches!(rd.error_code, 0 | 1);
        if payload_ok {
            let base = payload_start(w, align, 3, 0).unwrap_or(3);
            let mut cands = Vec::new();
            if dc == 0 {
                cands.push((3, 0));
            } else if align == Alignment::DwordAligned {
                cands.push((3, dc));
            } else {
                cands.extend((0..offset_mod(w)).filter_map(|o| payload_start(w, align, 3, o).ok().map(|s| (s, dc))));
            }
            if let Some((start, plen)) = self.check_length(ch, beat, 3, &cands) {
                let lb = if align == Alignment::AddressAligned { base } else { start };
                self.check_byte_en(ch, beat, lb, plen, true);
            }
        }
        if rd.error_code == 0 {
            let key = (rd.requester_id, rd.tag);
            self.completion_common(i, beat, key, rd.status, dc as u32, u32::from(rd.byte_count), u32::from(rd.lower_addr), rd.tc, rd.attr);
            if rd.status != 0 || dc == 0 {
                self.completion_done(i, key, rd.status);
            }
        }
        if let Some(m) = ch.snap.mps
            && dc as u32 * 4 > m
        {
            self.report(Rule::RxTooLarge, i, beat, format!("{} B completion payload, cfg_max_payload {m} B", dc * 4));
        }
        if rd.error_code == 0 && rd.status == 0 && dc > 0 {
            let (bc, lower) = (u32::from(rd.byte_count), u32::from(rd.lower_addr));
            self.check_cpl_dc(i, beat, bc, lower, dc as u32);
            let bcn = if bc == 0 { 4096 } else { bc };
            let valid = bcn.min((dc as u32 * 4).saturating_sub(lower & 3));
            if rd.request_completed != (valid >= bcn) {
                self.report(
                    Rule::RcRequestCompleted,
                    i,
                    beat,
                    format!("request_completed = {}, byte count {bcn}, {valid} B delivered", rd.request_completed),
                );
            }
            self.split_track(i, beat, (rd.requester_id, rd.tag), bc, lower & 0x7f, dc as u32);
            self.completion_done(i, (rd.requester_id, rd.tag), 0);
        }
        if rd.request_completed && !ch.disc {
            self.outstanding.remove(&rd.tag);
            self.np_since.remove(&rd.tag);
        }
    }

    fn sideband(&mut self, sd: &Sideband) {
        let x = sd.has_x;
        for (flag, iface, name) in [
            (x.np_req, Interface::Cq, "pcie_cq_np_req"),
            (x.np_req_count, Interface::Cq, "pcie_cq_np_req_count"),
            (x.rq_tag_av, Interface::Rq, "pcie_rq_tag_av"),
            (x.rq_tag0, Interface::Rq, "pcie_rq_tag0"),
            (x.rq_tag1, Interface::Rq, "pcie_rq_tag1"),
            (x.rq_tag_vld0, Interface::Rq, "pcie_rq_tag_vld0"),
            (x.rq_tag_vld1, Interface::Rq, "pcie_rq_tag_vld1"),
            (x.rq_seq_num0, Interface::Rq, "pcie_rq_seq_num0"),
            (x.rq_seq_num1, Interface::Rq, "pcie_rq_seq_num1"),
            (x.rq_seq_num_vld0, Interface::Rq, "pcie_rq_seq_num_vld0"),
            (x.rq_seq_num_vld1, Interface::Rq, "pcie_rq_seq_num_vld1"),
            (x.cfg_max_payload, Interface::Rq, "cfg_max_payload"),
            (x.cfg_max_read_req, Interface::Rq, "cfg_max_read_req"),
        ] {
            if flag {
                self.report(Rule::XSideband, iface, 0, format!("{name} is X/Z"));
            }
        }
        if !x.np_req_count && sd.pcie_cq_np_req_count > 32 {
            self.report(Rule::NpReqCountRange, Interface::Cq, 0, format!("pcie_cq_np_req_count = {}", sd.pcie_cq_np_req_count));
        }
        if !x.cfg_max_payload && sd.cfg_max_payload > 3 {
            self.report(Rule::CfgEncoding, Interface::Rq, 0, format!("cfg_max_payload = {}", sd.cfg_max_payload));
        }
        if !x.cfg_max_read_req && sd.cfg_max_read_req > 5 {
            self.report(Rule::CfgEncoding, Interface::Rq, 0, format!("cfg_max_read_req = {}", sd.cfg_max_read_req));
        }
        // ---- tags reported by the core
        if !self.cfg.client_tags {
            let v0 = sd.pcie_rq_tag_vld0 && !x.rq_tag_vld0;
            let v1 = sd.pcie_rq_tag_vld1 && !x.rq_tag_vld1;
            if v1 && !v0 {
                self.report(Rule::TagVld1WithoutVld0, Interface::Rq, 0, "pcie_rq_tag_vld1 without vld0".into());
            }
            if v1 && v0 && !self.cfg.rq.straddle {
                self.report(Rule::TagVld1WithoutStraddle, Interface::Rq, 0, "pcie_rq_tag_vld1 with RQ straddle off".into());
            }
            for (v, t, xt) in [(v0, sd.pcie_rq_tag0, x.rq_tag0), (v1, sd.pcie_rq_tag1, x.rq_tag1)] {
                if v && !xt {
                    if self.outstanding.insert(t) {
                        self.np_since.insert(t, self.cycle);
                    } else {
                        self.report(Rule::CoreTagReuse, Interface::Rq, 0, format!("core reported tag {t:#x} while it is outstanding"));
                    }
                }
            }
        }
        // ---- sequence numbers reported by the core
        for (v, n, xv, xn) in [
            (sd.pcie_rq_seq_num_vld0, sd.pcie_rq_seq_num0, x.rq_seq_num_vld0, x.rq_seq_num0),
            (sd.pcie_rq_seq_num_vld1, sd.pcie_rq_seq_num1, x.rq_seq_num_vld1, x.rq_seq_num1),
        ] {
            if !v || xv || xn {
                continue;
            }
            let n = n & 0x3f;
            match self.seq_pending.get_mut(&n) {
                Some(c) if *c > 0 => {
                    *c -= 1;
                    if *c == 0 {
                        self.seq_pending.remove(&n);
                    }
                }
                _ => self.report(Rule::SeqNumUnissued, Interface::Rq, 0, format!("sequence number {n} reported, none outstanding")),
            }
        }
        // ---- the user's np_req credit counter (4.1), updated at the end of the cycle
        let np = if x.np_req { 0 } else { sd.pcie_cq_np_req & 3 };
        if np != 0 {
            if self.np_delivered == 0 {
                self.np_credit = (self.np_credit + if np == 1 { 1 } else { 2 }).min(32);
            }
        } else {
            self.np_credit = self.np_credit.saturating_sub(self.np_delivered);
        }
    }
}
