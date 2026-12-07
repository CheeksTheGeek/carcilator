// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The prescription of a switch's address and ID routing, written from the register descriptions of PCIe 6.0 7.5.1.3 / 7.7.11 / 7.8.4, the rules of 6.12 and CXL 4.0 8.1.5 and
//! independent of the switch model in `swcfg` / `swacs`: it keeps its own register file ([`RefPort`]) that it builds from the RAW configuration writes it is shown, applies the
//! attribute masks itself, and from that derives, for each event, what the switch must do (`want_*`) together with the rule that governs the decision. The checker
//! (`SwCfgChecker`) compares the switch's action with this; the mutation hooks (`th`, `skip`) sit here, in the decode of the checker, not in the model.
//!
//! Governing rule of a decision (one per event, so that a defect is caught by exactly one rule): downstream memory by non-prefetchable window SW5, by prefetchable window SW7,
//! by an Alternate window SW13, by VGA Enable SW18, unclaimed SW6; I/O claimed SW8, unclaimed SW9, blocked by ISA Enable SW17, forwarded by VGA Enable SW18; configuration by
//! bus number SW4, by the Alternate Bus range SW14; Bus Master Enable SW11 (Alt BME SW15); the routing of Upstream TLPs without an ACS action SW12; an ACS action by the ACS
//! rule that causes it.

use crate::mutation::{skip, th};
use crate::rules::Rule;
use crate::swcfg::{self, CfgRoute, IoClaim, IoRoute, MemHit, MemRoute, ReqKind, Type1, UpDid, UpTlp};

/// ACS Control Register bits (Table 7-118) and Capability Register bits (Table 7-117) of the controls modelled.
pub mod acs {
    pub const SV: u16 = 1;
    pub const TB: u16 = 2;
    pub const RR: u16 = 4;
    pub const CR: u16 = 8;
    pub const UF: u16 = 0x10;
    pub const EG: u16 = 0x20;
    pub const DT: u16 = 0x40;
    /// All the capability bits 0..6 a Switch Downstream Port of this library implements.
    pub const ALL: u16 = 0x7F;
    /// Capability Register bit 7: ACS Enhanced Capability.
    pub const ENH: u16 = 0x80;
    /// Control Register bit 7: ACS I/O Request Blocking Enable; 9:8 ACS DSP Memory Target Access Control; 11:10 ACS USP Memory Target Access Control; 12 ACS Unclaimed Request Redirect Control.
    pub const IOB: u16 = 0x80;
    pub const DSP_MTA: u16 = 0x300;
    pub const USP_MTA: u16 = 0xC00;
    pub const URR: u16 = 0x1000;
    /// Offset of the ACS Extended Capability in the Downstream Port's configuration space; the next capability of a Downstream Port's list is the AER capability at 140h.
    pub const OFF: u16 = 0x100;
    pub const NEXT_DSP: u16 = 0x140;
    /// Egress Control Vector Size field value of the ports of this library (bits).
    pub const ECV_SIZE: u8 = 8;
}

/// A boolean the mutation hook can invert (`+1` / `-1` of the hook value flip it).
fn flip(rule: &str, idx: u32, b: bool) -> bool {
    b != (th(rule, idx, 0) != 0)
}

/// Who changed a register last: reset, a configuration write, or the logging of an ACS Violation. The checker blames the logging rules for a mismatch of a register the
/// logging changed last, and the register-behaviour rule for one a write changed last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Prov {
    #[default]
    Reset,
    Write,
    Log,
}

/// The reference Advanced Error Reporting registers of a Downstream Port (7.8.4, 6.2.3.2, 6.2.4): Uncorrectable Error Status bit 21 RW1CS, Mask bit 21 RWS, Severity bit 21 RWS
/// (all default 0), Correctable Error Status bit 13 RW1CS (default 0) and Mask bit 13 RWS (default 1); the First Error Pointer and the Header Log are read-only (ROS).
#[derive(Clone, Debug)]
pub struct RefAer {
    pub ues: u32,
    pub uem: u32,
    pub sev: u32,
    pub ces: u32,
    pub cem: u32,
    pub fep: u32,
    pub hdr: [u32; 4],
    /// Provenance of UES, UEM, Severity, CES, CEM, FEP / Header Log.
    pub prov: [Prov; 7],
}

impl Default for RefAer {
    fn default() -> RefAer {
        RefAer { ues: 0, uem: 0, sev: 0, ces: 0, cem: 1 << 13, fep: 0, hdr: [0; 4], prov: [Prov::Reset; 7] }
    }
}

impl RefAer {
    fn wr(&mut self, rel: u16, v: u32) {
        let acs = 1u32 << 21;
        match rel {
            4 => {
                self.ues &= !(v & acs);
                self.prov[0] = Prov::Write;
            }
            8 => {
                self.uem = v & acs;
                self.prov[1] = Prov::Write;
            }
            0xC => {
                self.sev = v & acs;
                self.prov[2] = Prov::Write;
            }
            0x10 => {
                self.ces &= !(v & (1 << 13));
                self.prov[3] = Prov::Write;
            }
            0x14 => {
                self.cem = v & (1 << 13);
                self.prov[4] = Prov::Write;
            }
            _ => {}
        }
    }

    /// The value of the AER register at offset `rel` from the capability, and which provenance slot decides the rule of a mismatch (`None`: not judged).
    fn rd(&self, rel: u16) -> Option<(u32, usize)> {
        Some(match rel {
            0 => (0x2002_0001, 6),
            4 => (self.ues, 0),
            8 => (self.uem, 1),
            0xC => (self.sev, 2),
            0x10 => (self.ces, 3),
            0x14 => (self.cem, 4),
            0x18 => (self.fep, 6),
            o @ (0x1C | 0x20 | 0x24 | 0x28) => (self.hdr[(o as usize - 0x1C) / 4], 6),
            _ => return None,
        })
    }

    /// An ACS Violation was declared for a request with this `header`.
    pub fn log(&mut self, posted: bool, header: [u32; 4]) {
        let (acs, anf) = (1u32 << 21, 1u32 << 13);
        let nonfatal = self.sev & acs == 0;
        // the logging decides these registers from now on, even when it leaves them unchanged (a mask that stops it, a pending error)
        self.prov[0] = Prov::Log;
        self.prov[6] = Prov::Log;
        if !posted && nonfatal {
            self.ces |= anf;
            self.prov[3] = Prov::Log;
            if self.cem & anf != 0 {
                return;
            }
        }
        // the First Error Pointer is valid while the status bit it points to is set
        let pending = self.ues >> self.fep & 1 != 0;
        self.ues |= acs;
        if self.uem & acs == 0 && !pending {
            self.fep = 21;
            self.hdr = header;
        }
    }
}

/// The Header Log of a request as the reference derives it from the TLP header format of 2.2 (non-Flit Mode: DW0 Fmt / Type / Length, DW1 Requester ID / Tag / Byte Enables or
/// Message Code, DW2 / DW3 the address, DW3 undefined for a 3 DW header and 0 here).
pub fn ref_header(t: &UpTlp) -> [u32; 4] {
    let (fmt, ty) = match t.kind {
        ReqKind::Mem => ((if t.posted { 2u32 } else { 0 }) | t.wide as u32, 0u32),
        ReqKind::Io => ((if t.hdr.write { 2 } else { 0 }) as u32, 2),
        ReqKind::Msg => (1, 0x10),
    };
    let length = if t.kind == ReqKind::Msg { 0 } else { (t.hdr.len as u32) & 0x3FF };
    let be = match t.kind {
        ReqKind::Msg => t.hdr.fbe as u32,
        _ if t.hdr.len > 1 => 0xF0 | (t.hdr.fbe as u32 & 0xF),
        _ => t.hdr.fbe as u32 & 0xF,
    };
    let dw0 = fmt << 29 | ty << 24 | length;
    let dw1 = (t.rid as u32) << 16 | (t.hdr.tag as u32) << 8 | be;
    match (t.kind, t.wide) {
        (ReqKind::Msg, _) => [dw0, dw1, 0, 0],
        (_, true) => [dw0, dw1, (t.addr >> 32) as u32, (t.addr as u32) & !3],
        _ => [dw0, dw1, (t.addr as u32) & !3, 0],
    }
}

/// A Type 1 port as the checker sees it: the registers a configuration write left (applied with the masks of the specification, here), not the model's state.
#[derive(Clone, Debug, Default)]
pub struct RefPort {
    pub number: u8,
    pub has_bar: bool,
    pub io_impl: bool,
    pub io32: bool,
    pub pf_impl: bool,
    /// ACS Capability Register: bits 0..7 and the Egress Control Vector Size in 15:8 (0: no ACS capability).
    pub acs_cap: u16,
    pub cmd: u16,
    pub bar0: u32,
    pub pri: u8,
    pub sec: u8,
    pub sub: u8,
    pub io_base: u8,
    pub io_limit: u8,
    pub io_base_up: u16,
    pub io_limit_up: u16,
    pub mem_base: u16,
    pub mem_limit: u16,
    pub pf_base: u16,
    pub pf_limit: u16,
    pub pf_base_up: u32,
    pub pf_limit_up: u32,
    pub sta: bool,
    pub acs_ctl: u16,
    pub ecv: u32,
    /// The DSP / USP Memory Target Access Control fields exist (7.7.11.3).
    pub mta_dsp: bool,
    pub mta_usp: bool,
    /// A write put the reserved encoding 11b into a Memory Target Access Control field: the register and the decisions that depend on it are not judged until a write removes it.
    pub ctl_rsvd: bool,
    /// The port has an AER capability (a Downstream Port).
    pub has_aer: bool,
    pub aer: RefAer,
    pub bridge_ctl: u16,
    pub ext_ctl: u16,
    pub alt_bus_base: u8,
    pub alt_bus_limit: u8,
    pub alt_mem_base: u16,
    pub alt_mem_limit: u16,
    pub alt_pf_base: u16,
    pub alt_pf_limit: u16,
    pub alt_pf_base_up: u32,
    pub alt_pf_limit_up: u32,
}

impl RefPort {
    /// A Downstream Switch Port with every window register and every modelled ACS control implemented, and an AER capability.
    pub fn dsp(number: u8) -> RefPort {
        RefPort { number, io_impl: true, io32: true, pf_impl: true, acs_cap: acs::ALL | (acs::ECV_SIZE as u16) << 8, has_aer: true, ..Default::default() }
    }

    /// The Upstream Switch Port: window registers, no ACS capability (a single-function device must not implement one, 6.12.1.3), BAR 0 of the component registers.
    pub fn usp() -> RefPort {
        RefPort { io_impl: true, io32: true, pf_impl: true, has_bar: true, ..Default::default() }
    }

    /// The same port with the ACS Enhanced Capability (`dsp` / `usp`: the Memory Target Access Control fields exist).
    pub fn enhanced(mut self, dsp: bool, usp: bool) -> RefPort {
        self.acs_cap |= acs::ENH;
        self.mta_dsp = dsp;
        self.mta_usp = usp;
        self
    }

    /// The registers a model `Type1` holds (an event that hands over decoded state, `SwCfgEv::Program`).
    pub fn from_type1(t: &Type1, number: u8) -> RefPort {
        RefPort {
            number,
            has_bar: t.has_bar,
            io_impl: t.io_impl,
            io32: t.io32,
            pf_impl: t.pf_impl,
            cmd: t.cmd,
            bar0: t.bar0,
            pri: t.pri,
            sec: t.sec,
            sub: t.sub,
            io_base: t.io_base,
            io_limit: t.io_limit,
            io_base_up: t.io_base_up,
            io_limit_up: t.io_limit_up,
            mem_base: t.mem_base,
            mem_limit: t.mem_limit,
            pf_base: t.pf_base,
            pf_limit: t.pf_limit,
            pf_base_up: t.pf_base_up,
            pf_limit_up: t.pf_limit_up,
            bridge_ctl: t.bridge_ctl,
            ext_ctl: t.ext_ctl,
            alt_bus_base: t.alt_bus_base,
            alt_bus_limit: t.alt_bus_limit,
            alt_mem_base: t.alt_mem_base,
            alt_mem_limit: t.alt_mem_limit,
            alt_pf_base: t.alt_pf_base,
            alt_pf_limit: t.alt_pf_limit,
            alt_pf_base_up: t.alt_pf_base_up,
            alt_pf_limit_up: t.alt_pf_limit_up,
            ..Default::default()
        }
    }

    pub fn mse(&self) -> bool {
        self.cmd & 2 != 0
    }

    pub fn iose(&self) -> bool {
        self.cmd & 1 != 0
    }

    pub fn bme(&self) -> bool {
        self.cmd & 4 != 0
    }

    fn alt_en(&self) -> bool {
        self.ext_ctl & 4 != 0
    }

    fn alt_bme(&self) -> bool {
        self.ext_ctl & 8 != 0
    }

    /// 8.1.5.2, 8.1.5.4: the requester's bus number is inside the Alternate Bus range and the alternate decoders are enabled.
    pub fn alt_bus_hit(&self, bus: u8) -> bool {
        self.alt_en() && bus >= self.alt_bus_base && bus as i64 <= th("CXL-SW14", 1, self.alt_bus_limit as i64)
    }

    fn isa(&self) -> bool {
        self.bridge_ctl & 4 != 0
    }

    fn vga(&self) -> bool {
        self.bridge_ctl & 8 != 0
    }

    fn vga16(&self) -> bool {
        self.bridge_ctl & 16 != 0
    }

    /// A write of a register DWORD (7.5.1.3 attribute columns; the I/O Base / Limit low nibble, the Memory / Prefetchable low nibbles and the unimplemented registers are read-only).
    pub fn wr(&mut self, off: u16, v: u32) {
        match off {
            0x04 => self.cmd = (v as u16) & th("CXL-SW10", 2, 7) as u16,
            0x10 if self.has_bar => self.bar0 = v & !0xFFFF,
            0x18 => {
                self.pri = v as u8;
                self.sec = (v >> 8) as u8;
                self.sub = (v >> 16) as u8;
            }
            0x1C => {
                if self.io_impl {
                    self.io_base = v as u8 & th("CXL-SW10", 0, 0xF0) as u8;
                    self.io_limit = (v >> 8) as u8 & 0xF0;
                }
                // Secondary Status bit 11 (Signaled Target Abort) is RW1C
                if v >> 27 & 1 != 0 {
                    self.sta = false;
                }
            }
            0x20 => {
                self.mem_base = v as u16 & 0xFFF0;
                self.mem_limit = (v >> 16) as u16 & 0xFFF0;
            }
            0x24 if self.pf_impl => {
                self.pf_base = v as u16 & th("CXL-SW10", 1, 0xFFF0) as u16;
                self.pf_limit = (v >> 16) as u16 & 0xFFF0;
            }
            0x28 if self.pf_impl => self.pf_base_up = v,
            0x2C if self.pf_impl => self.pf_limit_up = v,
            0x30 if self.io_impl && self.io32 => {
                self.io_base_up = v as u16;
                self.io_limit_up = (v >> 16) as u16;
            }
            // Bridge Control (7.5.1.3.13): Parity Error Response Enable, SERR# Enable, ISA Enable, VGA Enable, VGA 16-bit Decode are RW; the others read 0
            0x3C => self.bridge_ctl = (v >> 16) as u16 & th("CXL-SW10", 5, 0x1F) as u16,
            // CXL Extensions DVSEC for Ports (8.1.5): Port Control Extensions RW bits, Alternate Bus Base / Limit, Alternate Memory / Prefetchable Base / Limit (the low nibbles RsvdP)
            o if o == swcfg::DVSEC_OFF + 0xC => {
                self.ext_ctl = v as u16 & th("CXL-SW16", 0, 0x400F) as u16;
                self.alt_bus_base = (v >> 16) as u8;
                self.alt_bus_limit = (v >> 24) as u8;
            }
            o if o == swcfg::DVSEC_OFF + 0x10 => {
                self.alt_mem_base = v as u16 & th("CXL-SW16", 1, 0xFFF0) as u16;
                self.alt_mem_limit = (v >> 16) as u16 & 0xFFF0;
            }
            o if o == swcfg::DVSEC_OFF + 0x14 => {
                self.alt_pf_base = v as u16 & 0xFFF0;
                self.alt_pf_limit = (v >> 16) as u16 & 0xFFF0;
            }
            o if o == swcfg::DVSEC_OFF + 0x18 => self.alt_pf_base_up = v,
            o if o == swcfg::DVSEC_OFF + 0x1C => self.alt_pf_limit_up = v,
            o if o == acs::OFF + 4 && self.acs_cap != 0 => {
                let w = (v >> 16) as u16;
                self.acs_ctl = w & self.ctl_mask();
                self.ctl_rsvd = (self.mta_dsp && w & acs::DSP_MTA == acs::DSP_MTA) || (self.mta_usp && w & acs::USP_MTA == acs::USP_MTA);
                self.ctl_rsvd &= self.acs_cap & acs::ENH != 0;
            }
            o if o == acs::OFF + 8 && self.acs_cap & acs::EG != 0 => self.ecv = v & self.ecv_mask() & !self.own_bit(),
            o if self.has_aer && (swcfg::AER_OFF..swcfg::DVSEC_OFF).contains(&o) => self.aer.wr(o - swcfg::AER_OFF, v),
            _ => {}
        }
    }

    /// The Control bits that are read-write (7.7.11.3): the implemented ones of 0..6 and, with the Enhanced Capability, I/O Request Blocking, Unclaimed Request Redirect and
    /// the Memory Target Access fields that exist.
    fn ctl_mask(&self) -> u16 {
        let mut m = th("CXL-AC8", 0, (self.acs_cap & acs::ALL) as i64) as u16;
        if self.acs_cap & acs::ENH != 0 {
            m |= th("CXL-AC8", 2, (acs::IOB | acs::URR) as i64) as u16;
            if self.mta_dsp {
                m |= acs::DSP_MTA;
            }
            if self.mta_usp {
                m |= acs::USP_MTA;
            }
        }
        m
    }

    fn ecv_size(&self) -> u32 {
        match th("CXL-AC8", 1, (self.acs_cap >> 8) as i64) as u32 {
            0 => 256,
            n => n,
        }
    }

    fn ecv_mask(&self) -> u32 {
        let n = self.ecv_size();
        if n >= 32 { u32::MAX } else { (1u32 << n) - 1 }
    }

    fn own_bit(&self) -> u32 {
        if (self.number as u32) < 32 { 1 << self.number } else { 0 }
    }

    /// The value a read of the DWORD at `off` returns, for the registers the reference models (`None`: not modelled here).
    pub fn rd(&self, off: u16) -> Option<u32> {
        Some(match off {
            0x04 => self.cmd as u32,
            0x18 => self.pri as u32 | (self.sec as u32) << 8 | (self.sub as u32) << 16,
            0x1C => {
                let nib = th("CXL-SW10", 3, self.io32 as i64) as u32;
                let io = if self.io_impl { (self.io_base as u32 | nib) | (self.io_limit as u32 | nib) << 8 } else { 0 };
                io | (self.sta as u32) << 27
            }
            0x20 => self.mem_base as u32 | (self.mem_limit as u32) << 16,
            0x24 => {
                if self.pf_impl { (self.pf_base as u32 | th("CXL-SW10", 4, 1) as u32) | (self.pf_limit as u32 | 1) << 16 } else { 0 }
            }
            0x28 if self.pf_impl => self.pf_base_up,
            0x2C if self.pf_impl => self.pf_limit_up,
            0x30 => {
                if self.io_impl && self.io32 { self.io_base_up as u32 | (self.io_limit_up as u32) << 16 } else { 0 }
            }
            0x3C => (self.bridge_ctl as u32) << 16,
            o if o == swcfg::DVSEC_OFF => 0x0001_0023,
            o if o == swcfg::DVSEC_OFF + 4 => 0x1E98 | 0x028 << 20,
            o if o == swcfg::DVSEC_OFF + 8 => 3,
            o if o == swcfg::DVSEC_OFF + 0xC => self.ext_ctl as u32 | (self.alt_bus_base as u32) << 16 | (self.alt_bus_limit as u32) << 24,
            o if o == swcfg::DVSEC_OFF + 0x10 => self.alt_mem_base as u32 | (self.alt_mem_limit as u32) << 16,
            o if o == swcfg::DVSEC_OFF + 0x14 => self.alt_pf_base as u32 | (self.alt_pf_limit as u32) << 16,
            o if o == swcfg::DVSEC_OFF + 0x18 => self.alt_pf_base_up,
            o if o == swcfg::DVSEC_OFF + 0x1C => self.alt_pf_limit_up,
            // the first extended capability: the ACS capability of a Downstream Port (next: AER), or the Null Extended Capability of a single-function Upstream Port (next: the DVSEC)
            o if o == acs::OFF => {
                if self.acs_cap != 0 {
                    0x0001_000D | (if self.has_aer { acs::NEXT_DSP } else { swcfg::DVSEC_OFF } as u32) << 20
                } else {
                    (swcfg::DVSEC_OFF as u32) << 20
                }
            }
            o if o == acs::OFF + 4 && self.acs_cap != 0 => {
                if self.ctl_rsvd {
                    return None;
                }
                (self.acs_cap & (acs::ALL | acs::ENH | 0xFF00)) as u32 | (self.acs_ctl as u32) << 16
            }
            o if o == acs::OFF + 8 && self.acs_cap & acs::EG != 0 => self.ecv,
            o if self.has_aer && (swcfg::AER_OFF..swcfg::DVSEC_OFF).contains(&o) => return self.aer.rd(o - swcfg::AER_OFF).map(|x| x.0),
            _ => return None,
        })
    }

    /// The provenance slot of an AER register read at `off` (the checker maps it to a rule).
    pub fn aer_prov(&self, off: u16) -> Option<Prov> {
        if !self.has_aer || !(swcfg::AER_OFF..swcfg::DVSEC_OFF).contains(&off) {
            return None;
        }
        self.aer.rd(off - swcfg::AER_OFF).map(|x| self.aer.prov[x.1])
    }

    /// The non-prefetchable memory window: Address[31:20] from the registers, Address[19:0] of the base 0 and of the limit F FFFFh (7.5.1.3.8); empty when limit < base.
    pub fn np(&self) -> Option<(u64, u64)> {
        let (b, l) = ((self.mem_base as u64) << 16, ((self.mem_limit as u64) << 16) | 0xF_FFFF);
        let (b, l) = (th("CXL-SW5", 2, b as i64) as u64, th("CXL-SW5", 0, l as i64) as u64);
        (b <= l).then_some((b, l))
    }

    /// The prefetchable window: 64-bit base and limit from the upper 32 bits registers and Address[31:20] (7.5.1.3.9, 7.5.1.3.10).
    pub fn pf(&self) -> Option<(u64, u64)> {
        if !self.pf_impl {
            return None;
        }
        let b = (self.pf_base_up as u64) << 32 | (self.pf_base as u64) << 16;
        let l = (self.pf_limit_up as u64) << 32 | (self.pf_limit as u64) << 16 | 0xF_FFFF;
        let (b, l) = (th("CXL-SW7", 2, b as i64) as u64, th("CXL-SW7", 0, l as i64) as u64);
        (b <= l).then_some((b, l))
    }

    /// The Alternate Memory and Alternate Prefetchable windows (8.1.5.5 to 8.1.5.10, functionally equivalent to the PCIe windows).
    pub fn alt(&self) -> [Option<(u64, u64)>; 2] {
        let n = ((self.alt_mem_base as u64) << 16, ((self.alt_mem_limit as u64) << 16) | 0xF_FFFF);
        let p = ((self.alt_pf_base_up as u64) << 32 | (self.alt_pf_base as u64) << 16, (self.alt_pf_limit_up as u64) << 32 | (self.alt_pf_limit as u64) << 16 | 0xF_FFFF);
        let f = |(b, l): (u64, u64)| {
            let (b, l) = (th("CXL-SW13", 2, b as i64) as u64, th("CXL-SW13", 0, l as i64) as u64);
            (b <= l).then_some((b, l))
        };
        [f(n), f(p)]
    }

    /// An Alternate window contains the address, whatever the enables say (for the attribution of a miss to the rule of the alternate decoders).
    fn alt_would(&self, a: u64) -> bool {
        let programmed = self.alt_mem_base | self.alt_mem_limit | self.alt_pf_base | self.alt_pf_limit != 0 || self.alt_pf_base_up | self.alt_pf_limit_up != 0;
        programmed && self.alt().iter().any(|w| w.is_some_and(|(b, l)| a >= b && a <= l))
    }

    /// The I/O window: Address[15:12] from the registers, Address[11:0] of the base 0 and of the limit FFFh; Address[31:16] from the upper registers under 32-bit I/O addressing, 0 under 16-bit (7.5.1.3.6, 7.5.1.3.11).
    pub fn io(&self) -> Option<(u64, u64)> {
        if !self.io_impl {
            return None;
        }
        let (ub, ul) = if self.io32 { (self.io_base_up as u64, self.io_limit_up as u64) } else { (0, 0) };
        let b = ub << 16 | (self.io_base as u64) << 8;
        let l = ul << 16 | (self.io_limit as u64) << 8 | 0xFFF;
        let (b, l) = (th("CXL-SW8", 2, b as i64) as u64, th("CXL-SW8", 0, l as i64) as u64);
        (b <= l).then_some((b, l))
    }

    /// How the port claims a memory address from its primary side (`Some(false)`-style kinds in [`MemHit`]): the windows with Memory Space Enable, then the Alternate windows
    /// (Alt Memory and ID Space Enable, no Memory Space Enable), then VGA (VGA Enable and Memory Space Enable).
    pub fn hit(&self, a: u64) -> Option<MemHit> {
        self.hit_f(a, false)
    }

    /// [`RefPort::hit`] with the Memory Space Enable gate of the normal windows deleted when `no_mse` (a mutation hook of the caller).
    fn hit_f(&self, a: u64, no_mse: bool) -> Option<MemHit> {
        if self.mse() || no_mse {
            if self.np().is_some_and(|(b, l)| a >= b && a <= l) {
                return Some(MemHit::Np);
            }
            if self.pf().is_some_and(|(b, l)| a >= b && a <= l) {
                return Some(MemHit::Pf);
            }
        }
        if (self.alt_en() || skip("CXL-SW13", 4)) && self.alt().iter().any(|w| w.is_some_and(|(b, l)| a >= b && a <= l)) {
            return Some(MemHit::Alt);
        }
        let (lo, hi) = (th("CXL-SW18", 0, 0xA_0000) as u64, th("CXL-SW18", 1, 0xB_FFFF) as u64);
        if self.vga() && a >= lo && a <= hi && (self.mse() || skip("CXL-SW18", 2)) {
            return Some(MemHit::Vga);
        }
        None
    }

    /// How the port claims an I/O address from its primary side (7.5.1.3.13): a VGA address with VGA Enable and I/O Space Enable (independent of the window and of ISA Enable;
    /// 16-bit decode: Address[15:10] = 0), the window with I/O Space Enable except the ISA addresses under ISA Enable (the last 768 bytes of each 1 KB of the first 64 KB).
    pub fn io_claim(&self, a: u64) -> IoClaim {
        self.io_claim_f(a, false)
    }

    /// [`RefPort::io_claim`] with the I/O Space Enable gate of the window deleted when `no_iose` (a mutation hook of the caller).
    fn io_claim_f(&self, a: u64, no_iose: bool) -> IoClaim {
        let lo = a & 0x3FF;
        let (v1, v2) = (th("CXL-SW18", 3, 0x3B0) as u64, th("CXL-SW18", 4, 0x3BB) as u64);
        let (v3, v4) = (th("CXL-SW18", 5, 0x3C0) as u64, th("CXL-SW18", 6, 0x3DF) as u64);
        let vga_addr = a < 0x1_0000 && (!self.vga16() || a & th("CXL-SW18", 7, 0xFC00) as u64 == 0) && ((lo >= v1 && lo <= v2) || (lo >= v3 && lo <= v4));
        if self.vga() && vga_addr && (self.iose() || skip("CXL-SW18", 8)) {
            return IoClaim::Vga;
        }
        if !(self.iose() || no_iose) || !self.io().is_some_and(|(b, l)| a >= b && a <= l) {
            return IoClaim::No;
        }
        if self.isa() && a < 0x1_0000 && lo >= th("CXL-SW17", 0, 0x100) as u64 { IoClaim::IsaBlocked } else { IoClaim::Window }
    }

    fn bar_hit(&self, a: u64) -> bool {
        let size = th("CXL-SW5", 1, 0x1_0000) as u64;
        self.mse() && self.has_bar && self.bar0 != 0 && a >= self.bar0 as u64 && a < self.bar0 as u64 + size
    }

    /// The configuration read of the first extended capability header compares everything but the capability version of a Null Extended Capability (7.9.28: any value).
    pub fn rd_mask(&self, off: u16) -> u32 {
        if off == acs::OFF && self.acs_cap == 0 { !0x000F_0000 } else { u32::MAX }
    }

    /// The alternate decoders of the port are enabled (Alt Memory and ID Space Enable).
    pub fn alt_enabled(&self) -> bool {
        self.alt_en()
    }

    /// The Upstream direction of this port decodes `bus` as a requester inside the Alternate Bus range, so Alt BME decides Bus Master Enable (8.1.5.2).
    pub fn alt_gate(&self, rid: u16) -> bool {
        self.alt_bus_hit((rid >> 8) as u8)
    }
}

/// The rule that governs a downstream memory hit of kind `h` (the Upstream Port's own kind only counts when it is an alternate or VGA one).
fn mem_rule(h: MemHit, up: Option<MemHit>) -> Rule {
    let ex = |x: MemHit| matches!(x, MemHit::Alt | MemHit::Vga);
    let h = match up {
        Some(u) if ex(u) && u > h => u,
        _ => h,
    };
    match h {
        MemHit::Np => Rule::SwMemRoute,
        MemHit::Pf => Rule::SwPfRoute,
        MemHit::Alt => Rule::SwAltMem,
        MemHit::Vga => Rule::SwVgaRoute,
    }
}

/// What the switch must do with a memory request arriving on the Upstream Port's link, and the rule that governs the decision. `None`: the specification leaves the
/// handling undefined (a 64-bit format request below 4 GB, 2.2.4.1) and no verdict is given.
pub fn want_mem_down(usp: &RefPort, dsp: &[RefPort], addr: u64, wide: bool) -> Option<(MemRoute, Rule)> {
    if wide && addr <= u32::MAX as u64 && !skip("CXL-SW7", 1) {
        return None;
    }
    if usp.bar_hit(addr) {
        return Some((MemRoute::Usp, Rule::SwMemRoute));
    }
    let uh = usp.hit_f(addr, skip("CXL-SW6", 0));
    if uh.is_none() {
        return Some((MemRoute::Ur, miss_rule(usp, dsp, addr)));
    }
    for (i, d) in dsp.iter().enumerate() {
        if d.bar_hit(addr) {
            return Some((MemRoute::Dsp(i), Rule::SwMemRoute));
        }
    }
    for (i, d) in dsp.iter().enumerate() {
        if let Some(h) = d.hit_f(addr, skip("CXL-SW5", 3)) {
            return Some((MemRoute::Down(i), mem_rule(h, uh)));
        }
    }
    Some((MemRoute::Ur, miss_rule(usp, dsp, addr)))
}

/// The rule of a memory request nobody claims: SW6, or the rule of the alternate decoders / VGA when only their enables (or Memory Space Enable) keep the address from being claimed.
fn miss_rule(usp: &RefPort, dsp: &[RefPort], a: u64) -> Rule {
    if usp.alt_would(a) && dsp.iter().any(|d| d.alt_would(a)) {
        return Rule::SwAltMem;
    }
    if swcfg::vga_mem_addr(a) && usp.vga() && dsp.iter().any(|d| d.vga()) {
        return Rule::SwVgaRoute;
    }
    Rule::SwMemMiss
}

/// What the switch must do with an I/O request arriving on the Upstream Port's link.
pub fn want_io_down(usp: &RefPort, dsp: &[RefPort], addr: u32) -> (IoRoute, Rule) {
    let a = addr as u64;
    let uc = usp.io_claim_f(a, skip("CXL-SW9", 0));
    let miss = || {
        let blocked = uc == IoClaim::IsaBlocked || dsp.iter().any(|d| d.io_claim(a) == IoClaim::IsaBlocked);
        let vga_gated = dsp.iter().chain(std::iter::once(usp)).any(|d| d.vga() && swcfg::vga_io_addr(a, false));
        (IoRoute::Ur, if blocked { Rule::SwIsaRoute } else if vga_gated { Rule::SwVgaRoute } else { Rule::SwIoMiss })
    };
    if !uc.claims() {
        return miss();
    }
    for (i, d) in dsp.iter().enumerate() {
        let dc = d.io_claim_f(a, skip("CXL-SW9", 1));
        if dc.claims() {
            let vga = uc == IoClaim::Vga || dc == IoClaim::Vga;
            // with ISA Enable set on a port of the path the rule of the ISA decode decides which addresses of its window are forwarded
            let isa = (uc == IoClaim::Window && usp.isa()) || (dc == IoClaim::Window && d.isa());
            return (IoRoute::Down(i), if vga { Rule::SwVgaRoute } else if isa { Rule::SwIsaRoute } else { Rule::SwIoRoute });
        }
    }
    miss()
}

/// Where a configuration request goes (7.3.3) and the rule that governs the routing: CXL-SW4, or CXL-SW14 when the Alternate Bus range decides (8.1.5.3: the Upstream Port and
/// the Downstream Port both claim the bus number with their alternate decoders enabled; the request stays a Type 1 request, Figure 9-11).
pub fn want_cfg_rule(usp: &RefPort, dsp: &[RefPort], type1: bool, bus: u8, dev: u8) -> (CfgRoute, Rule) {
    if !type1 {
        return (if bus == usp.pri && dev == 0 { CfgRoute::Usp } else { CfgRoute::Ur }, Rule::SwCfgRoute);
    }
    if bus == usp.sec {
        return (if (dev as usize) < dsp.len() { CfgRoute::DspHdr(dev as usize) } else { CfgRoute::Ur }, Rule::SwCfgRoute);
    }
    for (i, d) in dsp.iter().enumerate() {
        if d.sec != 0 && bus >= d.sec && bus <= d.sub {
            return (CfgRoute::Down(i, bus == d.sec), Rule::SwCfgRoute);
        }
    }
    let in_range = |p: &RefPort, en: bool| (en || skip("CXL-SW14", 2)) && bus >= th("CXL-SW14", 0, p.alt_bus_base as i64) as u8 && bus <= p.alt_bus_limit;
    let usp_ok = in_range(usp, usp.alt_en());
    if usp_ok {
        for (i, d) in dsp.iter().enumerate() {
            if in_range(d, d.alt_en()) {
                return (CfgRoute::Down(i, false), Rule::SwAltBus);
            }
        }
    }
    // not routed: SW14 owns the miss when only the enables keep a programmed alternate range from claiming the bus number
    let programmed = |p: &RefPort| p.alt_bus_base | p.alt_bus_limit != 0 && bus >= p.alt_bus_base && bus <= p.alt_bus_limit;
    if programmed(usp) && dsp.iter().any(programmed) {
        return (CfgRoute::Ur, Rule::SwAltBus);
    }
    (CfgRoute::Ur, Rule::SwCfgRoute)
}

pub fn want_cfg(usp: &RefPort, dsp: &[RefPort], type1: bool, bus: u8, dev: u8) -> CfgRoute {
    want_cfg_rule(usp, dsp, type1, bus, dev).0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tgt {
    Usp,
    Dsp(usize),
    DspBar(usize),
    Up,
}

/// The target of a memory request received on the secondary side of a port and the kind of the hit (for the governing rule).
fn target_mem(usp: &RefPort, dsp: &[RefPort], addr: u64) -> (Tgt, Option<MemHit>) {
    if usp.bar_hit(addr) {
        return (Tgt::Usp, None);
    }
    if let Some(j) = dsp.iter().position(|d| d.bar_hit(addr)) {
        return (Tgt::DspBar(j), None);
    }
    for (j, d) in dsp.iter().enumerate() {
        if let Some(h) = d.hit_f(addr, skip("CXL-SW12", 0)) {
            return (Tgt::Dsp(j), Some(h));
        }
    }
    (Tgt::Up, None)
}

fn target_io(dsp: &[RefPort], addr: u64) -> (Tgt, Option<IoClaim>) {
    for (j, d) in dsp.iter().enumerate() {
        let c = d.io_claim_f(addr, skip("CXL-SW12", 1));
        if c.claims() {
            return (Tgt::Dsp(j), Some(c));
        }
    }
    (Tgt::Up, None)
}

/// What a Downstream Port must do with an Upstream Request it received (6.12, 7.5.1.1.3), and the governing rule. `None`: undefined by the specification.
#[allow(clippy::too_many_arguments)]
pub fn want_up_req(usp: &RefPort, dsp: &[RefPort], ingress: usize, io: bool, addr: u64, at: u8, rid: u16, posted: bool) -> Option<(UpDid, Rule)> {
    want_up_tlp(usp, dsp, ingress, &UpTlp::new(if io { ReqKind::Io } else { ReqKind::Mem }, addr, at, rid, posted))
}

/// What a Downstream Port must do with an Upstream Request, Message included.
pub fn want_up_tlp(usp: &RefPort, dsp: &[RefPort], ingress: usize, t: &UpTlp) -> Option<(UpDid, Rule)> {
    let (io, msg, addr, at, rid, posted) = (t.kind == ReqKind::Io, t.kind == ReqKind::Msg, t.addr, t.at, t.rid, t.posted);
    let p = &dsp[ingress];
    let ur = UpDid::Ur(if posted { None } else { Some(1) });
    let viol = UpDid::Viol(if flip("CXL-AC9", 1, posted) { None } else { Some(th("CXL-AC9", 0, 4) as u8) });
    let bus = (rid >> 8) as u8;
    // Bus Master Enable: Memory and I/O Requests (7.5.1.1.3), Alt BME for a requester inside the Alternate Bus range (8.1.5.2)
    if !msg {
        let alt = p.alt_gate(rid);
        let bme = if alt { p.alt_bme() } else { p.bme() };
        if !bme && !skip("CXL-SW11", 0) {
            return Some((ur, if alt { Rule::SwAltBme } else { Rule::SwBme }));
        }
    }
    let ctl = p.acs_ctl;
    let lo_ok = skip("CXL-AC1", 0) || bus >= p.sec;
    let hi = th("CXL-AC1", 1, p.sub as i64);
    if ctl & acs::SV != 0 && !(lo_ok && (bus as i64) <= hi) {
        return Some((viol, if msg && !skip("CXL-AC14", 0) { Rule::AcsMsgSrcVal } else { Rule::AcsSrcVal }));
    }
    if msg {
        return Some((UpDid::Up, Rule::SwUpRoute));
    }
    if flip("CXL-AC2", 1, !io) && ctl & acs::TB != 0 && at as i64 != th("CXL-AC2", 0, 0) {
        return Some((viol, Rule::AcsTransBlock));
    }
    if io && ctl & acs::IOB != 0 && p.acs_cap & acs::ENH != 0 {
        return Some((viol, Rule::AcsIoBlock));
    }
    // ISA Enable / VGA Enable of the ingress port, secondary to primary (7.5.1.3.13): VGA addresses are blocked (no verdict), the last 768 bytes of each 1 KB are forwarded Upstream
    if io {
        if p.vga() && swcfg::vga_io_addr(addr, p.vga16()) {
            return None;
        }
        if p.isa() && addr < 0x1_0000 && (addr & 0x3FF) >= th("CXL-SW17", 1, 0x100) as u64 {
            return Some((UpDid::Up, Rule::SwIsaRoute));
        }
    } else if p.vga() && swcfg::vga_mem_addr(addr) {
        return None;
    }
    let (tgt, kind) = if io {
        let (t, c) = target_io(dsp, addr);
        (t, c.map(|c| if c == IoClaim::Vga { MemHit::Vga } else { MemHit::Np }))
    } else {
        target_mem(usp, dsp, addr)
    };
    let plain = |k: Option<MemHit>| match k {
        Some(MemHit::Alt) => Rule::SwAltMem,
        Some(MemHit::Vga) => Rule::SwVgaRoute,
        _ => Rule::SwUpRoute,
    };
    let mta = |f: u16, shift: u32, exist: bool, rule: Rule, direct: UpDid| -> Option<(UpDid, Rule)> {
        if !exist || p.acs_cap & acs::ENH == 0 {
            return Some((direct, Rule::SwUpRoute));
        }
        match (ctl & f) >> shift {
            0 => Some((direct, Rule::SwUpRoute)),
            v if v as i64 == th(rule.id(), 0, 1) => Some((viol, rule)),
            v if v as i64 == th(rule.id(), 1, 2) => Some((UpDid::Up, rule)),
            _ => None,
        }
    };
    match tgt {
        Tgt::Up => {
            // Unclaimed Request Redirect (6.12.1.1, 6.12.4): a Memory Request inside the Upstream Port's memory window that no Downstream Port claims
            if !io && (p.acs_cap & acs::ENH != 0 || skip("CXL-AC13", 0)) && (usp.hit(addr).is_some() || skip("CXL-AC13", 1)) {
                return Some(if ctl & acs::URR != 0 { (UpDid::Up, Rule::AcsUnclaimed) } else { (ur, Rule::AcsUnclaimed) });
            }
            Some((UpDid::Up, if io && p.io_claim(addr) == IoClaim::IsaBlocked { Rule::SwIsaRoute } else { Rule::SwUpRoute }))
        }
        Tgt::Usp => {
            if p.ctl_rsvd {
                return None;
            }
            mta(acs::USP_MTA, 10, p.mta_usp, Rule::AcsUspMta, UpDid::Usp)
        }
        Tgt::DspBar(j) => {
            if p.ctl_rsvd {
                return None;
            }
            mta(acs::DSP_MTA, 8, p.mta_dsp, Rule::AcsDspMta, UpDid::Dsp(j))
        }
        Tgt::Dsp(j) if j == ingress => (skip("CXL-AC5", 0) || ctl & acs::UF != 0).then_some((UpDid::Up, Rule::AcsUpFwd)),
        Tgt::Dsp(j) => {
            if flip("CXL-AC7", 1, !io) && ctl & acs::DT != 0 && at as i64 == th("CXL-AC7", 0, 2) {
                return Some((UpDid::Peer(j), Rule::AcsDirectTrans));
            }
            let e = flip("CXL-AC6", 1, ctl & acs::EG != 0);
            let r = flip("CXL-AC3", 0, ctl & acs::RR != 0);
            let n = th("CXL-AC6", 0, dsp[j].number as i64) as u32;
            let v = flip("CXL-AC6", 2, n < 32 && p.ecv >> n & 1 != 0);
            Some(match (e, r, v) {
                // Table 6-11: with Egress Control off Request Redirect alone decides (AC3); with it on the Egress Control Vector bit decides in all four rows (AC6)
                (false, false, _) => (UpDid::Peer(j), plain(kind)),
                (false, true, _) => (UpDid::Up, Rule::AcsReqRedirect),
                (true, false, true) => (viol, Rule::AcsEgress),
                (true, false, false) => (UpDid::Peer(j), Rule::AcsEgress),
                (true, true, true) => (UpDid::Up, Rule::AcsEgress),
                (true, true, false) => (UpDid::Peer(j), Rule::AcsEgress),
            })
        }
    }
}

/// The rule to blame when the switch declared an ACS Violation the prescription does not have: the enabled control whose test can produce one (Source Validation, then
/// Translation Blocking for a memory request, I/O Request Blocking for an I/O request, the Memory Target Access blocks, then Egress Control). `None`: no such control is
/// enabled (the decision's own rule applies).
pub fn spurious_violation(p: &RefPort, io: bool, msg: bool) -> Option<Rule> {
    let ctl = p.acs_ctl;
    if ctl & acs::SV != 0 {
        Some(if msg { Rule::AcsMsgSrcVal } else { Rule::AcsSrcVal })
    } else if msg {
        None
    } else if ctl & acs::TB != 0 && !io {
        Some(Rule::AcsTransBlock)
    } else if ctl & acs::IOB != 0 && io && p.acs_cap & acs::ENH != 0 {
        Some(Rule::AcsIoBlock)
    } else if p.acs_cap & acs::ENH != 0 && !io && (ctl & acs::DSP_MTA) >> 8 == 1 && p.mta_dsp {
        Some(Rule::AcsDspMta)
    } else if p.acs_cap & acs::ENH != 0 && !io && (ctl & acs::USP_MTA) >> 10 == 1 && p.mta_usp {
        Some(Rule::AcsUspMta)
    } else if ctl & acs::EG != 0 {
        Some(Rule::AcsEgress)
    } else {
        None
    }
}

/// What a Downstream Port must do with a Completion it received (routed by the Requester ID in it, 6.12.1.1).
pub fn want_up_cpl(dsp: &[RefPort], ingress: usize, dest: u16, ro: bool) -> Option<(UpDid, Rule)> {
    let bus = (dest >> 8) as u8;
    let ctl = dsp[ingress].acs_ctl;
    match dsp.iter().position(|d| (skip("CXL-SW12", 2) || d.sec != 0) && bus >= d.sec && bus <= d.sub) {
        None => Some((UpDid::Up, Rule::SwUpRoute)),
        Some(j) if j == ingress => (skip("CXL-AC5", 1) || ctl & acs::UF != 0).then_some((UpDid::Up, Rule::AcsUpFwd)),
        Some(j) => {
            // with Completion Redirect enabled the rule decides both ways: a non-RO Completion goes Upstream, an RO one is routed normally (6.12.1.1)
            if ctl & acs::CR != 0 {
                if !ro || skip("CXL-AC4", 0) { Some((UpDid::Up, Rule::AcsCplRedirect)) } else { Some((UpDid::Peer(j), Rule::AcsCplRedirect)) }
            } else {
                Some((UpDid::Peer(j), Rule::SwUpRoute))
            }
        }
    }
}
