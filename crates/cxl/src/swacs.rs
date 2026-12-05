// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Access Control Services in a Switch Downstream Port (PCIe 6.0 6.12, 7.7.11) and the Upstream direction of the switch (7.5.1.1.3 Bus Master Enable, 7.5.1.3 windows).
//! Modelled: ACS Source Validation, Translation Blocking (needed because it takes precedence over the P2P controls and disables Direct Translated P2P), P2P Request
//! Redirect, P2P Completion Redirect, Upstream Forwarding, P2P Egress Control with the Egress Control Vector indexed by Port Number, Direct Translated P2P, the ACS
//! Violation handling of 6.12.5 (Completer Abort Completion for a Non-Posted Request, drop for a Posted one, Signaled Target Abort set in the Secondary Status register) and the
//! ACS Extended Capability registers (Capability Header 000Dh version 1, Capability / Control registers with the hardwiring rules of Tables 7-117 / 7-118, the vector).
//! NOT modelled: the ACS Enhanced Capability mechanisms (I/O Request Blocking, DSP / USP Memory Target Access, Unclaimed Request Redirect: the capability bit is 0 and their
//! control bits are RsvdP), ACS in the Upstream Port and in Multi-Function Devices, Function Groups, FPB, multicast, AER logging of the violation, the Root Complex's Redirected
//! Request Validation (a redirected TLP simply leaves the switch Upstream). "Defined here": a TLP that targets the ingress port's own egress without Upstream Forwarding is
//! answered like a TLP of a port with Bus Master Enable clear (the specification leaves it undefined); peer-to-peer I/O Requests are subject to Request Redirect and Egress
//! Control like Memory Requests (they have no Address Type, so Direct Translated P2P does not apply); a request to the Upstream Port's BAR 0 is no peer-to-peer request
//! (USP Memory Target Access is an Enhanced Capability control).

use crate::swcfg::{STA, SwCfg, UpDid};
use crate::swref::acs;

/// The ACS Extended Capability of one Downstream Port.
#[derive(Clone, Debug)]
pub struct AcsRegs {
    /// ACS Capability Register (offset 04h): bits 0..6 the controls implemented, 15:8 the Egress Control Vector Size.
    pub cap: u16,
    /// ACS Control Register (offset 06h).
    pub ctl: u16,
    /// Egress Control Vector (offset 08h), one DWORD (Size <= 32).
    pub ecv: u32,
    /// The Port Number of the port: its own bit of the vector is hardwired 0.
    pub own: u8,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AcsFaults {
    /// Source Validation does nothing (CXL-AC1).
    pub sv_ignored: bool,
    /// Source Validation treats the Subordinate Bus Number as exclusive (CXL-AC1).
    pub sv_limit_exclusive: bool,
    /// Translation Blocking does nothing (CXL-AC2).
    pub tb_ignored: bool,
    /// Request Redirect does nothing when Egress Control is disabled (CXL-AC3).
    pub rr_ignored: bool,
    /// Completion Redirect does nothing (CXL-AC4).
    pub cr_ignored: bool,
    /// Completion Redirect redirects Completions whose Relaxed Ordering bit is set too (CXL-AC4).
    pub cr_ignores_ro: bool,
    /// Upstream Forwarding does nothing (CXL-AC5).
    pub uf_ignored: bool,
    /// Egress Control is ignored (CXL-AC6).
    pub eg_ignored: bool,
    /// The Egress Control Vector bit is read inverted (CXL-AC6).
    pub eg_bit_inverted: bool,
    /// Direct Translated P2P does nothing (CXL-AC7).
    pub dt_ignored: bool,
    /// Control bits whose capability bit is 0 are writable (CXL-AC8).
    pub cap_bits_stuck: bool,
    /// The port's own bit of the Egress Control Vector is writable (CXL-AC8).
    pub ecv_own_bit_rw: bool,
    /// A violated Non-Posted Request gets no Completion (CXL-AC9).
    pub viol_no_cpl: bool,
    /// The Completion of a violated request has Unsupported Request status (CXL-AC9).
    pub viol_ur_status: bool,
    /// Signaled Target Abort is not set (CXL-AC9).
    pub viol_no_sta: bool,
}

impl AcsRegs {
    pub fn new(own: u8) -> AcsRegs {
        AcsRegs { cap: acs::ALL | (acs::ECV_SIZE as u16) << 8, ctl: 0, ecv: 0, own }
    }

    fn ecv_mask(&self) -> u32 {
        match (self.cap >> 8) as u32 {
            n if n == 0 || n >= 32 => u32::MAX,
            n => (1 << n) - 1,
        }
    }

    pub fn read32(&self, off: u16) -> u32 {
        match off {
            o if o == acs::OFF => 0x0001_000D,
            o if o == acs::OFF + 4 => self.cap as u32 | (self.ctl as u32) << 16,
            o if o == acs::OFF + 8 && self.cap & acs::EG != 0 => self.ecv,
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32, f: &AcsFaults) {
        if off == acs::OFF + 4 {
            let mask = if f.cap_bits_stuck { 0x1FFF } else { self.cap & acs::ALL };
            self.ctl = (v >> 16) as u16 & mask;
        } else if off == acs::OFF + 8 && self.cap & acs::EG != 0 {
            let own = if f.ecv_own_bit_rw || self.own >= 32 { 0 } else { 1u32 << self.own };
            self.ecv = v & self.ecv_mask() & !own;
        }
    }
}

enum Tgt {
    Usp,
    Dsp(usize),
    Up,
}

impl SwCfg {
    fn target_of(&self, io: bool, addr: u64) -> Tgt {
        if io {
            return self.dsp.iter().position(|d| d.iose() && d.io_window().is_some_and(|(b, l)| addr >= b && addr <= l)).map_or(Tgt::Up, Tgt::Dsp);
        }
        let u = &self.usp;
        if u.mse() && u.has_bar && u.bar0 != 0 && addr >= u.bar0 as u64 && addr < u.bar0 as u64 + crate::swcfg::USP_BAR_SIZE {
            return Tgt::Usp;
        }
        let hit = |d: &crate::swcfg::Type1| d.window().is_some_and(|(b, l)| addr >= b && addr <= l) || d.pf_window().is_some_and(|(b, l)| addr >= b && addr <= l);
        self.dsp.iter().position(|d| d.mse() && hit(d)).map_or(Tgt::Up, Tgt::Dsp)
    }

    fn violation(&mut self, i: usize, posted: bool) -> UpDid {
        if !self.fa.viol_no_sta {
            self.dsp[i].sec_status |= STA;
        }
        if posted || self.fa.viol_no_cpl {
            UpDid::Viol(None)
        } else {
            UpDid::Viol(Some(if self.fa.viol_ur_status { 1 } else { 4 }))
        }
    }

    /// What the Downstream Port `i` does with a Request (memory or I/O) it received: Bus Master Enable, then the ACS controls (Source Validation, Translation Blocking), then the
    /// routing by address with Upstream Forwarding, Direct Translated P2P, Request Redirect and Egress Control. `rid` is the Requester ID, `at` the Address Type, `addr` the
    /// address (the I/O address for an I/O request).
    pub fn up_request(&mut self, i: usize, io: bool, addr: u64, at: u8, rid: u16, posted: bool) -> UpDid {
        let ur = UpDid::Ur(if posted { None } else { Some(1) });
        if !self.dsp[i].bme() && !self.f.bme_ignored {
            return ur;
        }
        let (ctl, fa) = (self.acs[i].ctl, self.fa);
        let bus = (rid >> 8) as u8;
        let p = self.dsp[i];
        if ctl & acs::SV != 0 && !fa.sv_ignored {
            let hi = if fa.sv_limit_exclusive { bus < p.sub } else { bus <= p.sub };
            if !(bus >= p.sec && hi) {
                return self.violation(i, posted);
            }
        }
        if !io && ctl & acs::TB != 0 && !fa.tb_ignored && at != 0 {
            return self.violation(i, posted);
        }
        match self.target_of(io, addr) {
            Tgt::Up => UpDid::Up,
            Tgt::Usp => UpDid::Usp,
            Tgt::Dsp(j) if j == i => {
                if ctl & acs::UF != 0 && !fa.uf_ignored {
                    UpDid::Up
                } else {
                    ur
                }
            }
            Tgt::Dsp(j) => {
                if !io && ctl & acs::DT != 0 && !fa.dt_ignored && at == 2 {
                    return UpDid::Peer(j);
                }
                let e = ctl & acs::EG != 0 && !fa.eg_ignored;
                let r = ctl & acs::RR != 0;
                let n = self.ports[j] as u32;
                let bit = n < 32 && self.acs[i].ecv >> n & 1 != 0;
                let v = bit != fa.eg_bit_inverted;
                match (e, r, v) {
                    (false, false, _) => {
                        if self.f.up_misroute {
                            UpDid::Up
                        } else {
                            UpDid::Peer(j)
                        }
                    }
                    (false, true, _) if fa.rr_ignored && ctl & acs::EG == 0 => UpDid::Peer(j),
                    (false, true, _) | (true, true, true) => UpDid::Up,
                    (true, false, true) => self.violation(i, posted),
                    (true, false, false) | (true, true, false) => UpDid::Peer(j),
                }
            }
        }
    }

    /// What the Downstream Port `i` does with a Completion for the Requester `dest` (routed by ID) it received.
    pub fn up_completion(&mut self, i: usize, dest: u16, ro: bool) -> UpDid {
        let bus = (dest >> 8) as u8;
        let (ctl, fa) = (self.acs[i].ctl, self.fa);
        match self.dsp.iter().position(|d| d.sec != 0 && bus >= d.sec && bus <= d.sub) {
            None => UpDid::Up,
            Some(j) if j == i => {
                if ctl & acs::UF != 0 && !fa.uf_ignored {
                    UpDid::Up
                } else {
                    UpDid::Ur(None)
                }
            }
            Some(j) => {
                let redirect = ctl & acs::CR != 0 && !fa.cr_ignored && (!ro || fa.cr_ignores_ro);
                if redirect { UpDid::Up } else { UpDid::Peer(j) }
            }
        }
    }
}
