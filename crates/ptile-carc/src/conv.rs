// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TLP <-> PG213 item conversions: the P-tile shell runs the pcie4 transaction core behind its Avalon-ST ports, so a TLP the application
//! sends becomes a CC (completion) or RQ (request) item and a CQ / RC item the core delivers becomes a TLP on the RX interface.
//! Conventions are those of `ptile-axis`: header DWs DW0 first, payload DWs with wire byte 0 in bits [7:0].

use pcie4_axis::{
    rq_descriptor_from_tlp, tlp as t, CcDesc, CcItem, CqItem, RcDesc, RcItem, RequestType, RqItem,
};
use ptile_axis::Tlp;

/// Application completion TLP -> CC item. The header ID field's bits [18:16] of DW1 (P-tile: `tx_st_hdr_i[82:80]`) name the completing function.
pub fn cc_from_tlp(tl: &Tlp) -> Result<CcItem, String> {
    let h = &tl.hdr;
    if h.len() < 3 {
        return Err(format!("completion header of {} DW", h.len()));
    }
    let dw0 = h[0];
    let bc = h[1] & 0xfff;
    let d = CcDesc {
        lower_addr: (h[2] & 0x7f) as u8,
        addr_type: t::at(dw0),
        byte_count: if bc == 0 { 4096 } else { bc as u16 },
        locked: t::typ(dw0) == 0b01011,
        dword_count: if ptile_axis::has_data(dw0) { t::length_dw(dw0) } else { 0 },
        status: (h[1] >> 13 & 7) as u8,
        poisoned: t::ep(dw0),
        requester_id: (h[2] >> 16) as u16,
        tag: (h[2] >> 8) as u8,
        target_function: (h[1] >> 16 & 7) as u8,
        completer_bus: 0,
        completer_id_enable: false,
        tc: t::tc(dw0),
        attr: t::attr3(dw0),
        force_ecrc: t::td(dw0),
    };
    Ok(CcItem { desc: d.pack(), payload: tl.data.clone(), discontinue: false })
}

/// Application request TLP -> RQ item (the core fills in the Requester ID bus/device; the function comes from the ID field).
pub fn rq_from_tlp(tl: &Tlp, seq: u8) -> Result<RqItem, String> {
    let h = &tl.hdr;
    let desc = rq_descriptor_from_tlp(h, false, false).map_err(|e| format!("{e}"))?;
    Ok(RqItem { desc, payload: tl.data.clone(), first_be: (h[1] & 0xf) as u8, last_be: (h[1] >> 4 & 0xf) as u8, seq_num: seq & 0x3f, ..Default::default() })
}

/// Is this a completion TLP (Cpl, CplD, CplLk, CplDLk)?
pub fn is_completion(dw0: u32) -> bool {
    matches!(t::typ(dw0), 0b01010 | 0b01011) && t::fmt(dw0) <= 2
}

/// CQ item -> request TLP (3-DW header below 4 GB, else 4-DW), with the BAR and function the core decoded.
pub fn tlp_from_cq(it: &CqItem) -> Result<Tlp, String> {
    let d = &it.desc;
    let rt_bits = ((d[2] >> 11) & 0xf) as u8;
    let rt = RequestType::from_bits(rt_bits).ok_or("reserved request type")?;
    let count = (d[2] & 0x7ff) as u16;
    let at = (d[0] & 3) as u8;
    let addr = u64::from(d[1]) << 32 | u64::from(d[0] & !3);
    let (rid, tag) = ((d[2] >> 16) as u16, d[3] as u8);
    let (func, bar) = ((d[3] >> 8) as u8, (d[3] >> 16 & 7) as u8);
    let (tc, attr) = ((d[3] >> 25 & 7) as u8, (d[3] >> 28 & 7) as u8);
    if !rt.has_address() {
        return Err(format!("CQ request type {rt:?} has no address form on the RX interface"));
    }
    let addr64 = addr >> 32 != 0;
    let (fmt, ty) = rt.fmt_type(addr64, rt.carries_data(), 0);
    let dw0 = t::make_dw0(fmt, ty, tc, attr & 3, at, false, false, t::length_field(count));
    let dw1 = u32::from(rid) << 16 | u32::from(tag) << 8 | u32::from(it.last_be & 0xf) << 4 | u32::from(it.first_be & 0xf);
    let hdr = if addr64 { vec![dw0, dw1, (addr >> 32) as u32, addr as u32 & !3] } else { vec![dw0, dw1, addr as u32 & !3] };
    // (attribute bit 2 = ID-based ordering is DW0 bit 18: the descriptor order {IDO, RO, NS} = attr3)
    let mut hdr = hdr;
    hdr[0] |= u32::from(attr >> 2 & 1) << 18;
    let data = if rt.carries_data() { it.payload.clone() } else { Vec::new() };
    Ok(Tlp { hdr, data, bar, func, ..Default::default() })
}

/// RC item -> completion TLP.
pub fn tlp_from_rc(it: &RcItem) -> Tlp {
    let d = RcDesc::unpack(&it.desc);
    let has_data = d.dword_count > 0 && !it.payload.is_empty();
    let n = usize::from(d.dword_count);
    let dw0 = t::make_dw0(if has_data { 2 } else { 0 }, if d.locked { 0b01011 } else { 0b01010 }, d.tc, d.attr & 3, 0, false, d.poisoned, t::length_field(if has_data { d.dword_count } else { 0 }));
    let bc = u32::from(d.byte_count) & 0xfff;
    let dw1 = u32::from(d.completer_id) << 16 | u32::from(d.status & 7) << 13 | bc;
    let dw2 = u32::from(d.requester_id) << 16 | u32::from(d.tag) << 8 | u32::from(d.lower_addr & 0x7f);
    let data = if has_data { it.payload[..n.min(it.payload.len())].to_vec() } else { Vec::new() };
    Tlp { hdr: vec![dw0, dw1, dw2], data, ..Default::default() }
}
