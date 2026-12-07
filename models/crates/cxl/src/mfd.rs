// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ACS in Multi-Function Devices and in the Upstream Switch Port (PCIe 6.0 6.12.1.2, 6.12.1.3, 6.12.3, 7.7.11; footnote 120: the applicable Functions of a Multi-Function Device
//! include Switch Upstream Ports). A [`Mfd`] is a device of `n` Type 0 / Type 1 Functions, each with a 4 KB BAR 0 and, when `n > 1`, an ACS Extended Capability at 100h
//! with the controls a Function may implement: P2P Request Redirect, P2P Completion Redirect, P2P Egress Control (the Egress Control Vector is indexed by Function Number and
//! the bit of the Function itself is hardwired 0) and Direct Translated P2P; Source Validation, Translation Blocking and Upstream Forwarding "must not be implemented"
//! (hardwired 0). A single-function device has no ACS Extended Capability (6.12.1.3: its extended capability list is empty). The "sending" Function decides a peer-to-peer
//! Request (Table 6-11 with the vector bit of the target Function Number) and a peer-to-peer Completion (Completion Redirect, Relaxed Ordering); a violation is handled as in
//! 6.12.5 (Completer Abort Completion for a Non-Posted Request, Signaled Target Abort in the Status register of the sending Function: bit 11 of the DWORD at 04h, RW1C).
//! Defined here: a Request that targets the sender's own BAR is no peer-to-peer Request and not judged; a Request that no Function's BAR claims leaves the device
//! (Upstream); Bus Master Enable of the sender and ARI / Function Groups are not modelled; Function Memory Space Enable gates the BAR of a target Function.

use crate::mutation::{skip, th};
use crate::report::Reporter;
use crate::rules::Rule;
use crate::swref::acs;
use periph::Ps;

/// Size of the BAR 0 of a Function.
pub const FN_BAR_SIZE: u64 = 0x1000;
/// The capability bits a Multi-Function Device Function implements: Request Redirect, Completion Redirect, Egress Control, Direct Translated P2P.
pub const MFD_CAP: u16 = acs::RR | acs::CR | acs::EG | acs::DT;
/// Status register bit 11 (Signaled Target Abort) as a bit of the DWORD at 04h.
pub const STA_DW: u32 = 1 << 27;

#[derive(Clone, Debug, Default)]
pub struct MfdFn {
    /// Command register: bit 1 Memory Space Enable, bit 2 Bus Master Enable.
    pub cmd: u16,
    pub bar0: u32,
    pub ctl: u16,
    pub ecv: u32,
    pub sta: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MfdFaults {
    /// Request Redirect does nothing (CXL-AC15).
    pub rr_ignored: bool,
    /// Egress Control does nothing (CXL-AC15).
    pub eg_ignored: bool,
    /// Direct Translated P2P does nothing (CXL-AC15).
    pub dt_ignored: bool,
    /// A Request that no Function claims is delivered to Function 0 instead of leaving the device (CXL-AC15).
    pub miss_to_fn0: bool,
    /// Completion Redirect does nothing (CXL-AC16).
    pub cr_ignored: bool,
    /// Completion Redirect also redirects Completions whose Relaxed Ordering bit is set (CXL-AC16).
    pub cr_ignores_ro: bool,
    /// The Source Validation control bit is implemented (writable) (CXL-AC17).
    pub sv_implemented: bool,
    /// The Function's own bit of the Egress Control Vector is writable (CXL-AC17).
    pub ecv_own_bit_rw: bool,
    /// A Non-Posted violation gets no Completion (CXL-AC9).
    pub viol_no_cpl: bool,
    /// Signaled Target Abort is not set (CXL-AC9).
    pub viol_no_sta: bool,
    /// A single-function device has an ACS Extended Capability (CXL-AC18).
    pub single_has_acs: bool,
}

/// What a Function does with a Request or Completion it sends to its peers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MfdDid {
    /// Delivered to Function `g` (directly).
    Fn(usize),
    /// Left the device Upstream.
    Up,
    /// ACS Violation: the Completion status sent for a Non-Posted Request (4: Completer Abort), nothing for a Posted one.
    Viol(Option<u8>),
}

#[derive(Clone, Debug)]
pub struct Mfd {
    pub fns: Vec<MfdFn>,
    pub f: MfdFaults,
}

impl Mfd {
    pub fn new(n: usize) -> Mfd {
        Mfd { fns: vec![MfdFn::default(); n], f: MfdFaults::default() }
    }

    fn has_acs(&self) -> bool {
        self.fns.len() > 1 || self.f.single_has_acs
    }

    /// The Capability Register of the Functions: the implemented controls and an Egress Control Vector Size of 8.
    fn cap(&self) -> u16 {
        MFD_CAP | (acs::ECV_SIZE as u16) << 8
    }

    /// A configuration read of Function `g` (the registers the model has: Command / Status, BAR 0, the ACS capability).
    pub fn read32(&self, g: usize, off: u16) -> u32 {
        let fun = &self.fns[g];
        match off {
            0x04 => fun.cmd as u32 | if fun.sta { STA_DW } else { 0 },
            0x10 => fun.bar0,
            o if o == acs::OFF && self.has_acs() => 0x0001_000D,
            o if o == acs::OFF + 4 && self.has_acs() => self.cap() as u32 | (fun.ctl as u32) << 16,
            o if o == acs::OFF + 8 && self.has_acs() => fun.ecv,
            _ => 0,
        }
    }

    pub fn write32(&mut self, g: usize, off: u16, v: u32) {
        let (has, cap, n) = (self.has_acs(), self.cap(), self.fns.len());
        let f = self.f;
        let fun = &mut self.fns[g];
        match off {
            0x04 => {
                fun.cmd = v as u16 & 7;
                if v & STA_DW != 0 {
                    fun.sta = false;
                }
            }
            0x10 => fun.bar0 = v & !(FN_BAR_SIZE as u32 - 1),
            o if o == acs::OFF + 4 && has => {
                let mask = (cap & acs::ALL) | if f.sv_implemented { acs::SV } else { 0 };
                fun.ctl = (v >> 16) as u16 & mask;
            }
            o if o == acs::OFF + 8 && has => {
                let own = if f.ecv_own_bit_rw || g >= 32 { 0 } else { 1u32 << g };
                let _ = n;
                fun.ecv = v & 0xFF & !own;
            }
            _ => {}
        }
    }

    /// The Function whose BAR 0 contains `addr` (with Memory Space Enable).
    fn owner(&self, addr: u64) -> Option<usize> {
        self.fns.iter().position(|x| x.cmd & 2 != 0 && x.bar0 != 0 && addr >= x.bar0 as u64 && addr < x.bar0 as u64 + FN_BAR_SIZE)
    }

    /// What Function `src` does with a Memory Request it sends (`at`: Address Type).
    pub fn request(&mut self, src: usize, addr: u64, at: u8, posted: bool) -> MfdDid {
        let f = self.f;
        let Some(g) = self.owner(addr) else {
            return if f.miss_to_fn0 { MfdDid::Fn(0) } else { MfdDid::Up };
        };
        if g == src {
            return MfdDid::Fn(src);
        }
        let ctl = self.fns[src].ctl;
        if ctl & acs::DT != 0 && !f.dt_ignored && at == 2 {
            return MfdDid::Fn(g);
        }
        let e = ctl & acs::EG != 0 && !f.eg_ignored;
        let r = ctl & acs::RR != 0 && !f.rr_ignored;
        let v = g < 32 && self.fns[src].ecv >> g & 1 != 0;
        match (e, r, v) {
            (false, false, _) => MfdDid::Fn(g),
            (false, true, _) | (true, true, true) => MfdDid::Up,
            (true, false, true) => {
                if !f.viol_no_sta {
                    self.fns[src].sta = true;
                }
                MfdDid::Viol(if posted || f.viol_no_cpl { None } else { Some(4) })
            }
            (true, false, false) | (true, true, false) => MfdDid::Fn(g),
        }
    }

    /// What Function `src` does with a Completion for the Function `dest` (its Relaxed Ordering bit `ro`).
    pub fn completion(&mut self, src: usize, dest: usize, ro: bool) -> MfdDid {
        if dest >= self.fns.len() {
            return MfdDid::Up;
        }
        let ctl = self.fns[src].ctl;
        if ctl & acs::CR != 0 && !self.f.cr_ignored && (!ro || self.f.cr_ignores_ro) { MfdDid::Up } else { MfdDid::Fn(dest) }
    }
}

/// What the MFD checker sees.
#[derive(Clone, Copy, Debug)]
pub enum MfdEv {
    /// A configuration write of Function `g` (raw).
    Wr { g: usize, off: u16, val: u32 },
    /// A configuration read of Function `g` and the data the device returned.
    Rd { g: usize, off: u16, val: u32 },
    /// A Memory Request sent by Function `src`.
    Req { src: usize, addr: u64, at: u8, posted: bool, did: MfdDid },
    /// A Completion for Function `dest` sent by Function `src`.
    Cpl { src: usize, dest: usize, ro: bool, did: MfdDid },
}

/// The reference register file of a Function, built from raw writes (7.7.11, 7.5.1.1).
#[derive(Clone, Debug, Default)]
struct RefFn {
    cmd: u16,
    bar0: u32,
    ctl: u16,
    ecv: u32,
    sta: bool,
}

/// The independent checker of a Multi-Function Device: CXL-AC15 .. AC18 (and CXL-AC9 for the handling of its violations).
#[derive(Debug)]
pub struct MfdChecker {
    pub r: Reporter,
    n: usize,
    fns: Vec<RefFn>,
}

impl MfdChecker {
    pub fn new(n: usize) -> MfdChecker {
        MfdChecker { r: Reporter::new(), n, fns: vec![RefFn::default(); n] }
    }

    pub fn feed_at(&mut self, t: Ps, ev: MfdEv) {
        self.r.now = t;
        self.feed(ev);
    }

    /// Mirror the Command register and BAR of Function `g` (the Upstream Port's function 0 lives in the Type 1 header).
    pub fn set_fn(&mut self, g: usize, cmd: u16, bar0: u32) {
        self.fns[g].cmd = cmd;
        self.fns[g].bar0 = bar0;
    }

    fn cap(&self) -> u16 {
        MFD_CAP | (acs::ECV_SIZE as u16) << 8
    }

    fn owner(&self, a: u64) -> Option<usize> {
        let size = th("CXL-AC15", 3, FN_BAR_SIZE as i64) as u64;
        self.fns.iter().position(|x| x.cmd & 2 != 0 && x.bar0 != 0 && a >= x.bar0 as u64 && a < x.bar0 as u64 + size)
    }

    /// The register value a read of Function `g` at `off` must return (`None`: not judged here).
    pub fn rd(&self, g: usize, off: u16) -> Option<u32> {
        let f = &self.fns[g];
        let has = self.n > 1;
        Some(match off {
            0x04 => f.cmd as u32 | if f.sta { STA_DW } else { 0 },
            0x10 => f.bar0,
            o if o == acs::OFF => {
                if has { 0x0001_000D } else { 0 }
            }
            o if o == acs::OFF + 4 => {
                if has { (self.cap() & (MFD_CAP | 0xFF00)) as u32 | (f.ctl as u32) << 16 } else { 0 }
            }
            o if o == acs::OFF + 8 => {
                if has { f.ecv } else { 0 }
            }
            _ => return None,
        })
    }

    pub fn wr(&mut self, g: usize, off: u16, v: u32) {
        let (has, cap) = (self.n > 1, self.cap());
        let f = &mut self.fns[g];
        match off {
            0x04 => {
                f.cmd = v as u16 & 7;
                if v & STA_DW != 0 {
                    f.sta = false;
                }
            }
            0x10 => f.bar0 = v & !0xFFF,
            o if o == acs::OFF + 4 && has => f.ctl = (v >> 16) as u16 & th("CXL-AC17", 0, (cap & MFD_CAP) as i64) as u16,
            o if o == acs::OFF + 8 && has => {
                let own = if g < 32 { 1u32 << g } else { 0 };
                f.ecv = v & th("CXL-AC17", 1, 0xFF) as u32 & !own;
            }
            _ => {}
        }
    }

    pub fn feed(&mut self, ev: MfdEv) {
        match ev {
            MfdEv::Wr { g, off, val } => self.wr(g, off, val),
            MfdEv::Rd { g, off, val } => {
                let Some(want) = self.rd(g, off) else { return };
                let rule = if off == acs::OFF && self.n == 1 {
                    Rule::AcsSingleFn
                } else if off >= acs::OFF {
                    Rule::AcsMfdRegs
                } else {
                    // Signaled Target Abort belongs to the violation handling, the rest of the Command register to nobody judged here
                    let sta = STA_DW;
                    self.r.chk(Rule::AcsViolation, (want ^ val) & sta == 0, || format!("Status of Function {g}: Signaled Target Abort reads {val:#010x}, expected {want:#010x}"));
                    return;
                };
                self.r.chk(rule, want == val, || format!("configuration read of Function {g} offset {off:#x}: {val:#010x}, the specification's attributes give {want:#010x}"));
            }
            MfdEv::Req { src, addr, at, posted, did } => {
                // the sender that declared a violation sets Signaled Target Abort (6.12.5)
                if let MfdDid::Viol(_) = did {
                    self.fns[src].sta = true;
                }
                let Some((want, gov)) = self.want_req(src, addr, at, posted) else { return };
                if let (MfdDid::Viol(a), MfdDid::Viol(b)) = (want, did) {
                    self.r.chk(Rule::AcsViolation, a == b, || format!("Function {src}: ACS Violation answered with {b:?}, the Completer Abort rule prescribes {a:?}"));
                    return;
                }
                let gov = if matches!(did, MfdDid::Viol(_)) && !matches!(want, MfdDid::Viol(_)) { Rule::AcsMfdReq } else { gov };
                self.r.chk(gov, want == did, || format!("Function {src} request for {addr:#x} (AT={at}, posted={posted}): prescribed {want:?}, the device did {did:?}"));
            }
            MfdEv::Cpl { src, dest, ro, did } => {
                let want = self.want_cpl(src, dest, ro);
                self.r.chk(Rule::AcsMfdCpl, want == did, || format!("Function {src} Completion for Function {dest} (RO={ro}): prescribed {want:?}, the device did {did:?}"));
            }
        }
    }

    /// What Function `src` must do with a Memory Request (`None`: undefined by the specification: the Request targets the Function's own BAR).
    pub fn want_req(&self, src: usize, addr: u64, at: u8, posted: bool) -> Option<(MfdDid, Rule)> {
        let Some(g) = self.owner(addr) else { return Some((MfdDid::Up, Rule::AcsMfdReq)) };
        if g == src {
            return None;
        }
        let ctl = self.fns[src].ctl;
        if ctl & acs::DT != 0 && at as i64 == th("CXL-AC15", 0, 2) {
            return Some((MfdDid::Fn(g), Rule::AcsMfdReq));
        }
        let e = ctl & acs::EG != 0;
        let r = ctl & acs::RR != 0;
        let v = (g < 32 || skip("CXL-AC15", 1)) && self.fns[src].ecv >> g & 1 != 0;
        let viol = MfdDid::Viol(if posted { None } else { Some(th("CXL-AC9", 2, 4) as u8) });
        Some((
            match (e, r, v) {
                (false, false, _) => MfdDid::Fn(g),
                (false, true, _) | (true, true, true) => MfdDid::Up,
                (true, false, true) => viol,
                (true, false, false) | (true, true, false) => MfdDid::Fn(g),
            },
            Rule::AcsMfdReq,
        ))
    }

    pub fn want_cpl(&self, src: usize, dest: usize, ro: bool) -> MfdDid {
        if dest >= self.n {
            return MfdDid::Up;
        }
        if self.fns[src].ctl & acs::CR != 0 && (!ro || skip("CXL-AC16", 0)) { MfdDid::Up } else { MfdDid::Fn(dest) }
    }
}
