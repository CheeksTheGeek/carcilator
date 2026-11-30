// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Orthogonal Header Content (OHC-A1..A5, OHC-B, OHC-C, OHC-E): PCIe 6.0 section 2.2.1.2 Tables 2-6, Figures 2-7..2-13
//! (pp.131-134) and section 2.2.11 (OHC-E, pp.203-204). Each OHC DW is `[u8; 4]` in wire order (byte 0 first). Bit positions
//! were read from the specification figures (rendered pages 132-134 and 201-203), not from the text extraction.

use crate::typetab::AKind;

/// OHC-A1 (Figure 2-7): Memory requests. Byte 0 = `NW PV PMR ER PASID[19:16]`, byte 1 = `PASID[15:8]`, byte 2 = `PASID[7:0]`,
/// byte 3 = `Last DW BE[7:4] 1st DW BE[3:0]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcA1 {
    /// No Write (Translation Requests only, else Reserved).
    pub nw: bool,
    /// PASID Valid.
    pub pv: bool,
    /// Privileged Mode Requested (valid only if PV).
    pub pmr: bool,
    /// Execute Requested (valid only if PV).
    pub er: bool,
    /// PASID (20 bits).
    pub pasid: u32,
    /// Last DW byte enables.
    pub last_be: u8,
    /// First DW byte enables.
    pub first_be: u8,
}

/// OHC-A2 (Figure 2-8): I/O requests: byte 3 = byte enables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcA2 {
    /// Last DW byte enables.
    pub last_be: u8,
    /// First DW byte enables.
    pub first_be: u8,
}

/// OHC-A3 (Figure 2-9): Configuration requests. Byte 0 = Destination Segment, byte 2 bit 7 = DSV, byte 3 = byte enables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcA3 {
    /// Destination Segment (Reserved when DSV is Clear).
    pub dest_seg: u8,
    /// Destination Segment Valid.
    pub dsv: bool,
    /// Last DW byte enables.
    pub last_be: u8,
    /// First DW byte enables.
    pub first_be: u8,
}

/// OHC-A4 (Figure 2-10): ID-routed messages. Byte 0 = Destination Segment, byte 1 = `PASID[15:8]`, byte 2 =
/// `DSV PV PMR R PASID[19:16]`, byte 3 = `PASID[7:0]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcA4 {
    /// Destination Segment.
    pub dest_seg: u8,
    /// Destination Segment Valid.
    pub dsv: bool,
    /// PASID Valid.
    pub pv: bool,
    /// Privileged Mode Requested.
    pub pmr: bool,
    /// PASID (20 bits).
    pub pasid: u32,
}

/// OHC-A5 (Figure 2-11): Completions. Byte 0 = Destination Segment, byte 1 = Completer Segment, byte 2 bit 7 = DSV, byte 3 =
/// `R[7:5] LA[1:0] (4:3) Cpl.Status[2:0]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcA5 {
    /// Destination Segment.
    pub dest_seg: u8,
    /// Completer Segment.
    pub cpl_seg: u8,
    /// Destination Segment Valid.
    pub dsv: bool,
    /// Lower Address[1:0].
    pub la: u8,
    /// Completion Status (000b SC, 001b UR, 010b CRS, 100b CA).
    pub status: u8,
}

/// An OHC-A DW: typed per the TLP Type, or raw when the Type has no defined OHC-A layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OhcA {
    /// Memory requests.
    A1(OhcA1),
    /// I/O requests.
    A2(OhcA2),
    /// Configuration requests.
    A3(OhcA3),
    /// ID-routed messages.
    A4(OhcA4),
    /// Completions.
    A5(OhcA5),
    /// No defined layout for this Type: the 4 bytes as received.
    Raw([u8; 4]),
}

impl OhcA {
    /// Encode to one DW.
    pub fn to_bytes(&self) -> [u8; 4] {
        match *self {
            OhcA::A1(a) => [
                (a.nw as u8) << 7 | (a.pv as u8) << 6 | (a.pmr as u8) << 5 | (a.er as u8) << 4 | ((a.pasid >> 16) & 0xf) as u8,
                (a.pasid >> 8) as u8,
                a.pasid as u8,
                (a.last_be & 0xf) << 4 | (a.first_be & 0xf),
            ],
            OhcA::A2(a) => [0, 0, 0, (a.last_be & 0xf) << 4 | (a.first_be & 0xf)],
            OhcA::A3(a) => [a.dest_seg, 0, (a.dsv as u8) << 7, (a.last_be & 0xf) << 4 | (a.first_be & 0xf)],
            OhcA::A4(a) => [
                a.dest_seg,
                (a.pasid >> 8) as u8,
                (a.dsv as u8) << 7 | (a.pv as u8) << 6 | (a.pmr as u8) << 5 | ((a.pasid >> 16) & 0xf) as u8,
                a.pasid as u8,
            ],
            OhcA::A5(a) => [a.dest_seg, a.cpl_seg, (a.dsv as u8) << 7, (a.la & 3) << 3 | (a.status & 7)],
            OhcA::Raw(b) => b,
        }
    }

    /// Decode one DW as the layout `kind` (`None` = raw).
    pub fn from_bytes(kind: Option<AKind>, b: [u8; 4]) -> OhcA {
        match kind {
            Some(AKind::A1) => OhcA::A1(OhcA1 {
                nw: b[0] >> 7 & 1 != 0,
                pv: b[0] >> 6 & 1 != 0,
                pmr: b[0] >> 5 & 1 != 0,
                er: b[0] >> 4 & 1 != 0,
                pasid: ((b[0] & 0xf) as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32,
                last_be: b[3] >> 4,
                first_be: b[3] & 0xf,
            }),
            Some(AKind::A2) => OhcA::A2(OhcA2 { last_be: b[3] >> 4, first_be: b[3] & 0xf }),
            Some(AKind::A3) => OhcA::A3(OhcA3 { dest_seg: b[0], dsv: b[2] >> 7 != 0, last_be: b[3] >> 4, first_be: b[3] & 0xf }),
            Some(AKind::A4) => OhcA::A4(OhcA4 {
                dest_seg: b[0],
                dsv: b[2] >> 7 != 0,
                pv: b[2] >> 6 & 1 != 0,
                pmr: b[2] >> 5 & 1 != 0,
                pasid: ((b[2] & 0xf) as u32) << 16 | (b[1] as u32) << 8 | b[3] as u32,
            }),
            Some(AKind::A5) => OhcA::A5(OhcA5 { dest_seg: b[0], cpl_seg: b[1], dsv: b[2] >> 7 != 0, la: b[3] >> 3 & 3, status: b[3] & 7 }),
            None => OhcA::Raw(b),
        }
    }

    /// The (last, first) DW byte enables carried, if this layout has them.
    pub fn byte_enables(&self) -> Option<(u8, u8)> {
        match self {
            OhcA::A1(a) => Some((a.last_be, a.first_be)),
            OhcA::A2(a) => Some((a.last_be, a.first_be)),
            OhcA::A3(a) => Some((a.last_be, a.first_be)),
            _ => None,
        }
    }
}

/// OHC-B (Figure 2-12): TLP Processing Hints. Byte 1 = `ST[15:8]`, byte 2 = `ST[7:0]`, byte 3 = `PH[7:6] HV[5:4] AMA[3:1] AV[0]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcB {
    /// Steering Tag.
    pub st: u16,
    /// Processing Hint.
    pub ph: u8,
    /// Hints Valid: 00b none, 01b PH + ST[7:0], 10b Reserved, 11b PH + ST[15:0].
    pub hv: u8,
    /// AMA[2:0].
    pub ama: u8,
    /// AMA valid (independent of HV).
    pub av: bool,
}

impl OhcB {
    /// Encode to one DW.
    pub fn to_bytes(&self) -> [u8; 4] {
        [0, (self.st >> 8) as u8, self.st as u8, (self.ph & 3) << 6 | (self.hv & 3) << 4 | (self.ama & 7) << 1 | self.av as u8]
    }
    /// Decode one DW.
    pub fn from_bytes(b: [u8; 4]) -> OhcB {
        OhcB { st: (b[1] as u16) << 8 | b[2] as u16, ph: b[3] >> 6, hv: b[3] >> 4 & 3, ama: b[3] >> 1 & 7, av: b[3] & 1 != 0 }
    }
}

/// Sub-Stream value of OHC-C on a TLP that is not an IDE TLP (p.134).
pub const SUBSTREAM_NON_IDE: u8 = 0b0111;

/// OHC-C (Figure 2-13): Requester Segment and IDE. Bytes: Requester Segment, PR_Sent_Counter, Stream_ID, then
/// `Sub-Stream[7:4] RSV[3] R[2] K[1] T[0]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct OhcC {
    /// Requester Segment (valid when `rsv`).
    pub req_seg: u8,
    /// PR_Sent_Counter (IDE).
    pub pr_sent: u8,
    /// Stream ID (IDE).
    pub stream_id: u8,
    /// Sub-Stream[3:0]: 0111b on a non-IDE TLP.
    pub sub_stream: u8,
    /// Requester Segment Valid.
    pub rsv: bool,
    /// K (IDE key set).
    pub k: bool,
    /// T (IDE).
    pub t: bool,
}

impl OhcC {
    /// Encode to one DW.
    pub fn to_bytes(&self) -> [u8; 4] {
        [self.req_seg, self.pr_sent, self.stream_id, (self.sub_stream & 0xf) << 4 | (self.rsv as u8) << 3 | (self.k as u8) << 1 | self.t as u8]
    }
    /// Decode one DW.
    pub fn from_bytes(b: [u8; 4]) -> OhcC {
        OhcC {
            req_seg: b[0],
            pr_sent: b[1],
            stream_id: b[2],
            sub_stream: b[3] >> 4,
            rsv: b[3] >> 3 & 1 != 0,
            k: b[3] >> 1 & 1 != 0,
            t: b[3] & 1 != 0,
        }
    }
    /// True for an IDE TLP (defined here: Sub-Stream other than 0111b; the specification fixes 0111b for non-IDE TLPs, p.134).
    pub fn is_ide(&self) -> bool {
        self.sub_stream != SUBSTREAM_NON_IDE
    }
}

/// One OHC-E DW (Figures 2-78..2-80, section 2.2.11): byte 0 bits 7:4 = 0000b No Entry / 0001b E-E Prefix DW (0010b..1111b are
/// Reserved, handled as No Entry), bits 3:0 = E[3:0] of the E-E Prefix it replaces, bytes 1..3 = bytes 1..3 of that prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OhcE {
    /// True for an E-E Prefix DW (code 0001b).
    pub present: bool,
    /// E[3:0] (0011b..1111b: the codes that do not have their own OHC; TPH 0000b / PASID 0001b / IDE 0010b map to OHC-B/A/C).
    pub e: u8,
    /// Bytes 1..3 of the prefix.
    pub bytes: [u8; 3],
    /// Decoded only: byte 0 bits 7:4 held a Reserved code (0010b..1111b), which Receivers handle as No Entry.
    pub reserved_code: bool,
}

impl OhcE {
    /// A No Entry DW.
    pub const NONE: OhcE = OhcE { present: false, e: 0, bytes: [0; 3], reserved_code: false };
    /// Encode to one DW.
    pub fn to_bytes(&self) -> [u8; 4] {
        if self.present {
            [0x10 | (self.e & 0xf), self.bytes[0], self.bytes[1], self.bytes[2]]
        } else {
            [0; 4]
        }
    }
    /// Decode one DW (a Reserved code decodes as No Entry; the bytes are kept for diagnosis only when present).
    pub fn from_bytes(b: [u8; 4]) -> OhcE {
        if b[0] >> 4 == 1 {
            OhcE { present: true, e: b[0] & 0xf, bytes: [b[1], b[2], b[3]], reserved_code: false }
        } else {
            OhcE { reserved_code: b[0] >> 4 >= 2, ..OhcE::NONE }
        }
    }
}
