// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Access Control Services in a Switch Downstream Port (PCIe 6.0 6.12, 7.7.11) and the Upstream direction of the switch (7.5.1.1.3 Bus Master Enable, 7.5.1.3 windows).
//! Modelled: ACS Source Validation (for Requests and for Upstream Messages), Translation Blocking (needed because it takes precedence over the P2P controls and disables
//! Direct Translated P2P), P2P Request Redirect, P2P Completion Redirect, Upstream Forwarding, P2P Egress Control with the Egress Control Vector indexed by Port Number,
//! Direct Translated P2P, the ACS Enhanced Capability controls (I/O Request Blocking, DSP Memory Target Access, USP Memory Target Access, Unclaimed Request Redirect,
//! 6.12.4), the ACS Violation handling of 6.12.5 (Completer Abort Completion for a Non-Posted Request, drop for a Posted one, Signaled Target Abort in the Secondary Status
//! register, and the logging in the Advanced Error Reporting capability of the port: [`Aer`]) and the ACS Extended Capability registers (Capability Header 000Dh version 1,
//! Capability / Control registers with the hardwiring rules of Tables 7-117 / 7-118, the vector). ACS of Multi-Function Devices and of the Upstream Port: `mfd`.
//! NOT modelled: ACS Function Groups, FPB, multicast, the signalling of the logged error (ERR_COR / ERR_NONFATAL / ERR_FATAL Messages), Multiple Header Recording, the
//! Root Complex's Redirected Request Validation (a redirected TLP simply leaves the switch Upstream).
//! "Defined here" (the specification leaves it undefined): a TLP that targets the ingress port's own egress without Upstream Forwarding is answered like a TLP of a port with
//! Bus Master Enable clear and is not judged; peer-to-peer I/O Requests are subject to Request Redirect and Egress Control like Memory Requests (they have no Address Type, so
//! Direct Translated P2P does not apply); a request to a BAR of the Upstream Port or of a Downstream Port is no peer-to-peer request (the Memory Target Access controls
//! decide it: 00b delivers it, 01b is an ACS Violation, 10b sends it Upstream; the reserved encoding 11b is not judged); the order of the gates is Bus Master Enable (Memory and
//! I/O Requests only), Source Validation, Translation Blocking, I/O Request Blocking, then the routing by target.

use crate::swcfg::{AER_OFF, ReqKind, STA, SwCfg, UpDid, UpTlp};
use crate::swref::acs;

/// The ACS Extended Capability of one Downstream Port.
#[derive(Clone, Debug)]
pub struct AcsRegs {
    /// ACS Capability Register (offset 04h): bits 0..6 the controls implemented, bit 7 the Enhanced Capability, 15:8 the Egress Control Vector Size.
    pub cap: u16,
    /// ACS Control Register (offset 06h).
    pub ctl: u16,
    /// Egress Control Vector (offset 08h), one DWORD (Size <= 32).
    pub ecv: u32,
    /// The Port Number of the port: its own bit of the vector is hardwired 0.
    pub own: u8,
    /// The port has applicable Memory BAR space to protect, so the DSP / USP Memory Target Access Control fields exist (7.7.11.3: otherwise RsvdP).
    pub mta_dsp: bool,
    pub mta_usp: bool,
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
    /// ACS I/O Request Blocking does nothing (CXL-AC10).
    pub iob_ignored: bool,
    /// ACS DSP Memory Target Access: blocking and redirecting do nothing, the request is delivered (CXL-AC11).
    pub dsp_mta_ignored: bool,
    /// ACS DSP Memory Target Access: a blocked request is redirected Upstream instead (CXL-AC11).
    pub dsp_mta_block_redirects: bool,
    /// ACS USP Memory Target Access does nothing (CXL-AC12).
    pub usp_mta_ignored: bool,
    /// ACS Unclaimed Request Redirect: an unclaimed request is forwarded Upstream even when the control is clear (CXL-AC13).
    pub urr_ignored: bool,
    /// ACS Unclaimed Request Redirect: an unclaimed request is answered Unsupported Request even when the control is set (CXL-AC13).
    pub urr_always_ur: bool,
    /// Source Validation does not look at Upstream Messages (CXL-AC14).
    pub msg_sv_ignored: bool,
    /// AER: an ACS Violation does not set its Uncorrectable Error Status bit (CXL-AC19).
    pub aer_no_ues: bool,
    /// AER: a Non-Posted violation of non-fatal severity does not set Advisory Non-Fatal Error Status (CXL-AC19).
    pub aer_np_no_ces: bool,
    /// AER: the Advisory Non-Fatal Error Mask does not stop the processing (CXL-AC19).
    pub aer_ignores_cem: bool,
    /// AER: the header is logged although the ACS Violation Mask bit is set (CXL-AC20).
    pub aer_logs_masked: bool,
    /// AER: a later violation overwrites the logged header while the First Error Pointer is valid (CXL-AC20).
    pub aer_hdr_overwrite: bool,
    /// AER: the logged header has a wrong Requester ID (CXL-AC20).
    pub aer_hdr_wrong: bool,
    /// AER: writing 1 to the ACS Violation Status bit does not clear it (CXL-AC21).
    pub aer_w1c_ignored: bool,
    /// AER: the ACS Violation Mask bit cannot be written (CXL-AC21).
    pub aer_mask_stuck: bool,
}

impl AcsRegs {
    pub fn new(own: u8) -> AcsRegs {
        AcsRegs { cap: acs::ALL | (acs::ECV_SIZE as u16) << 8, ctl: 0, ecv: 0, own, mta_dsp: false, mta_usp: false }
    }

    /// The same port with the Enhanced Capability bit set; `dsp` / `usp`: the DSP / USP Memory Target Access Control fields exist.
    pub fn enhanced(mut self, dsp: bool, usp: bool) -> AcsRegs {
        self.cap |= acs::ENH;
        self.mta_dsp = dsp;
        self.mta_usp = usp;
        self
    }

    fn ecv_mask(&self) -> u32 {
        match (self.cap >> 8) as u32 {
            n if n == 0 || n >= 32 => u32::MAX,
            n => (1 << n) - 1,
        }
    }

    /// The Control bits that are read-write: the implemented ones of 0..6 and, with the Enhanced Capability, I/O Request Blocking, Unclaimed Request Redirect and the Memory Target Access fields that exist.
    fn ctl_mask(&self) -> u16 {
        let mut m = self.cap & acs::ALL;
        if self.cap & acs::ENH != 0 {
            m |= acs::IOB | acs::URR;
            if self.mta_dsp {
                m |= acs::DSP_MTA;
            }
            if self.mta_usp {
                m |= acs::USP_MTA;
            }
        }
        m
    }

    pub fn read32(&self, off: u16) -> u32 {
        match off {
            o if o == acs::OFF => 0x0001_000D | (acs::NEXT_DSP as u32) << 20,
            o if o == acs::OFF + 4 => self.cap as u32 | (self.ctl as u32) << 16,
            o if o == acs::OFF + 8 && self.cap & acs::EG != 0 => self.ecv,
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32, f: &AcsFaults) {
        if off == acs::OFF + 4 {
            let mask = if f.cap_bits_stuck { 0x1FFF } else { self.ctl_mask() };
            self.ctl = (v >> 16) as u16 & mask;
        } else if off == acs::OFF + 8 && self.cap & acs::EG != 0 {
            let own = if f.ecv_own_bit_rw || self.own >= 32 { 0 } else { 1u32 << self.own };
            self.ecv = v & self.ecv_mask() & !own;
        }
    }

    pub fn dsp_mta(&self) -> u16 {
        (self.ctl & acs::DSP_MTA) >> 8
    }

    pub fn usp_mta(&self) -> u16 {
        (self.ctl & acs::USP_MTA) >> 10
    }
}

/// The Advanced Error Reporting capability of a Downstream Port as far as the ACS Violation uses it (PCIe 6.0 7.8.4, 6.2.4): Uncorrectable Error Status / Mask / Severity bit 21
/// (ACS Violation, RW1CS / RWS / RWS), Correctable Error Status / Mask bit 13 (Advisory Non-Fatal Error, RW1CS / RWS, the mask is set by default), the First Error Pointer and
/// one Header Log (Multiple Header Recording is not capable). The model is a non-Flit-Mode function (Flit Mode Supported = 0): the log holds the four header DWORDs.
#[derive(Clone, Debug)]
pub struct Aer {
    pub ues: u32,
    pub uem: u32,
    pub uesev: u32,
    pub ces: u32,
    pub cem: u32,
    pub fep: u8,
    pub hdr: [u32; 4],
}

/// ACS Violation bit of the Uncorrectable Error registers, Advisory Non-Fatal Error bit of the Correctable Error registers.
pub const UE_ACS: u32 = 1 << 21;
pub const CE_ANF: u32 = 1 << 13;

impl Default for Aer {
    fn default() -> Aer {
        Aer { ues: 0, uem: 0, uesev: 0, ces: 0, cem: CE_ANF, fep: 0, hdr: [0; 4] }
    }
}

impl Aer {
    pub fn read32(&self, off: u16) -> u32 {
        match off.wrapping_sub(AER_OFF) {
            0 => 0x0002_0001 | (crate::swcfg::DVSEC_OFF as u32) << 20,
            4 => self.ues,
            8 => self.uem,
            0xC => self.uesev,
            0x10 => self.ces,
            0x14 => self.cem,
            0x18 => self.fep as u32,
            o @ (0x1C | 0x20 | 0x24 | 0x28) => self.hdr[(o as usize - 0x1C) / 4],
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32, f: &AcsFaults) {
        match off.wrapping_sub(AER_OFF) {
            4 if !f.aer_w1c_ignored => self.ues &= !(v & UE_ACS),
            8 if !f.aer_mask_stuck => self.uem = v & UE_ACS,
            0xC => self.uesev = v & UE_ACS,
            0x10 => self.ces &= !(v & CE_ANF),
            0x14 => self.cem = v & CE_ANF,
            _ => {}
        }
    }

    /// Log an ACS Violation of a `posted` / Non-Posted request with this header (6.12.5, 6.2.3.2.4.1, 6.2.4.2, 6.2.4.3): a Non-Posted request of non-fatal severity is an Advisory
    /// Non-Fatal Error (Advisory Non-Fatal Error Status is set and, if its mask is set, nothing more happens); the ACS Violation Status bit is set; a masked error is not
    /// recorded; an unmasked one is recorded in the Header Log and the First Error Pointer when no recorded error is pending (the First Error Pointer is valid while its status bit is set).
    pub fn log(&mut self, posted: bool, header: [u32; 4], f: &AcsFaults) {
        let nonfatal = self.uesev & UE_ACS == 0;
        if !posted && nonfatal {
            if !f.aer_np_no_ces {
                self.ces |= CE_ANF;
            }
            if self.cem & CE_ANF != 0 && !f.aer_ignores_cem {
                return;
            }
        }
        let pending = self.ues >> self.fep & 1 != 0;
        if !f.aer_no_ues {
            self.ues |= UE_ACS;
        }
        if self.uem & UE_ACS == 0 || f.aer_logs_masked {
            if !pending || f.aer_hdr_overwrite {
                self.fep = 21;
                self.hdr = header;
                if f.aer_hdr_wrong {
                    self.hdr[1] ^= 0x0100_0000;
                }
            }
        }
    }
}

enum Tgt {
    Usp,
    Dsp(usize),
    /// A Memory BAR of Downstream Port `i` (its own function, not what is behind its link).
    DspBar(usize),
    Up,
}

impl SwCfg {
    /// The Memory Space Enable-gated hit of a Downstream Port by address, ignoring the Upstream Port: the normal windows, the alternate windows, VGA.
    fn target_of(&self, io: bool, addr: u64) -> Tgt {
        if io {
            return self.dsp.iter().position(|d| self.io_claim(d, addr, false).claims()).map_or(Tgt::Up, Tgt::Dsp);
        }
        let u = &self.usp;
        if u.bar_hits(addr) {
            return Tgt::Usp;
        }
        if let Some(j) = self.dsp.iter().position(|d| d.bar_hits(addr)) {
            return Tgt::DspBar(j);
        }
        self.dsp.iter().position(|d| self.mem_hit(d, addr).is_some()).map_or(Tgt::Up, Tgt::Dsp)
    }

    fn violation(&mut self, i: usize, t: &UpTlp) -> UpDid {
        if !self.fa.viol_no_sta {
            self.dsp[i].sec_status |= STA;
        }
        let fa = self.fa;
        let h = log_header(t);
        self.aer[i].log(t.posted, h, &fa);
        if t.posted || self.fa.viol_no_cpl {
            UpDid::Viol(None)
        } else {
            UpDid::Viol(Some(if self.fa.viol_ur_status { 1 } else { 4 }))
        }
    }

    /// What the Downstream Port `i` does with a Request (memory, I/O or Message) it received: Bus Master Enable (Memory and I/O only), then the ACS controls (Source Validation,
    /// Translation Blocking, I/O Request Blocking), then the routing by address with the Memory Target Access controls, Unclaimed Request Redirect, Upstream Forwarding, Direct
    /// Translated P2P, Request Redirect and Egress Control. `rid` is the Requester ID, `at` the Address Type, `addr` the address (the I/O address for an I/O request).
    pub fn up_request(&mut self, i: usize, io: bool, addr: u64, at: u8, rid: u16, posted: bool) -> UpDid {
        let t = UpTlp::new(if io { ReqKind::Io } else { ReqKind::Mem }, addr, at, rid, posted);
        self.up_tlp(i, &t)
    }

    /// An Upstream Message with implicit routing to the Root Complex (CXL-AC14: Source Validation covers it).
    pub fn up_message(&mut self, i: usize, rid: u16) -> UpDid {
        let t = UpTlp::new(ReqKind::Msg, 0, 0, rid, true);
        self.up_tlp(i, &t)
    }

    pub fn up_tlp(&mut self, i: usize, t: &UpTlp) -> UpDid {
        let (io, addr, at, rid, posted) = (t.kind == ReqKind::Io, t.addr, t.at, t.rid, t.posted);
        let msg = t.kind == ReqKind::Msg;
        let ur = UpDid::Ur(if posted { None } else { Some(1) });
        let p = self.dsp[i];
        let bus = (rid >> 8) as u8;
        // Bus Master Enable (7.5.1.1.3: Memory and I/O Requests; Alt BME of the CXL DVSEC for Ports overrides it for a requester inside the Alternate Bus range, 8.1.5.2)
        if !msg {
            let alt = if self.f.alt_bme_everywhere { p.alt_en() } else { p.alt_bus_hit(bus) && !self.f.alt_bme_ignored };
            let bme = if alt { p.alt_bme() } else { p.bme() };
            if !bme && !self.f.bme_ignored {
                return ur;
            }
        }
        let (ctl, fa) = (self.acs[i].ctl, self.fa);
        let sv_off = if msg { fa.msg_sv_ignored } else { fa.sv_ignored };
        if ctl & acs::SV != 0 && !sv_off {
            let hi = if fa.sv_limit_exclusive { bus < p.sub } else { bus <= p.sub };
            if !(bus >= p.sec && hi) {
                return self.violation(i, t);
            }
        }
        if msg {
            return UpDid::Up;
        }
        if !io && ctl & acs::TB != 0 && !fa.tb_ignored && at != 0 {
            return self.violation(i, t);
        }
        if io && ctl & acs::IOB != 0 && !fa.iob_ignored {
            return self.violation(i, t);
        }
        // ISA / VGA of the ingress port, secondary to primary (7.5.1.3.13): the last 768 bytes of each 1 KB are forwarded Upstream, VGA addresses are blocked (no verdict)
        if io {
            if p.vga() && vga_io(&p, addr) && !self.f.vga_ignored {
                return ur;
            }
            if p.isa() && crate::swcfg::isa_io_addr(addr) && !self.f.isa_up_ignored && !self.f.isa_ignored {
                return UpDid::Up;
            }
        } else if p.vga() && crate::swcfg::vga_mem_addr(addr) && !self.f.vga_ignored {
            return ur;
        }
        // Memory Target Access (6.12.1.1) and Unclaimed Request Redirect (6.12.4)
        let tgt = self.target_of(io, addr);
        match tgt {
            Tgt::Up => {
                if !io && self.acs[i].cap & acs::ENH != 0 && self.mem_hit(&self.usp, addr).is_some() {
                    let redirect = ctl & acs::URR != 0;
                    let up = if fa.urr_ignored { true } else if fa.urr_always_ur { false } else { redirect };
                    return if up { UpDid::Up } else { ur };
                }
                UpDid::Up
            }
            Tgt::Usp => match self.acs[i].usp_mta() {
                1 if !fa.usp_mta_ignored => self.violation(i, t),
                2 if !fa.usp_mta_ignored => UpDid::Up,
                _ => UpDid::Usp,
            },
            Tgt::DspBar(j) => match self.acs[i].dsp_mta() {
                1 if !fa.dsp_mta_ignored => {
                    if fa.dsp_mta_block_redirects {
                        UpDid::Up
                    } else {
                        self.violation(i, t)
                    }
                }
                2 if !fa.dsp_mta_ignored => UpDid::Up,
                _ => UpDid::Dsp(j),
            },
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
                    (true, false, true) => self.violation(i, t),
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

fn vga_io(p: &crate::swcfg::Type1, a: u64) -> bool {
    crate::swcfg::vga_io_addr(a, p.vga16())
}

/// The Header Log of a request, as the model logs it (non-Flit Mode TLP header, header byte 0 in byte 3 of the register, 7.8.4.8; DW3 of a 3 DW header is 0).
pub fn log_header(t: &UpTlp) -> [u32; 4] {
    let h = t.hdr;
    let (b0, wide) = match t.kind {
        ReqKind::Mem => (if t.posted { 0x40 } else { 0x00 } | if t.wide { 0x20 } else { 0 }, t.wide),
        ReqKind::Io => (if h.write { 0x42 } else { 0x02 }, false),
        ReqKind::Msg => (0x30, false),
    };
    let len = if t.kind == ReqKind::Msg { 0 } else { h.len as u32 & 0x3FF };
    let dw0 = (b0 as u32) << 24 | len;
    let dw1 = (t.rid as u32) << 16 | (h.tag as u32) << 8 | if t.kind == ReqKind::Msg { h.fbe as u32 } else if h.len > 1 { 0xF0 | h.fbe as u32 } else { h.fbe as u32 };
    match t.kind {
        ReqKind::Msg => [dw0, dw1, 0, 0],
        _ if wide => [dw0, dw1, (t.addr >> 32) as u32, t.addr as u32 & !3],
        _ => [dw0, dw1, t.addr as u32 & !3, 0],
    }
}
