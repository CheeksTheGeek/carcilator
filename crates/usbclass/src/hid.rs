// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Human Interface Devices (HID 1.11, `hid1_11.txt`; usage tables `hut1_7.txt`): the report descriptor parser of 6.2.2 (short and long
//! items, global / local / main items, collections, push / pop, report sizes per Report ID), the HID descriptor and interface
//! validators, the HID checker (class requests, interrupt reports against the parsed descriptor, boot protocol, idle rate), a device
//! function (boot keyboard + a report-ID device with Input, Output and Feature reports) and the host driver.

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::{Cfg, Iface, T_HID, T_HID_REPORT};
use crate::xfer::{Ev, Pipe, R, Rate, XErr, class_if_in, class_if_out};
use periph::Violation;
use std::collections::BTreeMap;
use usb::desc::Setup;

pub const CLS_HID: u8 = 3;
pub mod hreq {
    pub const GET_REPORT: u8 = 1;
    pub const GET_IDLE: u8 = 2;
    pub const GET_PROTOCOL: u8 = 3;
    pub const SET_REPORT: u8 = 9;
    pub const SET_IDLE: u8 = 0xA;
    pub const SET_PROTOCOL: u8 = 0xB;
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the report descriptor parser (6.2.2)
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Input,
    Output,
    Feature,
}

/// One field of a report: `count` values of `size` bits at `bit` (from the first data bit after the Report ID byte).
#[derive(Clone, Debug)]
pub struct Field {
    pub kind: Kind,
    pub id: u8,
    pub bit: u32,
    pub size: u32,
    pub count: u32,
    pub flags: u32,
    pub lmin: i64,
    pub lmax: i64,
    pub usage_page: u32,
    pub usages: Vec<u32>,
}

impl Field {
    pub fn constant(&self) -> bool {
        self.flags & 1 != 0
    }
    pub fn array(&self) -> bool {
        self.flags & 2 == 0
    }
    pub fn null_state(&self) -> bool {
        self.flags & 0x40 != 0
    }
}

/// Bounds on what a device can make the parser keep: a report of at most 64 KiB, 4096 usages over the whole descriptor.
pub const MAX_REPORT_BITS: u64 = 64 * 1024 * 8;
pub const MAX_USAGES: usize = 4096;

/// What is wrong with a report descriptor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// An item runs past the end of the descriptor, or a long item is malformed (HID-3).
    Truncated(usize),
    /// Unbalanced Collection / End Collection (HID-4).
    Collections(String),
    /// Push / Pop mismatch (HID-4).
    PushPop(String),
    /// A main data item without Report Size, Report Count or Logical Minimum / Maximum, or with Minimum > Maximum (HID-5).
    Globals(String),
    /// Report ID 0, or a report without an ID once IDs are in use (HID-5).
    ReportId(String),
}

#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub fields: Vec<Field>,
    pub issues: Vec<Issue>,
    /// Bit length of each report by (kind, report ID), without the Report ID byte.
    pub bits: BTreeMap<(Kind, u8), u32>,
    pub uses_ids: bool,
}

impl Parsed {
    /// Byte length of the report `kind` / `id` on the wire (with the Report ID byte when IDs are used).
    pub fn wire_len(&self, kind: Kind, id: u8) -> Option<usize> {
        let b = *self.bits.get(&(kind, id))?;
        Some(b.div_ceil(8) as usize + usize::from(self.uses_ids))
    }
    pub fn ids(&self, kind: Kind) -> Vec<u8> {
        self.bits.keys().filter(|(k, _)| *k == kind).map(|(_, i)| *i).collect()
    }
}

#[derive(Clone, Debug, Default)]
struct Globals {
    page: u32,
    lmin: Option<i64>,
    lmax: Option<i64>,
    size: Option<u32>,
    count: Option<u32>,
    id: u8,
}

fn signed(v: u32, size: usize) -> i64 {
    match size {
        1 => i64::from(v as u8 as i8),
        2 => i64::from(v as u16 as i16),
        _ => i64::from(v as i32),
    }
}

/// Parse a report descriptor (HID 1.11 6.2.2).
pub fn parse_report(d: &[u8]) -> Parsed {
    let b = B(d);
    let mut p = Parsed::default();
    let mut g = Globals::default();
    let mut stack: Vec<Globals> = Vec::new();
    let mut usages: Vec<u32> = Vec::new();
    let (mut umin, mut umax): (Option<u32>, Option<u32>) = (None, None);
    let mut depth = 0i32;
    let mut off: BTreeMap<(Kind, u8), u32> = BTreeMap::new();
    let mut used = 0usize;
    let mut ids_seen = false;
    let mut data_before_id = false;
    let mut i = 0;
    while i < d.len() {
        let pre = b.u8(i);
        if pre == 0xFE {
            // long item (6.2.2.3): prefix, bDataSize, bLongItemTag, data
            let n = usize::from(b.u8(i + 1));
            if i + 3 + n > d.len() {
                p.issues.push(Issue::Truncated(i));
                break;
            }
            i += 3 + n;
            continue;
        }
        let size = match pre & 3 {
            3 => 4,
            n => usize::from(n),
        };
        if i + 1 + size > d.len() {
            p.issues.push(Issue::Truncated(i));
            break;
        }
        let mut raw = 0u32;
        for k in 0..size {
            raw |= u32::from(b.u8(i + 1 + k)) << (8 * k);
        }
        let (ty, tag) = ((pre >> 2) & 3, pre >> 4);
        i += 1 + size;
        match (ty, tag) {
            // main items
            (0, 8..=9) | (0, 0xB) => {
                let kind = match tag {
                    8 => Kind::Input,
                    9 => Kind::Output,
                    _ => Kind::Feature,
                };
                let (lmin, lmax) = (g.lmin, g.lmax);
                let (sz, ct) = (g.size.unwrap_or(0), g.count.unwrap_or(0));
                let constant = raw & 1 != 0;
                if !constant && (lmin.is_none() || lmax.is_none()) {
                    p.issues.push(Issue::Globals(format!("main item at {} has no Logical Minimum / Maximum", i - 1 - size)));
                } else if let (Some(a), Some(z)) = (lmin, lmax)
                    && a > z
                    && !constant
                {
                    p.issues.push(Issue::Globals(format!("Logical Minimum {a} above Logical Maximum {z}")));
                }
                let bad_size = sz == 0 || sz > 32 || ct == 0;
                if bad_size {
                    p.issues.push(Issue::Globals(format!("main item at {} with Report Size {sz} Report Count {ct}", i - 1 - size)));
                }
                let cur = u64::from(*off.get(&(kind, g.id)).unwrap_or(&0));
                let end = cur + u64::from(sz) * u64::from(ct);
                let too_long = end > MAX_REPORT_BITS;
                if too_long {
                    p.issues.push(Issue::Globals(format!("report {kind:?}/{} longer than {MAX_REPORT_BITS} bits", g.id)));
                }
                if g.id == 0 && ids_seen {
                    p.issues.push(Issue::ReportId("a report without Report ID although others have one".into()));
                }
                if g.id == 0 && !ids_seen {
                    data_before_id = true;
                }
                if !bad_size && !too_long {
                    let room = MAX_USAGES.saturating_sub(used);
                    let mut us: Vec<u32> = usages.iter().copied().take(room).collect();
                    if let (Some(a), Some(z)) = (umin, umax) {
                        let hi = z.min(a.saturating_add(0xFFFF));
                        us = (a..=hi).take(room).collect();
                    }
                    used += us.len();
                    let o = off.entry((kind, g.id)).or_insert(0);
                    p.fields.push(Field { kind, id: g.id, bit: *o, size: sz, count: ct, flags: raw, lmin: lmin.unwrap_or(0), lmax: lmax.unwrap_or(0), usage_page: g.page, usages: us });
                    *o = end as u32;
                }
                usages.clear();
                umin = None;
                umax = None;
            }
            (0, 0xA) => {
                depth += 1;
                usages.clear();
                umin = None;
                umax = None;
            }
            (0, 0xC) => {
                depth -= 1;
                if depth < 0 {
                    p.issues.push(Issue::Collections("End Collection without Collection".into()));
                    depth = 0;
                }
            }
            // global items
            (1, 0) => g.page = raw,
            (1, 1) => g.lmin = Some(signed(raw, size)),
            (1, 2) => {
                let s = signed(raw, size);
                // a maximum that reads negative next to a non-negative minimum is an unsigned value
                g.lmax = Some(if s < 0 && g.lmin.is_some_and(|m| m >= 0) { i64::from(raw) } else { s });
            }
            (1, 7) => g.size = Some(raw),
            (1, 8) => {
                if raw == 0 || raw > 255 {
                    p.issues.push(Issue::ReportId(format!("Report ID {raw}")));
                } else {
                    if data_before_id && !ids_seen {
                        p.issues.push(Issue::ReportId("Report ID used after a report without one".into()));
                    }
                    ids_seen = true;
                    g.id = raw as u8;
                }
            }
            (1, 9) => g.count = Some(raw),
            (1, 0xA) => stack.push(g.clone()),
            (1, 0xB) => match stack.pop() {
                Some(x) => g = x,
                None => p.issues.push(Issue::PushPop("Pop without Push".into())),
            },
            // local items
            (2, 0) => {
                if usages.len() < MAX_USAGES {
                    usages.push(raw);
                }
            }
            (2, 1) => umin = Some(raw),
            (2, 2) => umax = Some(raw),
            _ => {}
        }
    }
    if depth != 0 {
        p.issues.push(Issue::Collections(format!("{depth} Collection(s) not closed")));
    }
    if !stack.is_empty() {
        p.issues.push(Issue::PushPop(format!("{} Push without Pop", stack.len())));
    }
    p.bits = off;
    p.uses_ids = ids_seen;
    p
}

/// The value of `size` bits at bit `bit` of `data` (little-endian bit order), `None` past the end.
pub fn extract(data: &[u8], bit: u32, size: u32, signed_v: bool) -> Option<i64> {
    if size == 0 || size > 32 {
        return None;
    }
    let mut v: u64 = 0;
    for k in 0..size {
        let pos = bit + k;
        let byte = *data.get((pos / 8) as usize)?;
        v |= u64::from((byte >> (pos % 8)) & 1) << k;
    }
    Some(if signed_v && v >> (size - 1) & 1 != 0 { v as i64 - (1i64 << size) } else { v as i64 })
}

pub fn put(data: &mut [u8], bit: u32, size: u32, v: u64) {
    for k in 0..size {
        let pos = bit + k;
        if let Some(b) = data.get_mut((pos / 8) as usize) {
            if (v >> k) & 1 != 0 {
                *b |= 1 << (pos % 8);
            } else {
                *b &= !(1 << (pos % 8));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the boot keyboard and the report-ID device of the model
// ---------------------------------------------------------------------------------------------------------------------------------

/// The report descriptor of a boot keyboard (HID 1.11 Appendix B.1).
pub fn boot_keyboard_report() -> Vec<u8> {
    vec![
        0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x95, 0x01, 0x75, 0x08, 0x81, 0x01, 0x95, 0x05, 0x75, 0x01, 0x05,
        0x08, 0x19, 0x01, 0x29, 0x05, 0x91, 0x02, 0x95, 0x01, 0x75, 0x03, 0x91, 0x01, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00, 0x25, 0x65, 0x05, 0x07, 0x19, 0x00, 0x29, 0x65, 0x81, 0x00, 0xC0,
    ]
}

/// A report-ID device: Input 1 (8 buttons, X, Y), Feature 2 (two vendor bytes), Output 3 (4 LED bits).
pub fn id_device_report() -> Vec<u8> {
    vec![
        0x05, 0x01, 0x09, 0x05, 0xA1, 0x01, 0x85, 0x01, 0x05, 0x09, 0x19, 0x01, 0x29, 0x08, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25,
        0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x02, 0x85, 0x02, 0x06, 0x00, 0xFF, 0x09, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x02, 0xB1, 0x02, 0x85, 0x03, 0x05, 0x08, 0x09, 0x01, 0x15,
        0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x04, 0x91, 0x02, 0x75, 0x04, 0x95, 0x01, 0x91, 0x03, 0xC0,
    ]
}

/// A HID class descriptor (6.2.1) announcing one report descriptor of `len` bytes.
pub fn hid_desc(len: u16) -> Vec<u8> {
    vec![9, T_HID, 0x11, 0x01, 0, 1, T_HID_REPORT, len as u8, (len >> 8) as u8]
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptor validation
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn hid_ifaces(cfg: &Cfg) -> Vec<&Iface> {
    cfg.ifaces.iter().filter(|f| f.class == CLS_HID).collect()
}

fn issue_rule(i: &Issue) -> Rule {
    match i {
        Issue::Truncated(_) => Rule::HidReportItems,
        Issue::Collections(_) | Issue::PushPop(_) => Rule::HidReportStructure,
        Issue::Globals(_) | Issue::ReportId(_) => Rule::HidReportGlobals,
    }
}

/// The rules on a report descriptor of the boot keyboard or mouse (Appendix B): the input report layout.
fn boot_layout(p: &Parsed, proto: u8) -> bool {
    match proto {
        1 => p.wire_len(Kind::Input, 0) == Some(8) && !p.uses_ids && p.fields.iter().find(|f| f.kind == Kind::Output).is_some_and(|f| f.size * f.count == 5),
        _ => !p.uses_ids && p.bits.get(&(Kind::Input, 0)).is_some_and(|b| *b >= 24),
    }
}

pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in hid_ifaces(cfg) {
        if f.sub > 1 {
            vs.viol(Rule::HidIface, format!("interface {}: bInterfaceSubClass {}", f.num, f.sub));
        }
        if f.sub == 1 && !matches!(f.proto, 1 | 2) {
            vs.viol(Rule::HidIface, format!("interface {}: boot interface with protocol {}", f.num, f.proto));
        }
        if f.sub == 0 && f.proto != 0 {
            vs.viol(Rule::HidIface, format!("interface {}: protocol {} without the boot subclass", f.num, f.proto));
        }
        match f.eps.iter().find(|e| e.is_in() && e.ty() == 3) {
            None => vs.viol(Rule::HidIface, format!("interface {}: no interrupt IN endpoint", f.num)),
            Some(e) if e.interval == 0 => vs.viol(Rule::HidIface, format!("interface {}: interrupt endpoint bInterval 0", f.num)),
            Some(_) => {}
        }
        let h: Vec<&Vec<u8>> = f.extra_of(T_HID).collect();
        if h.len() != 1 {
            vs.viol(Rule::HidDesc, format!("interface {}: {} HID descriptors", f.num, h.len()));
        }
        for d in h {
            let x = B(d);
            let n = usize::from(x.u8(5));
            if n < 1 {
                vs.viol(Rule::HidDesc, format!("interface {}: bNumDescriptors {n}", f.num));
            }
            if x.len() != 6 + 3 * n {
                vs.viol(Rule::HidDesc, format!("interface {}: HID descriptor of {} bytes for {n} class descriptors", f.num, x.len()));
            }
            if x.u8(6) != T_HID_REPORT {
                vs.viol(Rule::HidDesc, format!("interface {}: the first class descriptor is type {:#x}, not the report descriptor", f.num, x.u8(6)));
            }
        }
    }
}

/// The rules on a report descriptor read from `iface`.
pub fn validate_report(d: &[u8], f: Option<&Iface>, declared: Option<u16>, vs: &mut Vs) -> Parsed {
    let p = parse_report(d);
    for i in &p.issues {
        vs.viol(issue_rule(i), format!("{i:?}"));
    }
    if declared.is_some_and(|n| usize::from(n) != d.len()) {
        vs.viol(Rule::HidDesc, format!("wDescriptorLength {:?} but the report descriptor is {} bytes", declared, d.len()));
    }
    if let Some(f) = f
        && f.sub == 1
        && !boot_layout(&p, f.proto)
    {
        vs.viol(Rule::HidBootFormat, format!("interface {}: the report descriptor does not describe the boot report of protocol {}", f.num, f.proto));
    }
    p
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker
// ---------------------------------------------------------------------------------------------------------------------------------

struct Dev {
    iface: u8,
    boot: Option<u8>,
    in_ep: u8,
    declared: Option<u16>,
    parsed: Option<Parsed>,
    protocol: u8,
    idle: u8,
    last_in: Option<(Vec<u8>, Ps)>,
    last_set: BTreeMap<(u8, u8), Vec<u8>>,
}

pub struct HidCheck {
    vs: Vs,
    devs: Vec<Dev>,
    cfg: Cfg,
}

impl HidCheck {
    pub fn new(cfg: &Cfg) -> HidCheck {
        let devs = hid_ifaces(cfg)
            .into_iter()
            .filter(|f| f.alt == 0)
            .map(|f| Dev {
                iface: f.num,
                boot: (f.sub == 1).then_some(f.proto),
                in_ep: f.eps.iter().find(|e| e.is_in() && e.ty() == 3).map_or(0, |e| e.number()),
                declared: f.extra_of(T_HID).next().map(|d| B(d).u16(7)),
                parsed: None,
                protocol: 1,
                idle: 0,
                last_in: None,
                last_set: BTreeMap::new(),
            })
            .collect();
        HidCheck { vs: Vs::default(), devs, cfg: cfg.clone() }
    }

    fn ctl(&mut self, s: &Setup, out: &[u8], res: &R<Vec<u8>>) {
        let idx = s.w_index as u8;
        let Some(di) = self.devs.iter().position(|d| d.iface == idx) else { return };
        if s.bm_request_type == 0x81 && s.b_request == 6 && s.w_value >> 8 == u16::from(T_HID_REPORT) {
            if let Ok(d) = res {
                let f = self.cfg.iface(idx, 0).cloned();
                let declared = self.devs.get(di).and_then(|x| x.declared);
                let p = validate_report(d, f.as_ref(), declared, &mut self.vs);
                if let Some(x) = self.devs.get_mut(di) {
                    x.parsed = Some(p);
                }
            }
            return;
        }
        if s.bm_request_type & 0x60 != 0x20 || s.bm_request_type & 0x1F != 1 {
            return;
        }
        let Some(dv) = self.devs.get_mut(di) else { return };
        let ok = res.is_ok();
        let stalled = *res == Err(XErr::Stall);
        match s.b_request {
            hreq::GET_REPORT | hreq::SET_REPORT => {
                let (ty, id) = ((s.w_value >> 8) as u8, s.w_value as u8);
                let get = s.b_request == hreq::GET_REPORT;
                if !(1..=3).contains(&ty) || s.bm_request_type != if get { 0xA1 } else { 0x21 } {
                    self.vs.viol(Rule::HidRequest, format!("{} with report type {ty} and bmRequestType {:#x}", if get { "GET_REPORT" } else { "SET_REPORT" }, s.bm_request_type));
                    return;
                }
                let kind = [Kind::Input, Kind::Output, Kind::Feature].get(usize::from(ty) - 1).copied().unwrap_or(Kind::Input);
                let Some(p) = &dv.parsed else { return };
                let want = p.wire_len(kind, id);
                if let (Some(w), true) = (want, ok) {
                    let got = if get { res.as_ref().map_or(0, |d| d.len()) } else { out.len() };
                    if got != w.min(usize::from(s.w_length)) && got != w {
                        self.vs.viol(Rule::HidRequest, format!("report {ty}/{id}: {got} bytes for a report of {w}"));
                    }
                    if !get {
                        dv.last_set.insert((ty, id), out.to_vec());
                    } else if let Some(prev) = dv.last_set.get(&(ty, id))
                        && ty != 1
                        && prev != res.as_ref().map_or(prev, |d| d)
                    {
                        self.vs.viol(Rule::HidResult, format!("GET_REPORT {ty}/{id} returned {:02x?}, SET_REPORT had stored {:02x?}", res.as_ref().ok(), prev));
                    }
                }
            }
            hreq::SET_IDLE => {
                if s.w_length != 0 || s.bm_request_type != 0x21 {
                    self.vs.viol(Rule::HidRequest, format!("SET_IDLE wLength {} bmRequestType {:#x}", s.w_length, s.bm_request_type));
                }
                if ok && s.w_value as u8 == 0 {
                    dv.idle = (s.w_value >> 8) as u8;
                    dv.last_in = None;
                }
            }
            hreq::GET_IDLE => {
                if s.w_length != 1 || s.bm_request_type != 0xA1 {
                    self.vs.viol(Rule::HidRequest, format!("GET_IDLE wLength {}", s.w_length));
                }
                if let Ok(d) = res
                    && (d.len() != 1 || B(d).u8(0) != dv.idle)
                {
                    self.vs.viol(Rule::HidResult, format!("GET_IDLE returned {d:02x?}, the idle rate is {}", dv.idle));
                }
            }
            hreq::SET_PROTOCOL => {
                if s.w_length != 0 || s.w_value > 1 || s.bm_request_type != 0x21 {
                    self.vs.viol(Rule::HidRequest, format!("SET_PROTOCOL wValue {} wLength {}", s.w_value, s.w_length));
                }
                if dv.boot.is_none() && ok {
                    self.vs.viol(Rule::HidStall, "SET_PROTOCOL accepted by an interface that is not a boot interface".into());
                }
                if dv.boot.is_some() && stalled && s.w_value <= 1 && s.w_length == 0 {
                    self.vs.viol(Rule::HidStall, "SET_PROTOCOL STALLed by a boot interface".into());
                }
                if ok && s.w_value <= 1 && dv.boot.is_some() {
                    dv.protocol = s.w_value as u8;
                }
            }
            hreq::GET_PROTOCOL => {
                if s.w_length != 1 || s.bm_request_type != 0xA1 {
                    self.vs.viol(Rule::HidRequest, format!("GET_PROTOCOL wLength {}", s.w_length));
                }
                if dv.boot.is_none() && ok {
                    self.vs.viol(Rule::HidStall, "GET_PROTOCOL accepted by an interface that is not a boot interface".into());
                }
                if let Ok(d) = res
                    && dv.boot.is_some()
                    && (d.len() != 1 || B(d).u8(0) != dv.protocol)
                {
                    self.vs.viol(Rule::HidResult, format!("GET_PROTOCOL returned {d:02x?}, the protocol is {}", dv.protocol));
                }
            }
            _ => {}
        }
    }

    fn report(&mut self, t: Ps, ep: u8, d: &[u8]) {
        let Some(dv) = self.devs.iter_mut().find(|x| x.in_ep == ep & 0xF) else { return };
        // idle rate (7.2.4): with an indefinite idle an unchanged report is not repeated; a repeat comes after the duration (+-10% + 2 ms)
        if let Some((prev, t0)) = &dv.last_in
            && prev == d
        {
            if dv.idle == 0 {
                self.vs.viol(Rule::HidIdle, "the same report twice with an indefinite idle rate".into());
            } else {
                let dur = u64::from(dv.idle) * 4_000_000_000;
                let min = (dur * 9 / 10).saturating_sub(2_000_000_000);
                if t.saturating_sub(*t0) < min {
                    self.vs.viol(Rule::HidIdle, format!("repeat after {} ps, idle duration {dur} ps", t.saturating_sub(*t0)));
                }
            }
        }
        dv.last_in = Some((d.to_vec(), t));
        let boot_mode = dv.boot.is_some() && dv.protocol == 0;
        if boot_mode {
            let (lo, hi) = if dv.boot == Some(1) { (8, 8) } else { (3, 8) };
            if d.len() < lo || d.len() > hi {
                self.vs.viol(Rule::HidInReport, format!("boot protocol report of {} bytes", d.len()));
            }
            if dv.boot == Some(1) && B(d).u8(1) != 0 {
                self.vs.viol(Rule::HidInValue, "boot keyboard reserved byte is not zero".into());
            }
            return;
        }
        let Some(p) = &dv.parsed else { return };
        let (id, body, hdr) = if p.uses_ids { (B(d).u8(0), d.get(1..).unwrap_or(&[]), 1) } else { (0, d, 0) };
        let Some(want) = p.wire_len(Kind::Input, id) else {
            self.vs.viol(Rule::HidInReport, format!("report ID {id} is not an Input report of the descriptor"));
            return;
        };
        if d.len() != want {
            self.vs.viol(Rule::HidInReport, format!("Input report {id} of {} bytes, the descriptor says {want}", d.len()));
            return;
        }
        let _ = hdr;
        for f in p.fields.iter().filter(|f| f.kind == Kind::Input && f.id == id) {
            for k in 0..f.count {
                let bit = u64::from(f.bit) + u64::from(k) * u64::from(f.size);
                if bit + u64::from(f.size) > body.len() as u64 * 8 {
                    break;
                }
                let v = extract(body, bit as u32, f.size, f.lmin < 0);
                if f.constant() {
                    if v != Some(0) {
                        self.vs.viol(Rule::HidInValue, format!("constant field at bit {} is {v:?}", f.bit));
                    }
                } else if let Some(v) = v
                    && !f.null_state()
                    && (v < f.lmin || v > f.lmax)
                {
                    self.vs.viol(Rule::HidInValue, format!("value {v} outside {}..{}", f.lmin, f.lmax));
                }
            }
        }
    }
}

impl ClassCheck for HidCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res } => self.ctl(s, out, res),
            Ev::IntIn { ep, res: Ok(d) } => self.report(t, *ep, d),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the device-side function
// ---------------------------------------------------------------------------------------------------------------------------------

/// Deliberate defects of the HID function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HidFault {
    #[default]
    None,
    /// The keyboard report is 7 bytes (HID-9).
    ShortReport,
    /// A keycode above the Logical Maximum (HID-10).
    KeyOutOfRange,
    /// The keyboard reserved byte is not zero (HID-10).
    ReservedNonZero,
    /// The idle rate is ignored: the unchanged report is sent again at once (HID-11).
    IdleIgnored,
    /// GET_IDLE returns the wrong rate (HID-8).
    GetIdleWrong,
    /// GET_PROTOCOL returns the wrong protocol (HID-8).
    GetProtocolWrong,
    /// SET_PROTOCOL is accepted by the non-boot interface (HID-12).
    ProtocolOnNonBoot,
    /// SET_PROTOCOL is STALLed by the boot keyboard (HID-12).
    ProtocolStall,
    /// GET_REPORT(Feature) returns something other than what SET_REPORT stored (HID-8).
    FeatureNotStored,
    /// The report descriptor is one byte longer than wDescriptorLength (HID-1).
    WrongDescLength,
    /// The boot keyboard report descriptor is a mouse-style descriptor (HID-6).
    NotBootLayout,
}

pub struct HidFn {
    pub fault: HidFault,
    pub protocol: u8,
    pub idle: u8,
    pub leds: u8,
    pub feature: [u8; 2],
    /// Reports produced so far by the keyboard / the report-ID device.
    pub kseq: u32,
    pub gseq: u32,
    pub nreports: u32,
    last_k: Option<Vec<u8>>,
    idle_ms: u64,
    since: u64,
}

impl HidFn {
    pub fn new() -> HidFn {
        HidFn { fault: HidFault::None, protocol: 1, idle: 0, leds: 0, feature: [0; 2], kseq: 0, gseq: 0, nreports: 6, last_k: None, idle_ms: 0, since: 0 }
    }

    /// The k-th keyboard report of the model's script: modifier bits k, keycode 4 + k.
    pub fn key_report(k: u32) -> Vec<u8> {
        vec![(k & 0x7F) as u8, 0, 4 + (k as u8 % 60), 0, 0, 0, 0, 0]
    }

    /// The k-th Input report 1 of the report-ID device: buttons, X, Y.
    pub fn pad_report(k: u32) -> Vec<u8> {
        vec![1, k as u8, (k as u8).wrapping_mul(7), (-(k as i8)) as u8]
    }

    fn kbd_report_desc(&self) -> Vec<u8> {
        let mut d = boot_keyboard_report();
        if self.fault == HidFault::NotBootLayout {
            // the LED report one bit short of the five of Appendix B.1
            if let Some(i) = d.windows(2).position(|w| w == [0x95, 0x05] ) {
                if let Some(x) = d.get_mut(i + 1) {
                    *x = 4;
                }
            }
        }
        d
    }

    pub fn body_for(rate: Rate, fault: HidFault) -> Vec<u8> {
        use crate::cdc::{ep_desc, iface_desc, ss_companion};
        let iv = |fs: u8| if rate == Rate::Fs { fs } else { 4 };
        let kl = boot_keyboard_report().len() as u16;
        let kl = if fault == HidFault::WrongDescLength { kl - 1 } else { kl };
        let mut v = iface_desc(0, 0, 1, CLS_HID, 1, 1);
        v.extend(hid_desc(kl));
        v.extend(ep_desc(0x81, 3, 8, iv(10)));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 8));
        }
        v.extend(iface_desc(1, 0, 1, CLS_HID, 0, 0));
        v.extend(hid_desc(id_device_report().len() as u16));
        v.extend(ep_desc(0x82, 3, 8, iv(10)));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 8));
        }
        v
    }
}

impl Default for HidFn {
    fn default() -> Self {
        HidFn::new()
    }
}

impl Function for HidFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (HidFn::body_for(rate, self.fault), 2)
    }
    fn iface_desc(&self, iface: u8, ty: u8, _idx: u8) -> Option<Vec<u8>> {
        match (iface, ty) {
            (0, T_HID_REPORT) => Some(self.kbd_report_desc()),
            (1, T_HID_REPORT) => Some(id_device_report()),
            (0, T_HID) => Some(hid_desc(boot_keyboard_report().len() as u16)),
            (1, T_HID) => Some(hid_desc(id_device_report().len() as u16)),
            _ => None,
        }
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        let iface = s.w_index as u8;
        if s.bm_request_type & 0x1F != 1 || iface > 1 {
            return Ctl::Stall;
        }
        let ty = (s.w_value >> 8) as u8;
        let id = s.w_value as u8;
        match s.b_request {
            hreq::GET_REPORT => match (iface, ty, id) {
                (0, 1, 0) => Ctl::Data(self.last_k.clone().unwrap_or_else(|| vec![0; 8])),
                (0, 2, 0) => Ctl::Data(vec![self.leds]),
                (1, 1, 1) => Ctl::Data(HidFn::pad_report(self.gseq)),
                (1, 3, 2) => {
                    let mut f = vec![2, self.feature[0], self.feature[1]];
                    if self.fault == HidFault::FeatureNotStored {
                        f = vec![2, 0, 0];
                    }
                    Ctl::Data(f)
                }
                (1, 2, 3) => Ctl::Data(vec![3, self.leds]),
                _ => Ctl::Stall,
            },
            hreq::SET_REPORT => match (iface, ty, id) {
                (0, 2, 0) if out.len() == 1 => {
                    self.leds = B(out).u8(0) & 0x1F;
                    Ctl::Data(Vec::new())
                }
                (1, 3, 2) if out.len() == 3 => {
                    self.feature = [B(out).u8(1), B(out).u8(2)];
                    Ctl::Data(Vec::new())
                }
                (1, 2, 3) if out.len() == 2 => {
                    self.leds = B(out).u8(1) & 0xF;
                    Ctl::Data(Vec::new())
                }
                _ => Ctl::Stall,
            },
            hreq::SET_IDLE => {
                self.idle = (s.w_value >> 8) as u8;
                self.idle_ms = u64::from(self.idle) * 4;
                self.since = 0;
                Ctl::Data(Vec::new())
            }
            hreq::GET_IDLE => Ctl::Data(vec![if self.fault == HidFault::GetIdleWrong { self.idle.wrapping_add(1) } else { self.idle }]),
            hreq::SET_PROTOCOL => {
                if iface == 0 && self.fault == HidFault::ProtocolStall {
                    return Ctl::Stall;
                }
                if iface == 1 && self.fault != HidFault::ProtocolOnNonBoot || s.w_value > 1 {
                    return Ctl::Stall;
                }
                if iface == 0 {
                    self.protocol = s.w_value as u8;
                }
                Ctl::Data(Vec::new())
            }
            hreq::GET_PROTOCOL => {
                if iface == 1 {
                    return Ctl::Stall;
                }
                Ctl::Data(vec![if self.fault == HidFault::GetProtocolWrong { self.protocol ^ 1 } else { self.protocol }])
            }
            _ => Ctl::Stall,
        }
    }
    fn int_in(&mut self, ep: u8) -> In {
        match ep & 0xF {
            1 => {
                if self.kseq < self.nreports {
                    let mut r = HidFn::key_report(self.kseq);
                    match self.fault {
                        HidFault::ShortReport => {
                            r.pop();
                        }
                        HidFault::KeyOutOfRange => r.splice(2..3, [0xFF]).for_each(drop),
                        HidFault::ReservedNonZero => r.splice(1..2, [1]).for_each(drop),
                        _ => {}
                    }
                    self.kseq += 1;
                    self.last_k = Some(r.clone());
                    self.since = 0;
                    return In::Data(r);
                }
                if self.fault == HidFault::IdleIgnored
                    && let Some(r) = self.last_k.clone()
                {
                    return In::Data(r);
                }
                if self.idle_ms > 0
                    && self.since >= self.idle_ms
                    && let Some(r) = self.last_k.clone()
                {
                    self.since = 0;
                    return In::Data(r);
                }
                In::Nak
            }
            2 => {
                if self.gseq < self.nreports {
                    let r = HidFn::pad_report(self.gseq);
                    self.gseq += 1;
                    return In::Data(r);
                }
                In::Nak
            }
            _ => In::Stall,
        }
    }
    fn tick(&mut self, ps: Ps) {
        self.since += ps / 1_000_000_000;
    }
    fn reset(&mut self) {
        self.protocol = 1;
        self.idle = 0;
        self.kseq = 0;
        self.gseq = 0;
    }
    fn set_alt(&mut self, _iface: u8, alt: u8) -> bool {
        alt == 0
    }
    fn bulk_out(&mut self, _ep: u8, _sid: u16, _data: &[u8]) -> Out {
        Out::Stall
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host-side driver
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct HidRun {
    /// A device that is not the scripted model: [`hid_generic`].
    pub generic: bool,
    pub seed: u64,
    /// Host defect: 1 SET_IDLE with wLength 1 (HID-7), 2 GET_REPORT with report type 4 (HID-7), 3 SET_PROTOCOL 2 (HID-7).
    pub hfault: u32,
}

async fn get_desc<P: Pipe>(p: &mut P, iface: u8, ty: u8, len: u16) -> R<Vec<u8>> {
    p.control(Setup::new(0x81, 6, u16::from(ty) << 8, u16::from(iface), len), &[]).await
}

/// A session for a HID device that is not the scripted model: read the HID and report descriptors of every interface, SET_IDLE / GET_IDLE and
/// the protocol requests on a boot interface (a device that answers them with a request error is judged by the checker, not by the
/// session), and poll the interrupt endpoint for reports (the checker holds each one to the parsed report descriptor).
pub async fn hid_generic<P: Pipe>(p: &mut P, o: &HidRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let ifs: Vec<(u8, u8, u16, u8)> = hid_ifaces(&cfg)
        .into_iter()
        .filter(|f| f.alt == 0)
        .map(|f| (f.num, f.eps.iter().find(|e| e.is_in() && e.ty() == 3).map_or(1, |e| e.number()), f.extra_of(T_HID).next().map_or(0, |d| B(d).u16(7)), f.sub))
        .collect();
    if ifs.is_empty() {
        return Err("no HID interface".into());
    }
    let mut reports = 0u32;
    let mut nonzero = 0u32;
    for &(num, ep, rl, sub) in &ifs {
        let ifc = u16::from(num);
        let hd = get_desc(p, num, T_HID, 9).await.map_err(|e| format!("GET_DESCRIPTOR(HID): {e:?}"))?;
        if hd.len() != 9 {
            return Err(format!("HID descriptor of {} bytes", hd.len()));
        }
        let _rd = get_desc(p, num, T_HID_REPORT, rl).await.map_err(|e| format!("GET_DESCRIPTOR(Report): {e:?}"))?;
        if sub == 1 {
            let _ = p.control(class_if_out(hreq::SET_PROTOCOL, 0, ifc, 0), &[]).await;
            let _ = p.control(class_if_in(hreq::GET_PROTOCOL, 0, ifc, 1), &[]).await;
            let _ = p.control(class_if_out(hreq::SET_PROTOCOL, 1, ifc, 0), &[]).await;
        }
        let _ = p.control(class_if_out(hreq::SET_IDLE, 0, ifc, 0), &[]).await;
        let _ = p.control(class_if_in(hreq::GET_IDLE, 0, ifc, 1), &[]).await;
        let (mut got, mut polls) = (0u32, 0u32);
        while got < 4 && polls < 400 {
            match p.int_in(ep).await {
                Ok(d) => {
                    got += 1;
                    nonzero += u32::from(d.iter().any(|b| *b != 0));
                }
                Err(XErr::Nak) => {
                    polls += 1;
                    p.wait(1_000_000_000).await;
                }
                Err(e) => return Err(format!("interrupt IN: {e:?}")),
            }
        }
        if got == 0 {
            return Err(format!("interface {num}: no report"));
        }
        reports += got;
    }
    let _ = o;
    Ok(format!("hid generic interfaces={} reports={reports} nonzero={nonzero}", ifs.len()))
}

/// A HID session: read the HID and report descriptors, boot protocol on and off, idle rate, the reports of the keyboard against the
/// model's script, Output / Feature reports through the control pipe, and the reports of the report-ID device.
pub async fn hid_session<P: Pipe>(p: &mut P, o: &HidRun) -> Result<String, String> {
    if o.generic {
        return hid_generic(p, o).await;
    }
    let cfg = Cfg::parse(&p.config());
    let mut rng = Prng::new(o.seed);
    let ifs: Vec<(u8, u8, u16, u8, bool)> = hid_ifaces(&cfg)
        .into_iter()
        .filter(|f| f.alt == 0)
        .map(|f| (f.num, f.eps.iter().find(|e| e.is_in() && e.ty() == 3).map_or(1, |e| e.number()), f.extra_of(T_HID).next().map_or(0, |d| B(d).u16(7)), f.sub, f.sub == 1))
        .collect();
    if ifs.len() < 2 {
        return Err("expected a boot interface and a report-ID interface".into());
    }
    let (mut reports, mut ctl_reports, mut idle_extra) = (0u32, 0u32, 0u32);
    for &(num, ep, rl, sub, boot) in &ifs {
        let ifc = u16::from(num);
        let hd = get_desc(p, num, T_HID, 9).await.map_err(|e| format!("GET_DESCRIPTOR(HID): {e:?}"))?;
        if hd.len() != 9 {
            return Err(format!("HID descriptor of {} bytes", hd.len()));
        }
        let rd = get_desc(p, num, T_HID_REPORT, rl.saturating_add(64)).await.map_err(|e| format!("GET_DESCRIPTOR(Report): {e:?}"))?;
        let parsed = parse_report(&rd);
        if boot {
            // boot protocol: the reports are the fixed boot format, then back to report protocol
            p.control(class_if_out(hreq::SET_PROTOCOL, if o.hfault == 3 { 2 } else { 0 }, ifc, 0), &[]).await.map_err(|e| format!("SET_PROTOCOL: {e:?}"))?;
            let pr = p.control(class_if_in(hreq::GET_PROTOCOL, 0, ifc, 1), &[]).await.map_err(|e| format!("GET_PROTOCOL: {e:?}"))?;
            if B(&pr).u8(0) != 0 && o.hfault != 3 {
                return Err(format!("GET_PROTOCOL returned {pr:02x?} after SET_PROTOCOL(boot)"));
            }
            p.control(class_if_out(hreq::SET_PROTOCOL, 1, ifc, 0), &[]).await.map_err(|e| format!("SET_PROTOCOL: {e:?}"))?;
        } else {
            let r = p.control(class_if_out(hreq::SET_PROTOCOL, 1, ifc, 0), &[]).await;
            if r != Err(XErr::Stall) && sub == 0 {
                return Err(format!("SET_PROTOCOL on a non-boot interface: {r:?}"));
            }
        }
        let idle = if o.hfault == 1 { 0 } else { rng.range(0, 3) as u8 };
        let wl = if o.hfault == 1 { 1 } else { 0 };
        p.control(class_if_out(hreq::SET_IDLE, 0, ifc, wl), if wl == 1 { &[0u8] } else { &[] }).await.map_err(|e| format!("SET_IDLE: {e:?}"))?;
        let _ = idle;
        let g = p.control(class_if_in(hreq::GET_IDLE, 0, ifc, 1), &[]).await.map_err(|e| format!("GET_IDLE: {e:?}"))?;
        if B(&g).u8(0) != 0 {
            return Err(format!("GET_IDLE returned {g:02x?}"));
        }
        // the reports of the script, polled
        let mut got = 0u32;
        let mut idle_polls = 0;
        while got < 6 && idle_polls < 40 {
            match p.int_in(ep).await {
                Ok(d) => {
                    let want = if boot { HidFn::key_report(got) } else { HidFn::pad_report(got) };
                    if d != want {
                        return Err(format!("interface {num} report {got}: {d:02x?}, expected {want:02x?}"));
                    }
                    got += 1;
                }
                Err(XErr::Nak) => {
                    idle_polls += 1;
                    p.wait(1_000_000_000).await;
                }
                Err(e) => return Err(format!("interrupt IN: {e:?}")),
            }
        }
        if got < 6 {
            return Err(format!("interface {num}: only {got} reports"));
        }
        reports += got;
        if boot {
            // the script is over and the idle rate is indefinite: nothing more to report; then a finite idle rate repeats the last report
            let more = p.int_in(ep).await;
            if more.is_ok() && o.hfault == 0 {
                idle_extra += 1;
            }
            let dur = rng.range(1, 3) as u8;
            p.control(class_if_out(hreq::SET_IDLE, u16::from(dur) << 8, ifc, 0), &[]).await.map_err(|e| format!("SET_IDLE: {e:?}"))?;
            p.wait(u64::from(dur) * 4_000_000_000 + 8_000_000_000).await;
            match p.int_in(ep).await {
                Ok(d) if d == HidFn::key_report(5) => {}
                other => return Err(format!("no repeated report after the idle duration: {other:?}")),
            }
            p.control(class_if_out(hreq::SET_IDLE, 0, ifc, 0), &[]).await.map_err(|e| format!("SET_IDLE: {e:?}"))?;
        }
        // control pipe reports
        if boot {
            let leds = (rng.below(32)) as u8;
            p.control(class_if_out(hreq::SET_REPORT, 0x0200, ifc, 1), &[leds]).await.map_err(|e| format!("SET_REPORT(Output): {e:?}"))?;
            let r = p.control(class_if_in(hreq::GET_REPORT, 0x0200, ifc, 1), &[]).await.map_err(|e| format!("GET_REPORT(Output): {e:?}"))?;
            if r != vec![leds] {
                return Err(format!("Output report read back {r:02x?}, wrote {leds:#x}"));
            }
            let r = p.control(class_if_in(hreq::GET_REPORT, if o.hfault == 2 { 0x0400 } else { 0x0100 }, ifc, 8), &[]).await;
            if o.hfault != 2 {
                r.map_err(|e| format!("GET_REPORT(Input): {e:?}"))?;
            }
        } else {
            let f = [2u8, rng.below(256) as u8, rng.below(256) as u8];
            p.control(class_if_out(hreq::SET_REPORT, 0x0302, ifc, 3), &f).await.map_err(|e| format!("SET_REPORT(Feature): {e:?}"))?;
            let r = p.control(class_if_in(hreq::GET_REPORT, 0x0302, ifc, 3), &[]).await.map_err(|e| format!("GET_REPORT(Feature): {e:?}"))?;
            if r != f {
                return Err(format!("Feature report read back {r:02x?}, wrote {f:02x?}"));
            }
            let l = [3u8, (rng.below(16)) as u8];
            p.control(class_if_out(hreq::SET_REPORT, 0x0203, ifc, 2), &l).await.map_err(|e| format!("SET_REPORT(Output): {e:?}"))?;
            p.control(class_if_in(hreq::GET_REPORT, 0x0101, ifc, 4), &[]).await.map_err(|e| format!("GET_REPORT(Input): {e:?}"))?;
        }
        ctl_reports += 3;
        let _ = parsed;
    }
    Ok(format!("hid reports={reports} ctl_reports={ctl_reports} interfaces={} idle_extra={idle_extra}", ifs.len()))
}
