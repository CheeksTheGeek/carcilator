// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TLP header <-> PG213 descriptor conversions. Bit positions are those of `docs/ref/pg213-axis.md` section 2
//! (2.2 CQ, 2.3 CC, 2.4 RQ, 2.5 RC); descriptor DW0 = bits 31:0 .. DW3 = bits 127:96.
//!
//! Message-code facts that PG213 does not state (vendor-defined 0x7E/0x7F, ATS 0x01/0x02/0x04/0x05, LTR 0x10,
//! OBFF 0x12 and where LTR/OBFF values sit in header DW3) come from the PCIe Base Specification; see README KNOWN_GAPS.

use crate::bits::{desc_bits, desc_put};
use crate::{Error, RequestType, tlp};

const MSG_LTR: u8 = 0x10;
const MSG_OBFF: u8 = 0x12;

/// Fields of a request TLP header that the CQ and RQ descriptors carry.
struct Req {
    rt: RequestType,
    count: u16,
    rid: u16,
    tag: u8,
    tc: u8,
    attr: u8,
    at: u8,
    addr: u64,
    ep: bool,
    td: bool,
    hdr2: u32,
    hdr3: u32,
    msg_code: u8,
    routing: u8,
}

fn parse_request(h: &[u32]) -> Result<Req, Error> {
    if h.len() < 3 {
        return Err(Error::BadField("header shorter than 3 DW"));
    }
    let f = tlp::fmt(h[0]);
    let t = tlp::typ(h[0]);
    if f > 3 {
        return Err(Error::UnsupportedTlp("TLP prefix or reserved Fmt"));
    }
    if h.len() < tlp::hdr_dws(f) {
        return Err(Error::BadField("header shorter than its Fmt says"));
    }
    let code = (h[1] & 0xff) as u8;
    let rt = RequestType::from_fmt_type(f, t, code)
        .ok_or(Error::UnsupportedTlp("not a request type PG213 carries on CQ/RQ"))?;
    let count = if rt.is_message() && f & 2 == 0 { 0 } else { tlp::length_dw(h[0]) };
    let addr = if f & 1 != 0 {
        (u64::from(h[2]) << 32) | u64::from(h[3] & !3)
    } else {
        u64::from(h[2] & !3)
    };
    Ok(Req {
        rt,
        count,
        rid: (h[1] >> 16) as u16,
        tag: (h[1] >> 8) as u8,
        tc: tlp::tc(h[0]),
        attr: tlp::attr3(h[0]),
        at: tlp::at(h[0]),
        addr: if rt.has_address() { addr } else { 0 },
        ep: tlp::ep(h[0]),
        td: tlp::td(h[0]),
        hdr2: h[2],
        hdr3: h.get(3).copied().unwrap_or(0),
        msg_code: code,
        routing: t & 7,
    })
}

/// Descriptor DW0/DW1 of a request (identical layout for CQ and RQ): CQ Tables 1-5, RQ Tables 1-5.
fn desc01(r: &Req) -> (u32, u32) {
    let rt = r.rt;
    if rt.has_address() {
        (u32::from(r.at) | (r.addr as u32 & !3), (r.addr >> 32) as u32)
    } else if rt.is_config() {
        // Reg Number [7:2], Extended Reg Number [11:8]; TLP DW2 holds {bus, dev, func, rsvd, ext[11:8], reg[7:2], rsvd}.
        (r.hdr2 & 0x0000_0ffc, 0)
    } else if rt == RequestType::VendorMessage {
        // 15:0 Destination ID, 31:16 Vendor ID; TLP DW2 = {Destination ID, Vendor ID}. 63:32 Vendor-Defined Header = DW3.
        (r.hdr2.rotate_left(16), r.hdr3)
    } else if rt == RequestType::AtsMessage {
        (r.hdr2, r.hdr3)
    } else if r.msg_code == MSG_LTR {
        // 15:0 Snoop Latency, 31:16 No-Snoop Latency (header DW3 = {snoop, no-snoop}, see KNOWN_GAPS).
        (r.hdr3.rotate_left(16), 0)
    } else if r.msg_code == MSG_OBFF {
        (0, r.hdr3 & 0xf) // bits 35:32 OBFF code
    } else {
        (0, 0)
    }
}

/// Inverse of [`desc01`] for the TLP header DW2/DW3 of a message or config request.
fn hdr23(rt: RequestType, msg_code: u8, d0: u32, d1: u32) -> (u32, u32) {
    if rt.is_config() {
        (d0 & 0x0000_0ffc, 0)
    } else if rt == RequestType::VendorMessage {
        (d0.rotate_left(16), d1)
    } else if rt == RequestType::AtsMessage {
        (d0, d1)
    } else if msg_code == MSG_LTR {
        (0, d0.rotate_left(16))
    } else if msg_code == MSG_OBFF {
        (0, d1 & 0xf)
    } else {
        (0, 0)
    }
}

/// CQ descriptor (core to user, 128 bits) from a request TLP header: PG213 section 2.2.
///
/// `bar_id`, `bar_aperture` and `target_function` come from the model's BAR decode and are used for
/// memory/I-O/atomic requests only. Config requests carry the Completer ID from the header instead.
pub fn cq_descriptor_from_tlp(
    hdr: &[u32],
    bar_id: u8,
    bar_aperture: u8,
    target_function: u8,
) -> Result<[u32; 4], Error> {
    let r = parse_request(hdr)?;
    let (d0, d1) = desc01(&r);
    let d2 = u32::from(r.count) | u32::from(r.rt.bits()) << 11 | u32::from(r.rid) << 16;
    let mut d3 = u32::from(r.tag) | u32::from(r.tc) << 25 | u32::from(r.attr) << 28;
    if r.rt.has_address() {
        if bar_id > 6 {
            return Err(Error::BadField("BAR ID above 6 (110 = expansion ROM)"));
        }
        if bar_aperture > 63 {
            return Err(Error::BadField("BAR aperture wider than 6 bits"));
        }
        d3 |= u32::from(target_function) << 8 | u32::from(bar_id) << 16 | u32::from(bar_aperture) << 19;
    } else if r.rt.is_config() {
        d3 |= (r.hdr2 >> 16) << 8; // Target Function / Completer ID [119:104]
    } else {
        d3 |= u32::from(r.msg_code) << 8 | u32::from(r.routing) << 16;
    }
    Ok([d0, d1, d2, d3])
}

/// Inputs PG213 does not put in the RQ descriptor but the request TLP needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RqHdrCtx {
    /// The core's captured Requester ID (bus, device, function). Used when the descriptor's Requester ID Enable is 0.
    pub requester_id: u16,
    /// The tag to place in the header: the client tag (descriptor bits 103:96) or the core-allocated one.
    pub tag: u8,
    /// From `s_axis_rq_tuser`.
    pub first_be: u8,
    pub last_be: u8,
    /// ARI: the descriptor function field is all of Requester ID [7:0] rather than function [2:0].
    pub ari: bool,
}

/// RQ descriptor (user to core, 128 bits) from a request TLP header: PG213 section 2.4. `requester_id_enable` selects the
/// root-port form (bus and device/function supplied in the descriptor); otherwise only the function is.
pub fn rq_descriptor_from_tlp(hdr: &[u32], ari: bool, requester_id_enable: bool) -> Result<[u32; 4], Error> {
    let r = parse_request(hdr)?;
    let (d0, d1) = desc01(&r);
    let (fdev, bus) = if requester_id_enable {
        (u32::from(r.rid & 0xff), u32::from(r.rid >> 8))
    } else if ari {
        (u32::from(r.rid & 0xff), 0)
    } else {
        (u32::from(r.rid & 7), 0)
    };
    let d2 = u32::from(r.count)
        | u32::from(r.rt.bits()) << 11
        | u32::from(r.ep) << 15
        | fdev << 16
        | bus << 24;
    let mut d3 = u32::from(r.tag)
        | u32::from(requester_id_enable) << 24
        | u32::from(r.tc) << 25
        | u32::from(r.attr) << 28
        | u32::from(r.td) << 31;
    if r.rt.is_config() {
        d3 |= (r.hdr2 >> 16) << 8; // Completer ID [119:104]
    } else if r.rt.is_message() {
        d3 |= u32::from(r.msg_code) << 8 | u32::from(r.routing) << 16;
    }
    Ok([d0, d1, d2, d3])
}

/// Request type of a CQ or RQ descriptor (bits 78:75).
pub fn descriptor_request_type(desc: &[u32; 4]) -> Result<RequestType, Error> {
    RequestType::from_bits(desc_bits(desc, 75, 4) as u8).ok_or(Error::BadField("reserved request type 1111"))
}

/// Request TLP header from an RQ descriptor (PG213 section 2.4); see [`RqHdrCtx`] for the extra inputs.
pub fn tlp_from_rq_descriptor_ex(desc: &[u32; 4], ctx: &RqHdrCtx) -> Result<Vec<u32>, Error> {
    let rt = descriptor_request_type(desc)?;
    let count = desc_bits(desc, 64, 11) as u16;
    let poisoned = desc[2] >> 15 & 1 != 0;
    let fdev = (desc[2] >> 16) & 0xff;
    let bus = (desc[2] >> 24) & 0xff;
    let rid_en = desc[3] >> 24 & 1 != 0;
    let rid = if rid_en {
        (bus << 8 | fdev) as u16
    } else if ctx.ari {
        (ctx.requester_id & 0xff00) | fdev as u16
    } else {
        (ctx.requester_id & 0xfff8) | (fdev & 7) as u16
    };
    let tc = ((desc[3] >> 25) & 7) as u8;
    let attr = ((desc[3] >> 28) & 7) as u8;
    let ecrc = desc[3] >> 31 & 1 != 0;
    let dw1_base = u32::from(rid) << 16 | u32::from(ctx.tag) << 8;
    if rt.is_config() {
        let dw0 = {
            let (f, t) = rt.fmt_type(false, false, 0);
            tlp::make_dw0(f, t, tc, attr, 0, ecrc, poisoned, 1)
        };
        let cid = ((desc[3] >> 8) & 0xffff) << 16;
        return Ok(vec![
            dw0,
            dw1_base | u32::from(ctx.first_be & 0xf),
            cid | (desc[0] & 0x0000_0ffc),
        ]);
    }
    if rt.is_message() {
        let code = ((desc[3] >> 8) & 0xff) as u8;
        let routing = ((desc[3] >> 16) & 7) as u8;
        let (f, t) = rt.fmt_type(true, count > 0, routing);
        let (h2, h3) = hdr23(rt, code, desc[0], desc[1]);
        let dw0 = tlp::make_dw0(f, t, tc, attr, 0, ecrc, poisoned, tlp::length_field(count));
        return Ok(vec![dw0, dw1_base | u32::from(code), h2, h3]);
    }
    if count == 0 || count > 1024 {
        return Err(Error::BadField("Dword count outside 1..=1024"));
    }
    let at = (desc[0] & 3) as u8;
    let addr = (u64::from(desc[1]) << 32) | u64::from(desc[0] & !3);
    let addr64 = desc[1] != 0;
    let (f, t) = rt.fmt_type(addr64, false, 0);
    let dw0 = tlp::make_dw0(f, t, tc, attr, at, ecrc, poisoned, tlp::length_field(count));
    let be = u32::from(ctx.last_be & 0xf) << 4 | u32::from(ctx.first_be & 0xf);
    let mut h = vec![dw0, dw1_base | be];
    if addr64 {
        h.push((addr >> 32) as u32);
        h.push(addr as u32 & !3);
    } else {
        h.push(addr as u32 & !3);
    }
    Ok(h)
}

/// Request TLP header from an RQ descriptor, non-ARI. `requester_id` is the core's captured bus/device (function bits
/// come from the descriptor), `tag` the tag to place in the header.
pub fn tlp_from_rq_descriptor(
    desc: &[u32; 4],
    requester_id: u16,
    tag: u8,
    first_be: u8,
    last_be: u8,
) -> Result<Vec<u32>, Error> {
    tlp_from_rq_descriptor_ex(desc, &RqHdrCtx { requester_id, tag, first_be, last_be, ari: false })
}

/// The tag in an RQ descriptor (bits 103:96): the client tag when client-managed tags are enabled.
pub fn rq_descriptor_tag(desc: &[u32; 4]) -> u8 {
    desc[3] as u8
}

/// CC descriptor fields (user to core, 96 bits), PG213 section 2.3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CcDesc {
    pub lower_addr: u8,
    pub addr_type: u8,
    pub byte_count: u16,
    pub locked: bool,
    pub dword_count: u16,
    /// 000 SC, 001 UR, 100 CA.
    pub status: u8,
    pub poisoned: bool,
    pub requester_id: u16,
    pub tag: u8,
    pub target_function: u8,
    pub completer_bus: u8,
    pub completer_id_enable: bool,
    pub tc: u8,
    pub attr: u8,
    pub force_ecrc: bool,
}

impl CcDesc {
    pub fn pack(&self) -> [u32; 3] {
        let mut d = [0u32; 3];
        desc_put(&mut d, 0, 7, u64::from(self.lower_addr));
        desc_put(&mut d, 8, 2, u64::from(self.addr_type));
        desc_put(&mut d, 16, 13, u64::from(self.byte_count));
        desc_put(&mut d, 29, 1, u64::from(self.locked));
        desc_put(&mut d, 32, 11, u64::from(self.dword_count));
        desc_put(&mut d, 43, 3, u64::from(self.status));
        desc_put(&mut d, 46, 1, u64::from(self.poisoned));
        desc_put(&mut d, 48, 16, u64::from(self.requester_id));
        desc_put(&mut d, 64, 8, u64::from(self.tag));
        desc_put(&mut d, 72, 8, u64::from(self.target_function));
        desc_put(&mut d, 80, 8, u64::from(self.completer_bus));
        desc_put(&mut d, 88, 1, u64::from(self.completer_id_enable));
        desc_put(&mut d, 89, 3, u64::from(self.tc));
        desc_put(&mut d, 92, 3, u64::from(self.attr));
        desc_put(&mut d, 95, 1, u64::from(self.force_ecrc));
        d
    }

    pub fn unpack(d: &[u32; 3]) -> Self {
        CcDesc {
            lower_addr: desc_bits(d, 0, 7) as u8,
            addr_type: desc_bits(d, 8, 2) as u8,
            byte_count: desc_bits(d, 16, 13) as u16,
            locked: desc_bits(d, 29, 1) != 0,
            dword_count: desc_bits(d, 32, 11) as u16,
            status: desc_bits(d, 43, 3) as u8,
            poisoned: desc_bits(d, 46, 1) != 0,
            requester_id: desc_bits(d, 48, 16) as u16,
            tag: desc_bits(d, 64, 8) as u8,
            target_function: desc_bits(d, 72, 8) as u8,
            completer_bus: desc_bits(d, 80, 8) as u8,
            completer_id_enable: desc_bits(d, 88, 1) != 0,
            tc: desc_bits(d, 89, 3) as u8,
            attr: desc_bits(d, 92, 3) as u8,
            force_ecrc: desc_bits(d, 95, 1) != 0,
        }
    }
}

/// Completion TLP header from a CC descriptor (non-ARI): `completer_id` is the core's captured bus/device/function; with
/// Completer ID Enable = 0 only the function (bits 74:72) is taken from the descriptor.
pub fn tlp_from_cc_descriptor(desc: &[u32; 3], completer_id: u16) -> Result<Vec<u32>, Error> {
    tlp_from_cc_descriptor_ari(desc, completer_id, false)
}

/// As [`tlp_from_cc_descriptor`] with the ARI choice explicit (ARI: the descriptor's 8-bit function replaces
/// `completer_id[7:0]`).
pub fn tlp_from_cc_descriptor_ari(desc: &[u32; 3], completer_id: u16, ari: bool) -> Result<Vec<u32>, Error> {
    let d = CcDesc::unpack(desc);
    if d.byte_count > 4096 || d.dword_count > 1024 {
        return Err(Error::BadField("byte/dword count above 4096/1024"));
    }
    let cid = if d.completer_id_enable {
        u16::from(d.completer_bus) << 8 | u16::from(d.target_function)
    } else if ari {
        (completer_id & 0xff00) | u16::from(d.target_function)
    } else {
        (completer_id & 0xfff8) | u16::from(d.target_function & 7)
    };
    let fmt = if d.dword_count > 0 { 2 } else { 0 };
    let typ = if d.locked { 0b01011 } else { 0b01010 };
    // PG213: "copy AT from request"; placed in the header's AT bits (see README KNOWN_GAPS).
    let dw0 = tlp::make_dw0(
        fmt,
        typ,
        d.tc,
        d.attr,
        d.addr_type,
        d.force_ecrc,
        d.poisoned,
        tlp::length_field(d.dword_count),
    );
    let dw1 = u32::from(cid) << 16 | u32::from(d.status & 7) << 13 | (u32::from(d.byte_count) & 0xfff);
    let dw2 = u32::from(d.requester_id) << 16 | u32::from(d.tag) << 8 | u32::from(d.lower_addr & 0x7f);
    Ok(vec![dw0, dw1, dw2])
}

/// RC Error Code, descriptor bits 15:12 (PG213 section 2.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RcErrorCode {
    Normal = 0,
    Poisoned = 1,
    UrCaCrs = 2,
    NoDataOrByteCount = 3,
    AttrMismatch = 4,
    AddressError = 5,
    InvalidTag = 6,
    /// [A]: VF not enabled; [C]: terminated by FLR (README KNOWN_GAPS).
    VfOrFlr = 8,
    CompletionTimeout = 9,
}

impl RcErrorCode {
    pub fn bits(self) -> u8 {
        self as u8
    }
    pub fn from_bits(b: u8) -> Option<Self> {
        Some(match b {
            0 => Self::Normal,
            1 => Self::Poisoned,
            2 => Self::UrCaCrs,
            3 => Self::NoDataOrByteCount,
            4 => Self::AttrMismatch,
            5 => Self::AddressError,
            6 => Self::InvalidTag,
            8 => Self::VfOrFlr,
            9 => Self::CompletionTimeout,
            _ => return None,
        })
    }
}

/// RC descriptor fields (core to user, 96 bits), PG213 section 2.5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RcDesc {
    /// 12 bits.
    pub lower_addr: u16,
    pub error_code: u8,
    pub byte_count: u16,
    pub locked: bool,
    pub request_completed: bool,
    pub dword_count: u16,
    pub status: u8,
    pub poisoned: bool,
    pub requester_id: u16,
    pub tag: u8,
    pub completer_id: u16,
    pub tc: u8,
    /// Bits 92 (no snoop) and 93 (relaxed ordering) only; 94 is reserved and not encoded.
    pub attr: u8,
}

impl RcDesc {
    pub fn pack(&self) -> [u32; 3] {
        let mut d = [0u32; 3];
        desc_put(&mut d, 0, 12, u64::from(self.lower_addr));
        desc_put(&mut d, 12, 4, u64::from(self.error_code));
        desc_put(&mut d, 16, 13, u64::from(self.byte_count));
        desc_put(&mut d, 29, 1, u64::from(self.locked));
        desc_put(&mut d, 30, 1, u64::from(self.request_completed));
        desc_put(&mut d, 32, 11, u64::from(self.dword_count));
        desc_put(&mut d, 43, 3, u64::from(self.status));
        desc_put(&mut d, 46, 1, u64::from(self.poisoned));
        desc_put(&mut d, 48, 16, u64::from(self.requester_id));
        desc_put(&mut d, 64, 8, u64::from(self.tag));
        desc_put(&mut d, 72, 16, u64::from(self.completer_id));
        desc_put(&mut d, 89, 3, u64::from(self.tc));
        desc_put(&mut d, 92, 2, u64::from(self.attr & 3));
        d
    }

    pub fn unpack(d: &[u32; 3]) -> Self {
        RcDesc {
            lower_addr: desc_bits(d, 0, 12) as u16,
            error_code: desc_bits(d, 12, 4) as u8,
            byte_count: desc_bits(d, 16, 13) as u16,
            locked: desc_bits(d, 29, 1) != 0,
            request_completed: desc_bits(d, 30, 1) != 0,
            dword_count: desc_bits(d, 32, 11) as u16,
            status: desc_bits(d, 43, 3) as u8,
            poisoned: desc_bits(d, 46, 1) != 0,
            requester_id: desc_bits(d, 48, 16) as u16,
            tag: desc_bits(d, 64, 8) as u8,
            completer_id: desc_bits(d, 72, 16) as u16,
            tc: desc_bits(d, 89, 3) as u8,
            attr: desc_bits(d, 92, 2) as u8,
        }
    }
}

/// RC descriptor from a completion TLP header (Cpl / CplD / CplLk / CplDLk). The TLP carries only Lower Address [6:0];
/// bits 11:7 come from the core's Split Completion Table and are left 0 (patch with [`RcDesc`]).
pub fn rc_descriptor_from_tlp(hdr: &[u32], error_code: RcErrorCode, request_completed: bool) -> Result<[u32; 3], Error> {
    if hdr.len() < 3 {
        return Err(Error::BadField("header shorter than 3 DW"));
    }
    let f = tlp::fmt(hdr[0]);
    let t = tlp::typ(hdr[0]);
    if !(f == 0 || f == 2) || !(t == 0b01010 || t == 0b01011) {
        return Err(Error::UnsupportedTlp("not a completion"));
    }
    let byte_count = match hdr[1] & 0xfff {
        0 => 4096,
        n => n as u16,
    };
    Ok(RcDesc {
        lower_addr: (hdr[2] & 0x7f) as u16,
        error_code: error_code.bits(),
        byte_count,
        locked: t == 0b01011,
        request_completed,
        dword_count: if f == 2 { tlp::length_dw(hdr[0]) } else { 0 },
        status: ((hdr[1] >> 13) & 7) as u8,
        poisoned: tlp::ep(hdr[0]),
        requester_id: (hdr[2] >> 16) as u16,
        tag: (hdr[2] >> 8) as u8,
        completer_id: (hdr[1] >> 16) as u16,
        tc: tlp::tc(hdr[0]),
        attr: tlp::attr3(hdr[0]) & 3,
    }
    .pack())
}

/// The dummy RC descriptor the core sends on a completion timeout: error code 1001, only bit 30, Requester Function
/// [55:48] and Tag [71:64] are valid (PG213 `Handling-of-Completion-Errors`).
pub fn rc_descriptor_completion_timeout(requester_function: u8, tag: u8) -> [u32; 3] {
    RcDesc {
        error_code: RcErrorCode::CompletionTimeout.bits(),
        request_completed: true,
        requester_id: u16::from(requester_function),
        tag,
        ..RcDesc::default()
    }
    .pack()
}
