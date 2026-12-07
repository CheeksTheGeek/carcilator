// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Extended Metadata Packets (HDMI 2.1 section 8.8, Tables 8-17 to 8-19) and their transport rules (section 10.10): the data set / EMP fragmenting, the sink's
//! reassembly with the EM timeout (10.10.1.3), the FAPA (10.10.1.1) and the transport checker of [`EmpRule`].

use super::rules::EmpRule;
use super::vrr::Vtem;
use crate::hf_vsdb::HfVsdb;
use crate::mutation::{enabled, lim};
use crate::packet::Packet;
use crate::rev::Rev;
use crate::{Ps, Violation};
use std::collections::BTreeMap;

/// HB0 of an Extended Metadata Packet (Table 8-17: 0111 1111).
pub const EMP_TYPE: u8 = 0x7F;
/// Data bytes in the first EMP (PB7..PB27) and in every further EMP (PB0..PB27).
pub const FIRST_BYTES: usize = 21;
pub const NEXT_BYTES: usize = 28;
/// The EM timeout of the sink: 10 sequential MTWs without the data set (10.10.1.3).
pub const TIMEOUT_MTWS: u32 = 10;

/// An EM Data Set (Table 8-18): the first EMP's PB0..PB6 fields and the data bytes MD0..MD(Data_Set_Length-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSet {
    pub new: bool,
    pub end: bool,
    pub ds_type: u8,
    pub afr: bool,
    pub vfr: bool,
    pub sync: bool,
    pub org: u8,
    pub tag: u16,
    /// Data_Set_Length as sent (normally `data.len()`).
    pub length: u16,
    pub data: Vec<u8>,
}

impl DataSet {
    pub fn new(org: u8, tag: u16, ds_type: u8, data: &[u8]) -> DataSet {
        DataSet { new: true, end: ds_type == 2, ds_type, afr: false, vfr: false, sync: false, org, tag, length: data.len() as u16, data: data.to_vec() }
    }

    /// The EM Data Set ID of 10.10.1.2: Organization_ID, Data_Set_Tag and, for a vendor set, the OUI.
    pub fn id(&self) -> (u8, u16, [u8; 3]) {
        let oui = if self.org == 0 && self.data.len() >= 3 { [self.data[0], self.data[1], self.data[2]] } else { [0; 3] };
        (self.org, self.tag, oui)
    }

    /// Number of EMPs a data set of `length` bytes needs.
    pub fn emps(length: usize) -> usize {
        1 + length.saturating_sub(FIRST_BYTES).div_ceil(NEXT_BYTES)
    }

    /// The EMPs of the data set (Sequence_Index counts modulo 256, 8.8).
    pub fn to_packets(&self) -> Vec<Packet> {
        let n = Self::emps(self.data.len());
        let mut v = Vec::new();
        let mut off = 0usize;
        for i in 0..n {
            let mut body = [0u8; 28];
            let take;
            if i == 0 {
                body[0] = u8::from(self.new) << 7 | u8::from(self.end) << 6 | (self.ds_type & 3) << 4 | u8::from(self.afr) << 3 | u8::from(self.vfr) << 2 | u8::from(self.sync) << 1;
                body[2] = self.org;
                body[3] = (self.tag >> 8) as u8;
                body[4] = self.tag as u8;
                body[5] = (self.length >> 8) as u8;
                body[6] = self.length as u8;
                take = self.data.len().min(FIRST_BYTES);
                body[7..7 + take].copy_from_slice(&self.data[..take]);
            } else {
                take = (self.data.len() - off).min(NEXT_BYTES);
                body[..take].copy_from_slice(&self.data[off..off + take]);
            }
            off += take;
            let hb = [EMP_TYPE, u8::from(i == 0) << 7 | u8::from(i == n - 1) << 6, (i % 256) as u8];
            v.push(Packet::from_body(hb, &body));
        }
        v
    }
}

/// `(first, last, sequence index)` of an EMP header.
pub fn header(p: &Packet) -> (bool, bool, u8) {
    (p.hb[1] & 0x80 != 0, p.hb[1] & 0x40 != 0, p.hb[2])
}

/// Where in the video frame an EMP is sent (from the caller's timing generator).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    /// A horizontal blanking period inside the vertical active region (not the vertical blanking).
    pub in_active: bool,
    /// Lines from the packet's line to the start of the next active region (vertical blanking only).
    pub lines_to_next_active: u32,
}

/// FAPA_End (10.10.1.1): FVA_Factor x FLOOR(Vblank / 2), Vblank of the base video timing.
pub fn fapa_end(vblank_base: u32, fva_factor: u32) -> u32 {
    fva_factor * (vblank_base / 2)
}

/// Does the FAPA of the sink (HF-VSDB FAPA_start_location) include the position?
pub fn in_fapa(start_location: bool, pos: Pos, vblank_base: u32, fva_factor: u32) -> bool {
    if pos.in_active {
        return start_location;
    }
    pos.lines_to_next_active as i64 >= lim("V21.fapa_end.min", fapa_end(vblank_base, fva_factor) as i64)
}

#[derive(Clone, Debug, Default)]
struct Rec {
    ds_type: u8,
    prev: Option<Vec<u8>>,
    ended: bool,
    last_mtw: Option<u32>,
    sent_mtw: Option<u32>,
    period_flagged: bool,
}

#[derive(Clone, Debug)]
struct Open {
    ds: DataSet,
    id_known: (u8, u16),
    expected_seq: u8,
    got: usize,
    payload: Vec<u8>,
    mtw: u32,
}

/// What the MTW that just ended carried for the Video Timing data set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VtemSeen {
    /// No Video Timing EMP: neither FVA nor VRR is enabled (10.10.2.4).
    Absent,
    /// A minimum length (or non-payload) data set.
    Disabled,
    Vtem(Vtem),
}

/// The EMP transport checker.
#[derive(Clone, Debug)]
pub struct EmpChecker {
    pub violations: Vec<Violation<EmpRule>>,
    rev: Rev,
    caps: HfVsdb,
    /// Data sets other than the Video Timing one the sink supports: (Organization_ID, Data_Set_Tag).
    pub supported: Vec<(u8, u16)>,
    /// OUIs of the vendor specific data sets the sink supports.
    pub vendor_ouis: Vec<[u8; 3]>,
    vblank_base: u32,
    fva_factor: u32,
    recs: BTreeMap<(u8, u16, [u8; 3]), Rec>,
    open: Option<Open>,
    mtw: u32,
    vtem: VtemSeen,
    t: Ps,
}

impl EmpChecker {
    pub fn new(rev: Rev, caps: &HfVsdb) -> EmpChecker {
        EmpChecker {
            violations: Vec::new(),
            rev,
            caps: caps.clone(),
            supported: Vec::new(),
            vendor_ouis: Vec::new(),
            vblank_base: 45,
            fva_factor: 1,
            recs: BTreeMap::new(),
            open: None,
            mtw: 0,
            vtem: VtemSeen::Absent,
            t: 0,
        }
    }

    pub fn rules(&self) -> Vec<EmpRule> {
        let mut v: Vec<EmpRule> = self.violations.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }

    fn flag(&mut self, rule: EmpRule, msg: String) {
        if self.rev.applies(Rev::V21) && enabled(rule.id()) {
            self.violations.push(Violation { rule, t: self.t, msg });
        }
    }

    /// The FAPA parameters: Vblank (lines) of the base timing and the current FVA_Factor.
    pub fn set_fapa(&mut self, vblank_base: u32, fva_factor: u32) {
        self.vblank_base = vblank_base;
        self.fva_factor = fva_factor;
    }

    /// An EMP candidate at `t` and `pos`.
    pub fn packet(&mut self, t: Ps, pos: Pos, p: &Packet) {
        self.t = t;
        let (first, last, seq) = header(p);
        let body = p.body();
        let mut hdr = Vec::new();
        if p.hb[0] != EMP_TYPE {
            hdr.push(format!("HB0 {:#04x}", p.hb[0]));
        }
        if p.hb[1] & 0x3F != 0 {
            hdr.push(format!("HB1 reserved bits {:#04x}", p.hb[1] & 0x3F));
        }
        if !hdr.is_empty() {
            self.flag(EmpRule::Header, hdr.join(", "));
        }
        if first {
            self.first_packet(t, pos, first, last, seq, &body);
        } else {
            self.next_packet(pos, last, seq, &body);
        }
    }

    fn first_packet(&mut self, _t: Ps, pos: Pos, _first: bool, last: bool, seq: u8, body: &[u8; 28]) {
        if let Some(o) = self.open.take() {
            self.flag(EmpRule::NoInterleave, format!("data set {:?} started before data set {:?} was completed", (body[2], (body[3] as u16) << 8 | body[4] as u16), o.id_known));
        }
        if seq != 0 {
            self.flag(EmpRule::Sequence, format!("first EMP with Sequence_Index {seq}"));
        }
        let ds = DataSet {
            new: body[0] & 0x80 != 0,
            end: body[0] & 0x40 != 0,
            ds_type: body[0] >> 4 & 3,
            afr: body[0] & 8 != 0,
            vfr: body[0] & 4 != 0,
            sync: body[0] & 2 != 0,
            org: body[2],
            tag: (body[3] as u16) << 8 | body[4] as u16,
            length: (body[5] as u16) << 8 | body[6] as u16,
            data: Vec::new(),
        };
        if body[0] & 1 != 0 || body[1] != 0 {
            self.flag(EmpRule::Fields, "reserved bits of PB0 / PB1".into());
        }
        if ds.ds_type == 3 {
            self.flag(EmpRule::Fields, "DS_Type 3".into());
        }
        if ds.org as i64 > lim("V21.emp_org.max", 3) {
            self.flag(EmpRule::Fields, format!("Organization_ID {}", ds.org));
        }
        let take = (ds.length as usize).min(FIRST_BYTES);
        let payload = body[7..7 + take].to_vec();
        if ds.org == 0 && ds.length as i64 >= lim("V21.emp_vendor_len.min", 3) && payload.len() >= 3 && payload[..3] == [0, 0, 0] {
            self.flag(EmpRule::Fields, "vendor specific data set with OUI 0".into());
        }
        if ds.ds_type == 2 && (!ds.end || !ds.new) {
            self.flag(EmpRule::UniqueSet, format!("DS_Type 2 with End={} New={}", ds.end, ds.new));
        }
        let mlds_len = if ds.org == 0 { lim("V21.emp_vendor_len.min", 3) } else { 0 };
        if ds.org == 0 && (ds.length as i64) < mlds_len {
            self.flag(EmpRule::Mlds, format!("vendor specific data set of {} bytes", ds.length));
        } else if ds.length as i64 == mlds_len && (!ds.end || ds.new) && ds.ds_type != 2 {
            self.flag(EmpRule::Mlds, format!("minimum length data set with End={} New={}", ds.end, ds.new));
        }
        // support (10.10.1.2, 10.10.2.1, 10.10.2.4)
        let id3 = (ds.org, ds.tag);
        let oui = if ds.org == 0 && payload.len() >= 3 { [payload[0], payload[1], payload[2]] } else { [0; 3] };
        let supported = if id3 == (1, 1) {
            self.caps.vrrmin != 0 || self.caps.fva
        } else if ds.org == 0 {
            self.vendor_ouis.contains(&oui)
        } else {
            self.supported.contains(&id3)
        };
        if !supported {
            self.flag(EmpRule::Support, format!("data set {id3:?} not indicated by the sink"));
        }
        if id3 == (1, 1) {
            let mut bad = Vec::new();
            if ds.ds_type != 0 {
                bad.push("DS_Type");
            }
            if ds.sync {
                bad.push("Sync");
            }
            if !ds.vfr {
                bad.push("VFR");
            }
            if ds.afr {
                bad.push("AFR");
            }
            if ds.length != 4 && ds.length != 0 {
                bad.push("Data_Set_Length");
            }
            if !bad.is_empty() {
                self.flag(EmpRule::VtemParams, bad.join(", "));
            }
        }
        // FAPA
        if ds.sync && !in_fapa(self.caps.fapa_start_location, pos, self.vblank_base, self.fva_factor) {
            self.flag(EmpRule::Fapa, format!("Sync=1 data set outside the FAPA (lines to next active {}, in active {})", pos.lines_to_next_active, pos.in_active));
        }
        // once per MTW and DS_Type stability
        let key = (ds.org, ds.tag, oui);
        let mtw = self.mtw;
        let rec = self.recs.entry(key).or_default();
        let (twice, changed_type) = (rec.sent_mtw == Some(mtw), rec.last_mtw.is_some() && rec.ds_type != ds.ds_type);
        rec.sent_mtw = Some(mtw);
        if twice {
            self.flag(EmpRule::OncePerMtw, format!("data set {key:?} twice in MTW {mtw}"));
        }
        if changed_type {
            self.flag(EmpRule::DsTypeStable, format!("DS_Type changed for {key:?}"));
        }
        let o = Open { ds: ds.clone(), id_known: (ds.org, ds.tag), expected_seq: 1, got: take, payload, mtw };
                let want_last = o.got >= ds.length as usize;
        if last != want_last {
            self.flag(EmpRule::LastFlag, format!("Last={last} with {} of {} bytes sent", o.got, ds.length));
        }
        if last || want_last {
            self.complete(o);
        } else {
            self.open = Some(o);
        }
    }

    fn next_packet(&mut self, pos: Pos, last: bool, seq: u8, body: &[u8; 28]) {
        let Some(mut o) = self.open.take() else {
            self.flag(EmpRule::Sequence, format!("EMP with Sequence_Index {seq} continues no data set"));
            return;
        };
        if seq != o.expected_seq {
            self.flag(EmpRule::Sequence, format!("Sequence_Index {seq}, expected {}", o.expected_seq));
        }
        if o.ds.sync && !in_fapa(self.caps.fapa_start_location, pos, self.vblank_base, self.fva_factor) {
            self.flag(EmpRule::Fapa, "continuation of a Sync=1 data set outside the FAPA".into());
        }
        o.expected_seq = seq.wrapping_add(1);
        let take = (o.ds.length as usize - o.got.min(o.ds.length as usize)).min(NEXT_BYTES);
        o.payload.extend_from_slice(&body[..take]);
        o.got += take;
        let want_last = o.got >= o.ds.length as usize;
        if last != want_last {
            self.flag(EmpRule::LastFlag, format!("Last={last} with {} of {} bytes sent", o.got, o.ds.length));
        }
        if last || want_last {
            self.complete(o);
        } else {
            self.open = Some(o);
        }
    }

    fn complete(&mut self, o: Open) {
        let ds = &o.ds;
        let mlds_len = if ds.org == 0 { lim("V21.emp_vendor_len.min", 3) } else { 0 };
        let is_mlds = ds.length as i64 == mlds_len;
        let oui = if ds.org == 0 && o.payload.len() >= 3 { [o.payload[0], o.payload[1], o.payload[2]] } else { [0; 3] };
        let key = (ds.org, ds.tag, oui);
        let mtw = self.mtw;
        let (dtype, ended, prev) = {
            let r = self.recs.entry(key).or_default();
            (ds.ds_type, r.ended, r.prev.clone())
        };
        if !is_mlds && ds.ds_type != 2 {
            let identical = prev.as_deref() == Some(&o.payload[..]);
            let bad = match (prev.is_none() || ended, identical, dtype) {
                (true, _, _) => !ds.new,
                (false, false, _) => !ds.new,
                (false, true, 0) => ds.new,
                (false, true, _) => false,
            };
            if bad {
                self.flag(EmpRule::New, format!("New={} (first={}, identical={identical}, DS_Type {dtype})", ds.new, prev.is_none() || ended));
            }
        }
        let r = self.recs.get_mut(&key).unwrap();
        r.ds_type = ds.ds_type;
        r.last_mtw = Some(mtw);
        r.period_flagged = false;
        if is_mlds || ds.end && ds.ds_type != 2 {
            r.ended = true;
            r.prev = None;
        } else if ds.ds_type != 2 {
            r.ended = false;
            r.prev = Some(o.payload.clone());
        }
        if (ds.org, ds.tag) == (1, 1) {
            self.vtem = if is_mlds { VtemSeen::Disabled } else { VtemSeen::Vtem(Vtem::parse(&o.payload)) };
        }
    }

    /// The MTW ends (the next active video region starts): judge whole-MTW transport and the transmission period and report the Video Timing data set seen in it.
    pub fn end_mtw(&mut self, t: Ps) -> VtemSeen {
        self.t = t;
        if let Some(o) = self.open.take() {
            self.flag(EmpRule::WholeMtw, format!("data set {:?} not complete at the end of MTW {}", o.id_known, o.mtw));
        }
        let mtw = self.mtw;
        let mut late = Vec::new();
        for (k, r) in self.recs.iter_mut() {
            if r.ds_type <= 1 && !r.ended && !r.period_flagged {
                let empty = mtw - r.last_mtw.unwrap_or(mtw);
                if empty as i64 >= lim("V21.emp_period.max", 9) {
                    r.period_flagged = true;
                    late.push((*k, empty));
                }
            }
        }
        for (k, e) in late {
            self.flag(EmpRule::Period, format!("data set {k:?} not transmitted for {e} MTWs"));
        }
        self.mtw += 1;
        std::mem::replace(&mut self.vtem, VtemSeen::Absent)
    }
}

/// A sink's EM Data Set store with the EM timeout (10.10.1.3): sets with DS_Type 0 or 1 that are not received for 10 sequential MTWs no longer apply; DS_Type 2 sets apply once.
#[derive(Clone, Debug, Default)]
pub struct EmSink {
    sets: BTreeMap<(u8, u16, [u8; 3]), (DataSet, u32)>,
    mtw: u32,
}

impl EmSink {
    pub fn new() -> EmSink {
        EmSink::default()
    }

    /// A complete data set was received in the current MTW.
    pub fn receive(&mut self, ds: &DataSet) {
        let key = ds.id();
        let is_mlds = ds.length as usize == if ds.org == 0 { 3 } else { 0 };
        if ds.end && ds.ds_type != 2 || is_mlds {
            self.sets.remove(&key);
        } else if ds.ds_type != 2 {
            self.sets.insert(key, (ds.clone(), self.mtw));
        }
    }

    /// The MTW ends.
    pub fn end_mtw(&mut self) {
        self.mtw += 1;
        let m = self.mtw;
        self.sets.retain(|_, (_, last)| m - *last < TIMEOUT_MTWS);
    }

    pub fn applies(&self, org: u8, tag: u16) -> bool {
        self.sets.keys().any(|k| k.0 == org && k.1 == tag)
    }
}
