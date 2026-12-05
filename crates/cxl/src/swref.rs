// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The prescription of a switch's address and ID routing, written from the register descriptions of PCIe 6.0 7.5.1.3 / 7.7.11 and the rules of 6.12 and independent of the
//! switch model in `swcfg` / `swacs`: it keeps its own register file ([`RefPort`]) that it builds from the RAW configuration writes it is shown, applies the attribute
//! masks itself, and from that derives, for each event, what the switch must do (`want_*`) together with the rule that governs the decision. The checker (`SwCfgChecker`)
//! compares the switch's action with this; the mutation hooks (`th`, `skip`) sit here, in the decode of the checker, not in the model.
//!
//! Governing rule of a decision (one per event, so that a defect is caught by exactly one rule): downstream memory by non-prefetchable window SW5, by prefetchable window SW7,
//! unclaimed SW6; I/O claimed SW8, unclaimed SW9; Bus Master Enable SW11; the routing of Upstream TLPs without an ACS action SW12; an ACS action by the ACS rule that causes it.

use crate::mutation::{skip, th};
use crate::rules::Rule;
use crate::swcfg::{CfgRoute, IoRoute, MemRoute, Type1, UpDid};

/// ACS Control Register bits (Table 7-118) and Capability Register bits (Table 7-117) of the controls modelled.
pub mod acs {
    pub const SV: u16 = 1;
    pub const TB: u16 = 2;
    pub const RR: u16 = 4;
    pub const CR: u16 = 8;
    pub const UF: u16 = 0x10;
    pub const EG: u16 = 0x20;
    pub const DT: u16 = 0x40;
    /// All the capability bits a Switch Downstream Port of this library implements (bits 0..6; the Enhanced Capability, bit 7, is not modelled).
    pub const ALL: u16 = 0x7F;
    /// Offset of the ACS Extended Capability in the Downstream Port's configuration space.
    pub const OFF: u16 = 0x100;
    /// Egress Control Vector Size field value of the ports of this library (bits).
    pub const ECV_SIZE: u8 = 8;
}

/// A boolean the mutation hook can invert (`+1` / `-1` of the hook value flip it).
fn flip(rule: &str, idx: u32, b: bool) -> bool {
    b != (th(rule, idx, 0) != 0)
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
}

impl RefPort {
    /// A Downstream Switch Port with every window register and every modelled ACS control implemented.
    pub fn dsp(number: u8) -> RefPort {
        RefPort { number, io_impl: true, io32: true, pf_impl: true, acs_cap: acs::ALL | (acs::ECV_SIZE as u16) << 8, ..Default::default() }
    }

    /// The Upstream Switch Port: window registers, no ACS capability, BAR 0 of the component registers.
    pub fn usp() -> RefPort {
        RefPort { io_impl: true, io32: true, pf_impl: true, has_bar: true, ..Default::default() }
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
            o if o == acs::OFF + 4 && self.acs_cap != 0 => self.acs_ctl = (v >> 16) as u16 & th("CXL-AC8", 0, (self.acs_cap & acs::ALL) as i64) as u16,
            o if o == acs::OFF + 8 && self.acs_cap & acs::EG != 0 => self.ecv = v & self.ecv_mask() & !self.own_bit(),
            _ => {}
        }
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
            o if o == acs::OFF && self.acs_cap != 0 => 0x0001_000D,
            o if o == acs::OFF + 4 && self.acs_cap != 0 => (self.acs_cap & (acs::ALL | 0xFF00)) as u32 | (self.acs_ctl as u32) << 16,
            o if o == acs::OFF + 8 && self.acs_cap & acs::EG != 0 => self.ecv,
            _ => return None,
        })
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

    fn in_mem(&self, a: u64) -> Option<bool> {
        // Some(false): the non-prefetchable window, Some(true): the prefetchable one
        if self.np().is_some_and(|(b, l)| a >= b && a <= l) {
            return Some(false);
        }
        if self.pf().is_some_and(|(b, l)| a >= b && a <= l) {
            return Some(true);
        }
        None
    }

    fn bar_hit(&self, a: u64) -> bool {
        let size = th("CXL-SW5", 1, 0x1_0000) as u64;
        self.mse() && self.has_bar && self.bar0 != 0 && a >= self.bar0 as u64 && a < self.bar0 as u64 + size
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
    if (!usp.mse() && !skip("CXL-SW6", 0)) || usp.in_mem(addr).is_none() {
        return Some((MemRoute::Ur, Rule::SwMemMiss));
    }
    for (i, d) in dsp.iter().enumerate() {
        if skip("CXL-SW5", 3) || d.mse() {
            match d.in_mem(addr) {
                Some(false) => return Some((MemRoute::Down(i), Rule::SwMemRoute)),
                Some(true) => return Some((MemRoute::Down(i), Rule::SwPfRoute)),
                None => {}
            }
        }
    }
    Some((MemRoute::Ur, Rule::SwMemMiss))
}

/// What the switch must do with an I/O request arriving on the Upstream Port's link.
pub fn want_io_down(usp: &RefPort, dsp: &[RefPort], addr: u32) -> (IoRoute, Rule) {
    let a = addr as u64;
    let inside = |p: &RefPort| p.io().is_some_and(|(b, l)| a >= b && a <= l);
    if (!usp.iose() && !skip("CXL-SW9", 0)) || !inside(usp) {
        return (IoRoute::Ur, Rule::SwIoMiss);
    }
    for (i, d) in dsp.iter().enumerate() {
        if (skip("CXL-SW9", 1) || d.iose()) && inside(d) {
            return (IoRoute::Down(i), Rule::SwIoRoute);
        }
    }
    (IoRoute::Ur, Rule::SwIoMiss)
}

/// Where a configuration request goes (7.3.3).
pub fn want_cfg(usp: &RefPort, dsp: &[RefPort], type1: bool, bus: u8, dev: u8) -> CfgRoute {
    if !type1 {
        return if bus == usp.pri && dev == 0 { CfgRoute::Usp } else { CfgRoute::Ur };
    }
    if bus == usp.sec {
        return if (dev as usize) < dsp.len() { CfgRoute::DspHdr(dev as usize) } else { CfgRoute::Ur };
    }
    for (i, d) in dsp.iter().enumerate() {
        if d.sec != 0 && bus >= d.sec && bus <= d.sub {
            return CfgRoute::Down(i, bus == d.sec);
        }
    }
    CfgRoute::Ur
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tgt {
    Usp,
    Dsp(usize),
    Up,
}

fn target_mem(usp: &RefPort, dsp: &[RefPort], addr: u64) -> Tgt {
    if usp.bar_hit(addr) {
        return Tgt::Usp;
    }
    dsp.iter().position(|d| (skip("CXL-SW12", 0) || d.mse()) && d.in_mem(addr).is_some()).map_or(Tgt::Up, Tgt::Dsp)
}

fn target_io(dsp: &[RefPort], addr: u64) -> Tgt {
    dsp.iter().position(|d| (skip("CXL-SW12", 1) || d.iose()) && d.io().is_some_and(|(b, l)| addr >= b && addr <= l)).map_or(Tgt::Up, Tgt::Dsp)
}

/// What a Downstream Port must do with an Upstream Request it received (6.12, 7.5.1.1.3), and the governing rule. `None`: undefined by the specification.
#[allow(clippy::too_many_arguments)]
pub fn want_up_req(usp: &RefPort, dsp: &[RefPort], ingress: usize, io: bool, addr: u64, at: u8, rid: u16, posted: bool) -> Option<(UpDid, Rule)> {
    let p = &dsp[ingress];
    let ur = UpDid::Ur(if posted { None } else { Some(1) });
    let viol = UpDid::Viol(if flip("CXL-AC9", 1, posted) { None } else { Some(th("CXL-AC9", 0, 4) as u8) });
    if !p.bme() && !skip("CXL-SW11", 0) {
        return Some((ur, Rule::SwBme));
    }
    let ctl = p.acs_ctl;
    let bus = (rid >> 8) as u8;
    let lo_ok = skip("CXL-AC1", 0) || bus >= p.sec;
    let hi = th("CXL-AC1", 1, p.sub as i64);
    if ctl & acs::SV != 0 && !(lo_ok && (bus as i64) <= hi) {
        return Some((viol, Rule::AcsSrcVal));
    }
    if flip("CXL-AC2", 1, !io) && ctl & acs::TB != 0 && at as i64 != th("CXL-AC2", 0, 0) {
        return Some((viol, Rule::AcsTransBlock));
    }
    let tgt = if io { target_io(dsp, addr) } else { target_mem(usp, dsp, addr) };
    match tgt {
        Tgt::Up => Some((UpDid::Up, Rule::SwUpRoute)),
        Tgt::Usp => Some((UpDid::Usp, Rule::SwUpRoute)),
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
                (false, false, _) => (UpDid::Peer(j), Rule::SwUpRoute),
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
/// Translation Blocking for a memory request, then Egress Control). `None`: no such control is enabled (the decision's own rule applies).
pub fn spurious_violation(ctl: u16, io: bool) -> Option<Rule> {
    if ctl & acs::SV != 0 {
        Some(Rule::AcsSrcVal)
    } else if ctl & acs::TB != 0 && !io {
        Some(Rule::AcsTransBlock)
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
