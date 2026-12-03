// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL.io checker (CXL-IO*): judges a CXL device's configuration space from what the host reads and writes (DVSEC for CXL Devices, DVSEC for Flex Bus Port, Register
//! Locator DVSEC, BAR sizing) and the CXL.io TLPs the device sends (INTx, power management VDMs).

use crate::cfg::*;
use crate::flex::{Dir, bits};
use crate::mutation::th;
use crate::report::Reporter;
use crate::rules::Rule;
use periph::Ps;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum IoEv {
    CfgRd(u16, u32),
    CfgWr(u16, u32, u8),
    /// A Conventional Reset of the device (`true`) or a CXL Reset (`false`) was applied.
    Reset(bool),
    LinkUp,
    /// The physical layer left Detect: it samples the Flex Bus Port Control register.
    DetectExit,
    /// The physical layer advertises these TS1 bits (symbols 12 to 14).
    Detect { adv: u32 },
    /// The negotiation ended: enabled protocols.
    Negotiated { cache: bool, io: bool, mem: bool, vh68: bool },
    /// A CXL.io TLP (FM encoding) seen in a direction.
    Tlp(Dir, Vec<u8>),
    /// The host finished walking the capability list of function 0.
    Enumerated,
    /// Time passes (the timeout of a GPF request is judged on it).
    Tick,
}

#[derive(Debug)]
pub struct IoChecker {
    pub r: Reporter,
    /// The device is not an RCD (DVSEC revisions >= 1 are required).
    pub non_rcd: bool,
    /// The function participates in CXL.cache / CXL.mem (no INTx).
    pub cm_function: bool,
    dvsec: HashMap<u16, u16>,
    hdr: HashMap<u16, (u16, u8, u16)>,
    cap: u16,
    ctrl_seen: u16,
    lock_pending: Option<u16>,
    lock_set: bool,
    lock_conv_reset: bool,
    reset_write_pending: bool,
    reset_t: Ps,
    link_up_t: Option<Ps>,
    class_mem: bool,
    flex_ctrl_written: u16,
    flex_sampled: u16,
    flex_cap: u16,
    negotiated: Option<u16>,
    bar_probe: bool,
    bar_lo: Option<u32>,
    bar_hi: Option<u32>,
    bar_size: Option<u64>,
    entries: Vec<(u8, u32)>,
    pending_low: HashMap<u16, (u8, u32)>,
    ids_seen: Vec<u8>,
    /// GPF: requests (Dn) and responses (Up) seen, the time of the oldest request without a response, and the time of the Phase 1 request.
    gpf_reqs: u8,
    gpf_rsps: u8,
    gpf_pending: Option<Ps>,
    pub gpf_p1_t: Option<Ps>,
    gpf_timed_out: bool,
}

/// The GPF timeout of the runs (defined here: the specification leaves it to the software-configured GPF Phase 1 / 2 Control registers).
pub const GPF_TIMEOUT_PS: Ps = 20_000_000;

impl IoChecker {
    pub fn new() -> IoChecker {
        IoChecker {
            r: Reporter::new(),
            non_rcd: true,
            cm_function: true,
            dvsec: HashMap::new(),
            hdr: HashMap::new(),
            cap: 0,
            ctrl_seen: 0,
            lock_pending: None,
            lock_set: false,
            lock_conv_reset: false,
            reset_write_pending: false,
            reset_t: 0,
            link_up_t: None,
            class_mem: false,
            flex_ctrl_written: 0,
            flex_sampled: 0,
            flex_cap: 0,
            negotiated: None,
            bar_probe: false,
            bar_lo: None,
            bar_hi: None,
            bar_size: None,
            entries: vec![],
            pending_low: HashMap::new(),
            ids_seen: vec![],
            gpf_reqs: 0,
            gpf_rsps: 0,
            gpf_pending: None,
            gpf_p1_t: None,
            gpf_timed_out: false,
        }
    }

    pub fn feed(&mut self, ev: IoEv) {
        match ev {
            IoEv::CfgRd(off, v) => self.rd(off, v),
            IoEv::CfgWr(off, v, be) => self.wr(off, v, be),
            IoEv::Reset(conv) => {
                self.reset_t = self.r.now;
                self.link_up_t = None;
                if conv {
                    self.lock_conv_reset = true;
                    self.lock_set = false;
                    self.flex_ctrl_written = 0;
                }
            }
            IoEv::LinkUp => self.link_up_t = Some(self.r.now),
            IoEv::DetectExit => self.flex_sampled = self.flex_ctrl_written,
            IoEv::Detect { adv } => {
                let c = self.flex_sampled;
                let mut want = 0u32;
                if c & flex::CTL_CACHE != 0 {
                    want |= bits::CACHE;
                }
                if c & flex::CTL_MEM != 0 {
                    want |= bits::MEM;
                }
                if c & flex::CTL_68B_VH != 0 {
                    want |= bits::CXL68;
                }
                if c & flex::CTL_LOPT != 0 {
                    want |= bits::LOPT;
                }
                if c & flex::CTL_PBR != 0 {
                    want |= bits::PBR;
                }
                let mut capm = 0u32;
                if self.flex_cap & flex::CAP_CACHE != 0 {
                    capm |= bits::CACHE;
                }
                if self.flex_cap & flex::CAP_MEM != 0 {
                    capm |= bits::MEM;
                }
                if self.flex_cap & flex::CAP_68B_VH != 0 {
                    capm |= bits::CXL68;
                }
                if self.flex_cap & flex::CAP_LOPT != 0 {
                    capm |= bits::LOPT;
                }
                if self.flex_cap & flex::CAP_PBR != 0 {
                    capm |= bits::PBR;
                }
                let want = want & capm;
                let m = bits::CACHE | bits::MEM | bits::CXL68 | bits::LOPT | bits::PBR;
                self.r.chk(Rule::FlexControlSampled, adv & m == want, || format!("the physical layer advertised {:#x}, the Control register sampled at Detect gives {:#x}", adv & m, want));
            }
            IoEv::Negotiated { cache, io, mem, vh68 } => {
                let mut s = 0u16;
                if cache {
                    s |= flex::ST_CACHE;
                }
                if io {
                    s |= flex::ST_IO;
                }
                if mem {
                    s |= flex::ST_MEM;
                }
                if vh68 {
                    s |= flex::ST_68B_VH;
                }
                self.negotiated = Some(s);
            }
            IoEv::Tlp(d, b) => self.tlp(d, &b),
            IoEv::Tick => {
                if let Some(t) = self.gpf_pending {
                    if self.r.now > t + th("CXL-GP3", 0, GPF_TIMEOUT_PS as i64) as Ps && !self.gpf_timed_out {
                        self.gpf_timed_out = true;
                        self.r.fail(Rule::GpfResponds, || format!("no GPF response within {} ps of the request", GPF_TIMEOUT_PS));
                    }
                }
            }
            IoEv::Enumerated => {
                for id in [DVSEC_ID_DEVICE, DVSEC_ID_FLEXBUS, DVSEC_ID_LOCATOR] {
                    self.r.chk(Rule::Func0Dvsecs, self.dvsec.contains_key(&id), || format!("function 0 does not carry the DVSEC with ID {id}"));
                }
            }
        }
    }

    fn base_of(&self, off: u16) -> Option<(u16, u16)> {
        // (DVSEC id, offset inside it) for the DVSECs found so far
        for (id, b) in &self.dvsec {
            let len = self.hdr.get(b).map(|h| h.2).unwrap_or(0);
            if off >= *b && off < *b + len.max(1) {
                return Some((*id, off - *b));
            }
        }
        None
    }

    fn rd(&mut self, off: u16, v: u32) {
        let o = off & !3;
        if o == 0x08 {
            self.class_mem = v >> 8 == 0x05_02_10;
        }
        if o == 0x10 || o == 0x14 {
            if self.bar_probe {
                if o == 0x10 {
                    self.bar_lo = Some(v);
                } else {
                    self.bar_hi = Some(v);
                }
                if let (Some(l), Some(h)) = (self.bar_lo, self.bar_hi) {
                    let mask = (h as u64) << 32 | (l & !0xF) as u64;
                    self.bar_size = Some((!mask).wrapping_add(1));
                }
            }
            return;
        }
        // DVSEC headers
        if o >= 0x100 {
            if o & 3 == 0 && (v & 0xFFFF) as u16 == DVSEC_CAP_ID {
                self.hdr.entry(o).or_insert((0, 0, 0));
            }
            if let Some(h) = self.hdr.get(&(o - 4)).copied()
                && h.0 == 0
                && h.2 == 0
                && (v & 0xFFFF) as u16 != 0
            {
                self.hdr.insert(o - 4, ((v & 0xFFFF) as u16, ((v >> 16) & 15) as u8, (v >> 20) as u16));
                return;
            }
            if let Some(h) = self.hdr.get(&(o - 8)).copied()
                && h.2 != 0
            {
                let id = (v & 0xFFFF) as u16;
                self.dvsec.insert(id, o - 8);
                self.check_header(id, h);
                self.after_hdr2(id, v);
                return;
            }
        }
        let Some((id, r)) = self.base_of(o) else { return };
        match (id, r) {
            (DVSEC_ID_DEVICE, 0x0C) => {
                let ctrl = v as u16;
                self.ctrl_seen = ctrl;
                self.r.chk(Rule::IoEnableReadsOne, ctrl & dev::CTL_IO_EN != 0, || format!("DVSEC CXL Control reads {ctrl:#06x}: IO_Enable is 0"));
                if let Some(exp) = self.lock_pending.take() {
                    self.r.chk(Rule::ConfigLock, ctrl & dev::CTL_RWL == exp, || format!("DVSEC CXL Control RWL bits changed from {exp:#06x} to {:#06x} while CONFIG_LOCK is set", ctrl & dev::CTL_RWL));
                }
            }
            (DVSEC_ID_DEVICE, 0x10) => {
                let c2 = v as u16;
                let s2 = (v >> 16) as u16;
                self.r.chk(Rule::Control2Strobes, c2 & (dev::C2_WB_INV | dev::C2_RESET) == 0, || format!("DVSEC CXL Control2 reads {c2:#06x}: a strobe bit is set"));
                self.r.chk(Rule::CacheInvalidRead, !(c2 & dev::C2_DISABLE_CACHING == 0 && s2 & dev::S2_CACHE_INVALID != 0), || "Cache Invalid is set while Disable Caching = 0".into());
                if self.reset_write_pending {
                    self.reset_write_pending = false;
                    self.r.chk(Rule::ResetStatusClear, s2 & (dev::S2_RESET_COMPLETE | dev::S2_RESET_ERROR) == 0, || format!("CXL Reset Complete / Error still set ({s2:#06x}) after Initiate CXL Reset was written"));
                }
                if self.cap & dev::CAP_PM_INIT != 0
                    && let Some(t) = self.link_up_t
                {
                    let lim = th("CXL-IO13", 0, 100_000_000_000) as Ps;
                    let now = self.r.now;
                    self.r.chk(Rule::PmInit100ms, s2 & dev::S2_PM_INIT != 0 || now <= t + lim, || format!("PM Initialization Complete not set {} ps after link-up", now - t));
                }
            }
            (DVSEC_ID_DEVICE, 0x14) => {
                let lock = v as u16 & 1;
                if self.lock_set {
                    self.r.chk(Rule::LockReset, lock == 1, || "CONFIG_LOCK cleared without a Conventional Reset".into());
                } else if self.lock_conv_reset {
                    self.r.chk(Rule::LockReset, lock == 0, || "CONFIG_LOCK still set after a Conventional Reset".into());
                    self.lock_conv_reset = false;
                }
            }
            (DVSEC_ID_DEVICE, 0x1C) => {
                if self.cap & dev::CAP_MEM != 0 {
                    let lim = th("CXL-IO12", 0, 1_000_000_000_000) as Ps;
                    let now = self.r.now;
                    self.r.chk(Rule::InfoValid1s, v & dev::R_INFO_VALID != 0 || now <= self.reset_t + lim, || format!("Memory_Info_Valid not set {} ps after reset deassertion", now - self.reset_t));
                }
            }
            (DVSEC_ID_FLEXBUS, 0x0C) => {
                if let Some(n) = self.negotiated {
                    let st = (v >> 16) as u16 & (flex::ST_CACHE | flex::ST_IO | flex::ST_MEM | flex::ST_68B_VH);
                    self.r.chk(Rule::FlexStatusMatches, st == n, || format!("Flex Bus Port Status enables {st:#x}, the negotiation gave {n:#x}"));
                }
            }
            (DVSEC_ID_LOCATOR, r) if r >= 0x0C => self.locator(id, r, v),
            _ => {}
        }
    }

    fn check_header(&mut self, id: u16, h: (u16, u8, u16)) {
        let (vendor, rev, len) = h;
        match id {
            DVSEC_ID_DEVICE => {
                let ok = vendor == CXL_VENDOR_ID && len == dev::LENGTH && (!self.non_rcd || rev >= 1);
                self.r.chk(Rule::DevDvsecHeader, ok, || format!("DVSEC for CXL Devices header: vendor {vendor:#06x}, revision {rev}, length {len:#x}"));
            }
            DVSEC_ID_FLEXBUS => {
                let ok = vendor == CXL_VENDOR_ID && len == flex::LENGTH && (!self.non_rcd || rev >= 1);
                self.r.chk(Rule::FlexDvsecHeader, ok, || format!("DVSEC for Flex Bus Port header: vendor {vendor:#06x}, revision {rev}, length {len:#x}"));
            }
            DVSEC_ID_LOCATOR => {
                self.r.chk(Rule::LocatorHeader, vendor == CXL_VENDOR_ID && rev == 0, || format!("Register Locator header: vendor {vendor:#06x}, revision {rev}"));
            }
            _ => {}
        }
    }

    fn after_hdr2(&mut self, id: u16, v: u32) {
        if id == DVSEC_ID_DEVICE {
            self.cap = (v >> 16) as u16;
            let cap = self.cap;
            self.r.chk(Rule::IoCapable, cap & dev::CAP_IO != 0, || format!("IO_Capable is 0 (capability {cap:#06x})"));
            let hdm = (cap >> dev::CAP_HDM_SHIFT) & 3;
            let mem = cap & dev::CAP_MEM != 0;
            self.r.chk(Rule::HdmCount, if mem { hdm == 1 || hdm == 2 } else { hdm == 0 }, || format!("HDM_Count {hdm} with Mem_Capable {}", mem as u8));
            self.r.chk(Rule::ViralCapable, cap & dev::CAP_VIRAL != 0, || "Viral_Capable is 0".into());
            if cap & dev::CAP_CACHE != 0 && self.non_rcd {
                self.r.chk(Rule::CacheWbInvCapable, cap & dev::CAP_WB_INV != 0, || "Cache Writeback and Invalidate Capable is 0 on a CXL.cache device".into());
            }
            if self.class_mem {
                self.r.chk(Rule::ClassHwInit, cap & dev::CAP_HWINIT != 0, || "Mem_HwInit_Mode is 0 on a function with the CXL memory device class code".into());
            }
        }
        if id == DVSEC_ID_FLEXBUS {
            self.flex_cap = (v >> 16) as u16;
        }
    }

    fn locator(&mut self, _id: u16, r: u16, v: u32) {
        // entries of two dwords from offset 0x0C: Offset Low at 0x0C + 8k, Offset High at 0x10 + 8k
        let k = (r - 0x0C) / 8;
        if (r - 0x0C) % 8 == 0 {
            let bid = ((v >> 8) & 0xFF) as u8;
            let bir = (v & 7) as u8;
            let rsvd = (v >> 3) & 0x1F;
            if bid != RB_EMPTY {
                self.r.chk(Rule::LocatorFields, rsvd == 0 && bir <= 5, || format!("Offset Low {v:#010x}: reserved bits {rsvd:#x}, BIR {bir}"));
                let dup = self.ids_seen.contains(&bid) && !matches!(bid, 0x04 | 0x05 | 0xFF);
                self.r.chk(Rule::LocatorBlockOnce, !dup, || format!("register block identifier {bid:#04x} occurs twice"));
                self.ids_seen.push(bid);
                if let Some(size) = self.bar_size {
                    let off = (v & 0xFFFF_0000) as u64;
                    self.r.chk(Rule::BlockInBar, off + 0x1_0000 <= size, || format!("register block {bid:#04x} at {off:#x} is outside the BAR of {size:#x} bytes"));
                }
            }
            self.entries.push((bid, v));
            self.pending_low.insert(k, (bid, v));
        } else if let Some((bid, _)) = self.pending_low.remove(&k)
            && bid == RB_EMPTY
        {
            self.r.chk(Rule::LocatorEmpty, v == 0, || format!("Offset High {v:#x} of an empty register block entry"));
        }
    }

    fn wr(&mut self, off: u16, v: u32, be: u8) {
        let o = off & !3;
        if o == 0x10 || o == 0x14 {
            self.bar_probe = v == 0xFFFF_FFFF;
            if self.bar_probe {
                self.bar_lo = None;
                self.bar_hi = None;
            }
            return;
        }
        let Some((id, r)) = self.base_of(o) else { return };
        match (id, r) {
            (DVSEC_ID_DEVICE, 0x0C) if be & 3 != 0 => {
                if self.lock_set {
                    self.lock_pending = Some(self.ctrl_seen & dev::CTL_RWL);
                }
            }
            (DVSEC_ID_DEVICE, 0x10) if be & 3 != 0 => {
                if (v as u16) & dev::C2_RESET != 0 {
                    self.reset_write_pending = true;
                }
            }
            (DVSEC_ID_DEVICE, 0x14) if be & 3 != 0 => {
                if v & 1 != 0 {
                    self.lock_set = true;
                    self.lock_conv_reset = false;
                }
            }
            (DVSEC_ID_FLEXBUS, 0x0C) if be & 3 != 0 => self.flex_ctrl_written = v as u16,
            _ => {}
        }
    }

    fn tlp(&mut self, d: Dir, b: &[u8]) {
        if b.len() < 16 {
            return;
        }
        let ty = b[0];
        if (0x30..=0x37).contains(&ty) || (0x70..=0x77).contains(&ty) {
            let code = b[7];
            if d == Dir::Up && self.cm_function {
                self.r.chk(Rule::NoIntx, !(0x20..=0x27).contains(&code), || format!("INTx message {code:#04x} from a function that participates in CXL.cache / CXL.mem"));
            }
            if code == 0x7E {
                let vendor = (b[8] as u16) << 8 | b[9] as u16;
                let vdm_code = b[15];
                let with_data = ty >= 0x70;
                let plen = pcie_flit::typetab::tlp_len_dw([b[0], b[1], b[2], b[3]]) * 4;
                let payload = b.len().saturating_sub(16).min(plen.saturating_sub(16));
                if d == Dir::Up && self.gpf_pending.is_some() && vendor == CXL_VENDOR_ID && b.len() >= 20 && b[16] == 0xFE {
                    self.r.fail(Rule::GpfNoCredit, || "a CREDIT_RTN message answers a GPF request".into());
                }
                if vendor == CXL_VENDOR_ID && vdm_code == 0x68 && b.len() >= 32 && b[16] == 0x06 {
                    self.gpf(d, b);
                }
                if vendor == CXL_VENDOR_ID || vdm_code == 0x68 {
                    self.r.chk(Rule::PmVdmFormat, vendor == CXL_VENDOR_ID && vdm_code == 0x68 && with_data && payload == 16, || format!("PM VDM: vendor {vendor:#06x}, VDM code {vdm_code:#04x}, data {with_data}, payload {payload} bytes"));
                }
            }
        }
    }
}

impl IoChecker {
    /// A GPF PM VDM (Table 3-1): byte 16 PM Logical Opcode, bytes 18 / 19 Parameter, byte 20 GPFType, byte 21 GPF Status.
    fn gpf(&mut self, d: Dir, b: &[u8]) {
        let param = b[18] as u16 | (b[19] as u16) << 8;
        let req = param & 1 != 0;
        let gtype = b[20];
        let phase1 = req && d == Dir::Dn && self.gpf_reqs == 0;
        let reserved_ok = param & !1 == 0 && gtype & 0xFC == 0 && b[22..32].iter().all(|x| *x == 0);
        let type_ok = phase1 || gtype & 3 == 0;
        self.r.chk(Rule::GpfFormat, reserved_ok && type_ok && b[17] & 0x80 == 0, || format!("GPF message {d:?}: Parameter {param:#06x}, GPFType {gtype:#04x}, status {:#04x}", b[21]));
        if req && d == Dir::Dn {
            self.gpf_reqs += 1;
            if self.gpf_reqs == 1 {
                self.gpf_p1_t = Some(self.r.now);
            }
            if self.gpf_reqs == 2 {
                self.r.chk(Rule::GpfBarrier, self.gpf_rsps >= 1, || "the GPF Phase 2 request was sent before the Phase 1 response".into());
            }
            if self.gpf_pending.is_none() {
                self.gpf_pending = Some(self.r.now);
            }
        } else if !req && d == Dir::Up {
            self.gpf_rsps += 1;
            self.gpf_pending = if self.gpf_reqs > self.gpf_rsps { Some(self.r.now) } else { None };
        }
    }
}

impl Default for IoChecker {
    fn default() -> Self {
        Self::new()
    }
}
