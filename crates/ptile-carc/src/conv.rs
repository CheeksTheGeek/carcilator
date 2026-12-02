// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TLP <-> PG213 item conversions: the P-tile shell runs the pcie4 transaction core behind its Avalon-ST ports, so a TLP the application
//! sends becomes a CC (completion) or RQ (request) item and a CQ / RC item the core delivers becomes a TLP on the RX interface.
//! Conventions are those of `ptile-axis`: header DWs DW0 first, payload DWs with wire byte 0 in bits [7:0].
//!
//! SR-IOV: the core numbers functions with ARI function numbers ([`pcie4_carc::cfg::MultiCfg`]); the P-tile interface names a function by
//! (PF, `vf_active`, VF number): `tx_st_hdr_i[95:84]` / `[83]` / `[82:80]` and `rx_st_vf_num_o` / `rx_st_vf_active_o` / `rx_st_func_num_o`.
//! [`FnMap`] converts between the two. `[I]` The VF number counts from 0 within its PF.
//!
//! Function numbers here are the core's 16-bit function offsets from its base Routing ID (`pcie4_axis::routing`): below 256 the ARI function
//! number, above it a VF on a further bus number (2048 VFs). The descriptors carry the offset as a bus offset (`completer_bus` / the high
//! byte of the Requester ID) and a function byte; the CQ descriptor's `Target Function` has the low byte only and the core's sideband
//! (`Outputs::cq_fn_hi`) the rest.

use pcie4_axis::{
    rq_descriptor_from_tlp, tlp as t, CcDesc, CcItem, CqItem, RcDesc, RcItem, RequestType, RqItem,
};
use pcie4_carc::cfg::MultiCfg;
use ptile_axis::Tlp;

/// The function numbering of the core as the P-tile interface names functions.
#[derive(Clone, Debug, Default)]
pub struct FnMap(pub Option<MultiCfg>);

impl FnMap {
    pub fn is_multi(&self) -> bool {
        self.0.is_some()
    }

    /// ARI function number -> (PF, vf_active, VF number within the PF).
    pub fn split(&self, f: u16) -> (u8, bool, u16) {
        match &self.0 {
            Some(m) => match m.vf_of(usize::from(f)) {
                Some((pf, k)) => (pf as u8, true, k as u16),
                None => (f as u8, false, 0),
            },
            None => (f as u8, false, 0),
        }
    }

    /// (PF, vf_active, VF number) -> ARI function number, `None` for a function the configuration does not have.
    pub fn join(&self, pf: u8, vfa: bool, vf: u16) -> Option<u16> {
        let Some(m) = &self.0 else { return (!vfa && pf == 0).then_some(0) };
        if usize::from(pf) >= usize::from(m.pfs) {
            return None;
        }
        if !vfa {
            return Some(u16::from(pf));
        }
        (vf < m.vf_count(usize::from(pf))).then(|| m.vf_func(usize::from(pf), usize::from(vf)) as u16)
    }

    /// The function a TX header's ID field names (`tx_st_hdr_i[95:80]` = DW1 [31:16]).
    pub fn of_id(&self, dw1: u32) -> Option<u16> {
        let id = dw1 >> 16;
        self.join((id & 7) as u8, id >> 3 & 1 != 0, (id >> 4 & 0xfff) as u16)
    }
}

/// Application completion TLP -> CC item. The header ID field's bits [18:16] of DW1 (P-tile: `tx_st_hdr_i[82:80]`) name the completing function; on a
/// multi-function core the ID field names a PF or a VF and the item carries the completer function (`bus` is the bus number of the endpoint).
pub fn cc_from_tlp(tl: &Tlp, fm: &FnMap, bus: u8) -> Result<CcItem, String> {
    let h = &tl.hdr;
    if h.len() < 3 {
        return Err(format!("completion header of {} DW", h.len()));
    }
    let dw0 = h[0];
    let bc = h[1] & 0xfff;
    let (target_function, completer_bus, completer_id_enable) = if fm.is_multi() {
        let f = fm.of_id(h[1]).ok_or_else(|| format!("completion from function {:#06x} of the ID field: no such PF / VF", h[1] >> 16))?;
        // the Completer ID form: bus offset + function byte (a VF above function 255 is on bus + f / 256)
        let (bo, fb) = pcie4_axis::routing::split(f);
        (fb, bus.wrapping_add(bo), true)
    } else {
        ((h[1] >> 16 & 7) as u8, 0, false)
    };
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
        target_function,
        completer_bus,
        completer_id_enable,
        tc: t::tc(dw0),
        attr: t::attr3(dw0),
        force_ecrc: t::td(dw0),
    };
    Ok(CcItem { desc: d.pack(), payload: tl.data.clone(), discontinue: false })
}

/// An Unsupported Request completion for the non-posted request `req` (a CQ-delivered TLP) from function `f` (ARI number): what the IP sends
/// for a request to a function in FLR (guide 3.2.1.4).
pub fn ur_cc(req: &Tlp, f: u16, bus: u8) -> CcItem {
    let dw0 = req.hdr[0];
    let rid = (req.hdr[1] >> 16) as u16;
    let tag = (req.hdr[1] >> 8) as u8;
    let d = CcDesc {
        byte_count: 4,
        status: 1,
        requester_id: rid,
        tag,
        target_function: f as u8,
        completer_bus: bus.wrapping_add((f >> 8) as u8),
        completer_id_enable: true,
        tc: t::tc(dw0),
        attr: t::attr3(dw0),
        ..Default::default()
    };
    CcItem { desc: d.pack(), payload: Vec::new(), discontinue: false }
}

/// Application request TLP -> RQ item (the core fills in the Requester ID bus/device; the function comes from the ID field). On a
/// multi-function core the Requester ID is the endpoint's bus and the ARI function number of the PF / VF the ID field names.
pub fn rq_from_tlp(tl: &Tlp, seq: u8, fm: &FnMap, bus: u8) -> Result<RqItem, String> {
    let h = &tl.hdr;
    let desc = if fm.is_multi() {
        let f = fm.of_id(h[1]).ok_or_else(|| format!("request from function {:#06x} of the ID field: no such PF / VF", h[1] >> 16))?;
        let mut hh = h.clone();
        hh[1] = u32::from(pcie4_axis::routing::routing_id(u16::from(bus) << 8, f)) << 16 | (h[1] & 0xffff);
        rq_descriptor_from_tlp(&hh, true, true).map_err(|e| format!("{e}"))?
    } else {
        rq_descriptor_from_tlp(h, false, false).map_err(|e| format!("{e}"))?
    };
    Ok(RqItem { desc, payload: tl.data.clone(), first_be: (h[1] & 0xf) as u8, last_be: (h[1] >> 4 & 0xf) as u8, seq_num: seq & 0x3f, ..Default::default() })
}

/// Is this a completion TLP (Cpl, CplD, CplLk, CplDLk)?
pub fn is_completion(dw0: u32) -> bool {
    matches!(t::typ(dw0), 0b01010 | 0b01011) && t::fmt(dw0) <= 2
}

/// CQ item -> request TLP (3-DW header below 4 GB, else 4-DW), with the BAR and function the core decoded.
pub fn tlp_from_cq(it: &CqItem, fm: &FnMap, fn_hi: u8) -> Result<Tlp, String> {
    let d = &it.desc;
    let rt_bits = ((d[2] >> 11) & 0xf) as u8;
    let rt = RequestType::from_bits(rt_bits).ok_or("reserved request type")?;
    let count = (d[2] & 0x7ff) as u16;
    let at = (d[0] & 3) as u8;
    let addr = u64::from(d[1]) << 32 | u64::from(d[0] & !3);
    let (rid, tag) = ((d[2] >> 16) as u16, d[3] as u8);
    let (f, bar) = (u16::from(fn_hi) << 8 | (d[3] >> 8 & 0xff) as u16, (d[3] >> 16 & 7) as u8);
    let (func, vf_active, vf_num) = fm.split(f);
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
    Ok(Tlp { hdr, data, bar, func, vf_active, vf_num, ..Default::default() })
}

/// RC item -> completion TLP; the function that sent the request is the low byte of the Requester ID (ARI) on a multi-function core.
pub fn tlp_from_rc(it: &RcItem, fm: &FnMap, bus: u8) -> Tlp {
    let d = RcDesc::unpack(&it.desc);
    let has_data = d.dword_count > 0 && !it.payload.is_empty();
    let n = usize::from(d.dword_count);
    let dw0 = t::make_dw0(if has_data { 2 } else { 0 }, if d.locked { 0b01011 } else { 0b01010 }, d.tc, d.attr & 3, 0, false, d.poisoned, t::length_field(if has_data { d.dword_count } else { 0 }));
    let bc = u32::from(d.byte_count) & 0xfff;
    let dw1 = u32::from(d.completer_id) << 16 | u32::from(d.status & 7) << 13 | bc;
    let dw2 = u32::from(d.requester_id) << 16 | u32::from(d.tag) << 8 | u32::from(d.lower_addr & 0x7f);
    let data = if has_data { it.payload[..n.min(it.payload.len())].to_vec() } else { Vec::new() };
    let (func, vf_active, vf_num) = if fm.is_multi() { fm.split(pcie4_axis::routing::function_of(u16::from(bus) << 8, d.requester_id)) } else { (0, false, 0) };
    Tlp { hdr: vec![dw0, dw1, dw2], data, func, vf_active, vf_num, ..Default::default() }
}
