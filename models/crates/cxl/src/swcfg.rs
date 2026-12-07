// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io configuration and routing through a single-level switch (CXL 4.0 8.1.5, the Type 1 headers of the Upstream Switch Port and the Downstream Switch Ports): bus numbering
//! (Primary / Secondary / Subordinate Bus Number), the routing of configuration requests by bus number, the routing of memory requests by the Type 1 memory windows
//! (Memory Base / Limit, the 64-bit Prefetchable Memory Base / Limit with the upper 32 bits registers, PCIe 6.0 7.5.1.3.8 to 7.5.1.3.10), of I/O requests by the I/O Base / Limit
//! window (16- and 32-bit I/O addressing, 7.5.1.3.6, 7.5.1.3.11), the Command register gates (I/O Space Enable, Memory Space Enable, Bus Master Enable), BAR 0 of the Upstream
//! Port (where the switch's CXL component registers live), and the Upstream direction: requests and completions received on a Downstream Port go to a peer port, the Upstream
//! Port's BAR or out of the switch, subject to the ACS controls of `swacs`. The HDM decoders of the switch are programmed by memory writes that this routing delivers to the
//! Upstream Port's BAR (`cxl-carc` `swtop`), the decoders of the devices by memory writes forwarded through the Downstream Port windows.
//!
//! Not modelled: the CXL Alternate Memory / Prefetchable / Bus ranges of the DVSEC for Ports (8.1.5.3 to 8.1.5.10; they are decoded only when `Alt Memory and ID Space Enable`
//! of the Port Control Extensions is 1, which firmware keeps 0 in PCIe mode), the ISA Enable and VGA Enable bits of the Bridge Control register, FPB routing, multicast.
//! Defined here: windows of two ports that overlap are resolved in port order (software error in the specification); a 64-bit-format request below 4 GB is not judged
//! (2.2.4.1: the Receiver's behaviour is not specified).
//!
//! Configuration routing (PCIe Base 6.0 7.3.3, written from its description): a Type 0 request to the Upstream Port's bus and Device 0 is for the Upstream Port's own header; a
//! Type 1 request whose bus number equals the Upstream Port's Secondary Bus Number addresses the Downstream Port with that Device Number (its own header); a Type 1 request with
//! a bus number in a Downstream Port's Secondary .. Subordinate range is forwarded on that port, converted to Type 0 when the bus number equals its Secondary Bus Number;
//! anything else is an Unsupported Request (not forwarded).

use crate::report::Reporter;
use crate::rules::Rule;
use crate::swacs::{AcsFaults, AcsRegs, Aer};
use crate::swref::{self, RefPort};
use periph::Ps;

/// A Type 1 header: the registers of 7.5.1.3 the switch models (offset 18h bus numbers; 1Ch I/O Base / Limit and Secondary Status; 20h Memory Base / Limit; 24h to 2Ch Prefetchable
/// Base / Limit and the upper 32 bits; 30h I/O Base / Limit Upper 16 Bits; Command, BAR 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Type1 {
    pub pri: u8,
    pub sec: u8,
    pub sub: u8,
    pub vid: u16,
    pub did: u16,
    /// Command register (offset 04h): bit 0 I/O Space Enable, bit 1 Memory Space Enable, bit 2 Bus Master Enable.
    pub cmd: u16,
    /// This port has a BAR 0 of 64 KB (the Upstream Port: its component registers).
    pub has_bar: bool,
    pub bar0: u32,
    /// Memory Base / Memory Limit (offset 20h / 22h): the upper 12 bits are Address[31:20], the lower 4 bits read zero.
    pub mem_base: u16,
    pub mem_limit: u16,
    /// The I/O window registers are implemented (optional, 7.5.1.3.6); `io32`: 32-bit I/O addressing (the low nibble of I/O Base / Limit reads 1h, the upper 16 bits registers exist).
    pub io_impl: bool,
    pub io32: bool,
    /// I/O Base / I/O Limit (offset 1Ch / 1Dh): bits 7:4 are Address[15:12]; I/O Base / Limit Upper 16 Bits (offset 30h / 32h).
    pub io_base: u8,
    pub io_limit: u8,
    pub io_base_up: u16,
    pub io_limit_up: u16,
    /// The Prefetchable Memory registers are implemented (64-bit: the low nibble reads 1h); Prefetchable Memory Base / Limit (24h / 26h) and the upper 32 bits (28h / 2Ch).
    pub pf_impl: bool,
    pub pf_base: u16,
    pub pf_limit: u16,
    pub pf_base_up: u32,
    pub pf_limit_up: u32,
    /// Secondary Status (offset 1Eh): only bit 11, Signaled Target Abort (RW1C), is modelled.
    pub sec_status: u16,
    /// Bridge Control Register (offset 3Eh, 7.5.1.3.13): bit 0 Parity Error Response Enable, 1 SERR# Enable, 2 ISA Enable, 3 VGA Enable, 4 VGA 16-bit Decode; the other bits read 0.
    pub bridge_ctl: u16,
    /// CXL Extensions DVSEC for Ports (8.1.5, at [`DVSEC_OFF`]): Port Control Extensions (0Ch): bit 2 Alt Memory and ID Space Enable, bit 3 Alt BME (bits 0, 1, 14 are RW and not modelled).
    pub ext_ctl: u16,
    /// Alternate Bus Base / Limit (0Eh / 0Fh), Alternate Memory Base / Limit (10h / 12h), Alternate Prefetchable Memory Base / Limit (14h / 16h) and their upper 32 bits (18h / 1Ch).
    pub alt_bus_base: u8,
    pub alt_bus_limit: u8,
    pub alt_mem_base: u16,
    pub alt_mem_limit: u16,
    pub alt_pf_base: u16,
    pub alt_pf_limit: u16,
    pub alt_pf_base_up: u32,
    pub alt_pf_limit_up: u32,
}

/// Size of BAR 0 of the Upstream Switch Port (component register block, 64 KB), and of a Downstream Port's BAR 0 when it has one.
pub const USP_BAR_SIZE: u64 = 0x1_0000;
/// Secondary Status bit 11: Signaled Target Abort.
pub const STA: u16 = 1 << 11;
/// Offset of the CXL Extensions DVSEC for Ports in a port's configuration space (the last of its extended capabilities); `AER_OFF` the Advanced Error Reporting capability of a Downstream Port.
pub const DVSEC_OFF: u16 = 0x200;
pub const AER_OFF: u16 = 0x140;
/// Bridge Control bits.
pub const BC_ISA: u16 = 4;
pub const BC_VGA: u16 = 8;
pub const BC_VGA16: u16 = 16;
/// Port Control Extensions bits (8.1.5.2).
pub const EXT_ALT_EN: u16 = 4;
pub const EXT_ALT_BME: u16 = 8;
/// The Port Control Extensions bits that are read-write here (Unmask SBR, Unmask Link Disable, Alt Memory and ID Space Enable, Alt BME, Viral Enable); the others are RsvdP, UIO To HDM Enable hardwired 0.
pub const EXT_MASK: u16 = 0x400F;

/// 7.5.1.3.13: the I/O addresses of the VGA registers: 3B0h to 3BBh and 3C0h to 3DFh within a 1 KB alias (10-bit decode) or with Address[15:10] = 0 (16-bit decode), in the first 64 KB.
pub fn vga_io_addr(a: u64, vga16: bool) -> bool {
    let lo = a & 0x3FF;
    a < 0x1_0000 && (!vga16 || a < 0x400) && ((0x3B0..=0x3BB).contains(&lo) || (0x3C0..=0x3DF).contains(&lo))
}

/// 7.5.1.3.13: the ISA I/O addresses (the last 768 bytes of each 1 KB block of the first 64 KB).
pub fn isa_io_addr(a: u64) -> bool {
    a < 0x1_0000 && (a & 0x3FF) >= 0x100
}

/// 7.5.1.3.13: memory accesses 000A_0000h to 000B_FFFFh.
pub fn vga_mem_addr(a: u64) -> bool {
    (0xA_0000..=0xB_FFFF).contains(&a)
}

impl Type1 {
    pub fn read32(&self, off: u16) -> u32 {
        match off {
            0x00 => self.vid as u32 | (self.did as u32) << 16,
            0x08 => 0x0604_0000, // class code PCI-to-PCI bridge, revision 0
            0x04 => self.cmd as u32,
            0x0C => 1 << 16, // header type 1
            0x10 => self.bar0,
            0x18 => self.pri as u32 | (self.sec as u32) << 8 | (self.sub as u32) << 16,
            0x1C => {
                let nib = self.io32 as u32;
                let io = if self.io_impl { (self.io_base as u32 | nib) | (self.io_limit as u32 | nib) << 8 } else { 0 };
                io | (self.sec_status as u32) << 16
            }
            0x20 => self.mem_base as u32 | (self.mem_limit as u32) << 16,
            0x24 => {
                if self.pf_impl { (self.pf_base as u32 | 1) | (self.pf_limit as u32 | 1) << 16 } else { 0 }
            }
            0x28 if self.pf_impl => self.pf_base_up,
            0x2C if self.pf_impl => self.pf_limit_up,
            0x30 => {
                if self.io_impl && self.io32 { self.io_base_up as u32 | (self.io_limit_up as u32) << 16 } else { 0 }
            }
            0x3C => (self.bridge_ctl as u32) << 16,
            o if o == DVSEC_OFF => 0x0001_0023,
            o if o == DVSEC_OFF + 4 => 0x1E98 | 0x028 << 20,
            o if o == DVSEC_OFF + 8 => 0x0003,
            o if o == DVSEC_OFF + 0xC => self.ext_ctl as u32 | (self.alt_bus_base as u32) << 16 | (self.alt_bus_limit as u32) << 24,
            o if o == DVSEC_OFF + 0x10 => self.alt_mem_base as u32 | (self.alt_mem_limit as u32) << 16,
            o if o == DVSEC_OFF + 0x14 => self.alt_pf_base as u32 | (self.alt_pf_limit as u32) << 16,
            o if o == DVSEC_OFF + 0x18 => self.alt_pf_base_up,
            o if o == DVSEC_OFF + 0x1C => self.alt_pf_limit_up,
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32) {
        match off {
            0x04 => self.cmd = v as u16 & 7,
            0x10 if self.has_bar => self.bar0 = v & !(USP_BAR_SIZE as u32 - 1),
            0x18 => {
                self.pri = v as u8;
                self.sec = (v >> 8) as u8;
                self.sub = (v >> 16) as u8;
            }
            0x1C => {
                if self.io_impl {
                    self.io_base = v as u8 & 0xF0;
                    self.io_limit = (v >> 8) as u8 & 0xF0;
                }
                self.sec_status &= !((v >> 16) as u16 & STA);
            }
            0x20 => {
                self.mem_base = v as u16 & 0xFFF0;
                self.mem_limit = (v >> 16) as u16 & 0xFFF0;
            }
            0x24 if self.pf_impl => {
                self.pf_base = v as u16 & 0xFFF0;
                self.pf_limit = (v >> 16) as u16 & 0xFFF0;
            }
            0x28 if self.pf_impl => self.pf_base_up = v,
            0x2C if self.pf_impl => self.pf_limit_up = v,
            0x30 if self.io_impl && self.io32 => {
                self.io_base_up = v as u16;
                self.io_limit_up = (v >> 16) as u16;
            }
            0x3C => self.bridge_ctl = (v >> 16) as u16 & (BC_ISA | BC_VGA | BC_VGA16 | 3),
            o if o == DVSEC_OFF + 0xC => {
                self.ext_ctl = v as u16 & EXT_MASK;
                self.alt_bus_base = (v >> 16) as u8;
                self.alt_bus_limit = (v >> 24) as u8;
            }
            o if o == DVSEC_OFF + 0x10 => {
                self.alt_mem_base = v as u16 & 0xFFF0;
                self.alt_mem_limit = (v >> 16) as u16 & 0xFFF0;
            }
            o if o == DVSEC_OFF + 0x14 => {
                self.alt_pf_base = v as u16 & 0xFFF0;
                self.alt_pf_limit = (v >> 16) as u16 & 0xFFF0;
            }
            o if o == DVSEC_OFF + 0x18 => self.alt_pf_base_up = v,
            o if o == DVSEC_OFF + 0x1C => self.alt_pf_limit_up = v,
            _ => {}
        }
    }

    /// The Alternate Memory window (8.1.5.5, 8.1.5.6: functionally equivalent to Memory Base / Limit).
    pub fn alt_window(&self) -> Option<(u64, u64)> {
        let (b, l) = ((self.alt_mem_base as u64) << 16, ((self.alt_mem_limit as u64) << 16) | 0xF_FFFF);
        (b <= l).then_some((b, l))
    }

    /// The Alternate Prefetchable window (8.1.5.7 to 8.1.5.10: 64 bits, functionally equivalent to the Prefetchable Memory registers).
    pub fn alt_pf_window(&self) -> Option<(u64, u64)> {
        let b = (self.alt_pf_base_up as u64) << 32 | (self.alt_pf_base as u64) << 16;
        let l = (self.alt_pf_limit_up as u64) << 32 | (self.alt_pf_limit as u64) << 16 | 0xF_FFFF;
        (b <= l).then_some((b, l))
    }

    pub fn alt_en(&self) -> bool {
        self.ext_ctl & EXT_ALT_EN != 0
    }

    pub fn alt_bme(&self) -> bool {
        self.ext_ctl & EXT_ALT_BME != 0
    }

    /// `bus` is inside the Alternate Bus Base .. Limit range and the alternate decoders are enabled (8.1.5.4: the alternate bus decoder is disabled when Alt Memory and ID Space Enable is 0).
    pub fn alt_bus_hit(&self, bus: u8) -> bool {
        self.alt_en() && bus >= self.alt_bus_base && bus <= self.alt_bus_limit
    }

    pub fn isa(&self) -> bool {
        self.bridge_ctl & BC_ISA != 0
    }

    pub fn vga(&self) -> bool {
        self.bridge_ctl & BC_VGA != 0
    }

    pub fn vga16(&self) -> bool {
        self.bridge_ctl & BC_VGA16 != 0
    }

    /// BAR 0 hit (the port has a BAR, Memory Space Enable is set and the BAR is assigned).
    pub fn bar_hits(&self, addr: u64) -> bool {
        self.mse() && self.has_bar && self.bar0 != 0 && addr >= self.bar0 as u64 && addr < self.bar0 as u64 + USP_BAR_SIZE
    }

    /// The non-prefetchable memory window the bridge forwards (Memory Base .. Memory Limit with Address[19:0] = 00000h / FFFFFh), if it is not empty.
    pub fn window(&self) -> Option<(u64, u64)> {
        let (b, l) = ((self.mem_base as u64) << 16, ((self.mem_limit as u64) << 16) | 0xF_FFFF);
        (b <= l).then_some((b, l))
    }

    /// The prefetchable window: a 64-bit base and limit.
    pub fn pf_window(&self) -> Option<(u64, u64)> {
        if !self.pf_impl {
            return None;
        }
        let b = (self.pf_base_up as u64) << 32 | (self.pf_base as u64) << 16;
        let l = (self.pf_limit_up as u64) << 32 | (self.pf_limit as u64) << 16 | 0xF_FFFF;
        (b <= l).then_some((b, l))
    }

    /// The I/O window (32-bit I/O addresses).
    pub fn io_window(&self) -> Option<(u64, u64)> {
        if !self.io_impl {
            return None;
        }
        let (ub, ul) = if self.io32 { (self.io_base_up as u64, self.io_limit_up as u64) } else { (0, 0) };
        let b = ub << 16 | (self.io_base as u64) << 8;
        let l = ul << 16 | (self.io_limit as u64) << 8 | 0xFFF;
        (b <= l).then_some((b, l))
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
}

/// Where a configuration request goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CfgRoute {
    /// The Upstream Port's own header.
    Usp,
    /// The header of Downstream Port `i`.
    DspHdr(usize),
    /// Forward on Downstream Port `i`; `true`: converted to a Type 0 request (the target is the device on the port's secondary bus).
    Down(usize, bool),
    /// Unsupported Request.
    Ur,
}

/// Where a memory request from the Upstream Port's link goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemRoute {
    /// BAR 0 of the Upstream Port (the switch's own registers).
    Usp,
    /// Forward on Downstream Port `i`.
    Down(usize),
    /// BAR 0 of Downstream Port `i` (its own function: the request is not forwarded behind its link).
    Dsp(usize),
    /// Claimed by nobody: Unsupported Request (a non-posted request) or dropped (a posted one).
    Ur,
}

/// Where an I/O request from the Upstream Port's link goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoRoute {
    Down(usize),
    Ur,
}

/// What a Downstream Port does with an Upstream TLP it received on its secondary side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpDid {
    /// BAR 0 of the Upstream Port.
    Usp,
    /// BAR 0 of Downstream Port `j` (its own function).
    Dsp(usize),
    /// Routed to the egress of Downstream Port `i` (peer-to-peer, directly).
    Peer(usize),
    /// Forwarded Upstream out of the switch.
    Up,
    /// Unsupported Request: the Completion status sent for a Non-Posted Request (`Some(1)`), nothing for a Posted one (`None`).
    Ur(Option<u8>),
    /// ACS Violation: the Completion status sent for a Non-Posted Request (Completer Abort is 4), nothing for a Posted one.
    Viol(Option<u8>),
}

/// The kind of an Upstream Request a Downstream Port receives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReqKind {
    Mem,
    Io,
    /// A Message with implicit routing to the Root Complex.
    Msg,
}

/// The header fields of a Request that the Header Log of an ACS Violation records (the 8-bit Tag, the length in DWORDs, the First DW Byte Enables / the Message Code, I/O write).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReqHdr {
    pub tag: u8,
    pub len: u16,
    pub fbe: u8,
    pub write: bool,
}

impl Default for ReqHdr {
    fn default() -> ReqHdr {
        ReqHdr { tag: 0, len: 1, fbe: 0xF, write: false }
    }
}

/// A Request received on the secondary side of a Downstream Port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpTlp {
    pub kind: ReqKind,
    pub addr: u64,
    pub at: u8,
    pub rid: u16,
    pub posted: bool,
    /// 4 DW (64-bit address) header format (memory requests).
    pub wide: bool,
    pub hdr: ReqHdr,
}

impl UpTlp {
    pub fn new(kind: ReqKind, addr: u64, at: u8, rid: u16, posted: bool) -> UpTlp {
        UpTlp { kind, addr, at, rid, posted, wide: kind == ReqKind::Mem && addr > u32::MAX as u64, hdr: ReqHdr::default() }
    }
}

/// How a Type 1 header claims a memory address, in the order of the rules that govern it: the Memory Base / Limit window (CXL-SW5), the Prefetchable window (SW7), the
/// Alternate windows of the CXL DVSEC for Ports (SW13), VGA (SW18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MemHit {
    Np,
    Pf,
    Alt,
    Vga,
}

/// How a Type 1 header claims an I/O address: forwarded by its window, forwarded as a VGA address, blocked by ISA Enable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoClaim {
    Window,
    Vga,
    IsaBlocked,
    No,
}

impl IoClaim {
    pub fn claims(self) -> bool {
        matches!(self, IoClaim::Window | IoClaim::Vga)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SwCfgFaults {
    /// The Alternate Memory windows are decoded although Alt Memory and ID Space Enable is 0 (CXL-SW13).
    pub alt_ignore_enable: bool,
    /// The Alternate Memory windows are decoded only when Memory Space Enable is set (CXL-SW13).
    pub alt_needs_mse: bool,
    /// An Alternate window hit is forwarded on the next port (CXL-SW13).
    pub alt_wrong_port: bool,
    /// Address[19:0] of the Alternate Memory limits decode as 00000h (CXL-SW13).
    pub alt_limit_exclusive: bool,
    /// The Alternate Bus range is decoded although Alt Memory and ID Space Enable is 0 (CXL-SW14).
    pub alt_bus_ignore_enable: bool,
    /// The Alternate Bus Limit is exclusive (CXL-SW14).
    pub alt_bus_exclusive: bool,
    /// A request forwarded by the Alternate Bus range is converted to Type 0 (CXL-SW14).
    pub alt_bus_as_type0: bool,
    /// Alt BME does not override Bus Master Enable (CXL-SW15).
    pub alt_bme_ignored: bool,
    /// Alt BME replaces Bus Master Enable for every requester, inside the Alternate Bus range or not (CXL-SW15).
    pub alt_bme_everywhere: bool,
    /// Port Control Extensions bits 2 and 3 cannot be written (CXL-SW16).
    pub alt_ctl_stuck: bool,
    /// The reserved low nibble of the Alternate Memory Base is writable (CXL-SW16).
    pub alt_nibble_rw: bool,
    /// ISA Enable does nothing (CXL-SW17).
    pub isa_ignored: bool,
    /// ISA Enable blocks the first 256 bytes of each 1 KB instead of the last 768 (CXL-SW17).
    pub isa_blocks_low: bool,
    /// ISA Enable does not forward the ISA addresses Upstream from the secondary side (CXL-SW17).
    pub isa_up_ignored: bool,
    /// VGA Enable does nothing (CXL-SW18).
    pub vga_ignored: bool,
    /// VGA forwarding ignores I/O Space Enable and Memory Space Enable (CXL-SW18).
    pub vga_ignores_mse: bool,
    /// VGA 16-bit Decode is ignored: always a 10-bit decode (CXL-SW18).
    pub vga16_ignored: bool,
    /// The VGA 16-bit Decode bit of the Bridge Control register cannot be written (CXL-SW10).
    pub bridge_ctl_stuck: bool,
    /// A request that hits the BAR 0 of a Downstream Port is forwarded behind the port (CXL-SW5).
    pub dsp_bar_forwards: bool,
    /// The Upstream Port of a single-function device has an ACS Extended Capability (CXL-AC18).
    pub usp_acs_present: bool,
    /// Forward a Type 1 request that no Downstream Port's bus range contains on Downstream Port 0 (CXL-SW4).
    pub forward_out_of_range: bool,
    /// Forward a memory request on the Downstream Port after the one whose window contains it (CXL-SW5).
    pub mem_wrong_port: bool,
    /// Forward a memory request that no window contains on Downstream Port 0 (CXL-SW6).
    pub mem_forward_miss: bool,
    /// Prefetchable window: the forwarded port is the next one (CXL-SW7).
    pub pf_wrong_port: bool,
    /// Prefetchable window: Address[19:0] of the limit decode as 00000h, not F FFFFh (CXL-SW7).
    pub pf_limit_exclusive: bool,
    /// Prefetchable window: the upper 32 bits of the address are not decoded, so a request above 4 GB aliases onto a window below (CXL-SW6, a request forwarded that nothing claims).
    pub pf_ignore_upper: bool,
    /// I/O window: the next port (CXL-SW8).
    pub io_wrong_port: bool,
    /// I/O window: Address[11:0] of the limit decode as 000h, not FFFh (CXL-SW8).
    pub io_limit_exclusive: bool,
    /// An I/O request that no window claims goes to port 0 (CXL-SW9).
    pub io_forward_miss: bool,
    /// I/O Space Enable is ignored (CXL-SW9).
    pub io_ignore_iose: bool,
    /// 16-bit I/O addressing without the check of Address[31:16] (CXL-SW9).
    pub io16_alias: bool,
    /// The low nibble of the Prefetchable Base / Limit reads 0 (CXL-SW10).
    pub pf_nibble_zero: bool,
    /// The I/O Base / Limit upper 16 bits registers of a 16-bit-I/O bridge are writable (CXL-SW10).
    pub io_up_writable: bool,
    /// Bus Master Enable is ignored for Upstream requests (CXL-SW11).
    pub bme_ignored: bool,
    /// An Upstream request for a peer is sent Upstream although no ACS control applies (CXL-SW12).
    pub up_misroute: bool,
}

#[derive(Clone, Debug)]
pub struct SwCfg {
    pub usp: Type1,
    pub dsp: Vec<Type1>,
    /// Port Number (Link Capabilities) of each Downstream Port.
    pub ports: Vec<u8>,
    /// ACS Extended Capability of each Downstream Port.
    pub acs: Vec<AcsRegs>,
    /// Advanced Error Reporting capability of each Downstream Port (the ACS Violation logging).
    pub aer: Vec<Aer>,
    pub f: SwCfgFaults,
    pub fa: AcsFaults,
}

impl SwCfg {
    pub fn new(ndsp: usize) -> SwCfg {
        SwCfg::with_ports((1..=ndsp as u8).collect())
    }

    /// A switch whose Downstream Ports have these Port Numbers.
    pub fn with_ports(ports: Vec<u8>) -> SwCfg {
        let hdr = |vid, did, bar| Type1 { vid, did, has_bar: bar, io_impl: true, io32: true, pf_impl: true, ..Default::default() };
        SwCfg {
            usp: hdr(0x1E98, 0x0A00, true),
            dsp: (0..ports.len()).map(|i| hdr(0x1E98, 0x0A10 + i as u16, false)).collect(),
            acs: ports.iter().map(|p| AcsRegs::new(*p)).collect(),
            aer: ports.iter().map(|_| Aer::default()).collect(),
            ports,
            f: SwCfgFaults::default(),
            fa: AcsFaults::default(),
        }
    }

    /// The routing the bus numbers prescribe. `bus` is the bus number of the request, `dev` its Device Number. A Downstream Port also claims the bus numbers of its Alternate Bus
    /// range (8.1.5.3) when both it and the Upstream Port have the alternate decoders enabled: the request is forwarded as a Type 1 request (Figure 9-11).
    pub fn route(&self, type1: bool, bus: u8, dev: u8) -> CfgRoute {
        if !type1 {
            return if bus == self.usp.pri && dev == 0 { CfgRoute::Usp } else { CfgRoute::Ur };
        }
        if bus == self.usp.sec {
            return if (dev as usize) < self.dsp.len() { CfgRoute::DspHdr(dev as usize) } else { CfgRoute::Ur };
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if d.sec != 0 && bus >= d.sec && bus <= d.sub {
                return CfgRoute::Down(i, bus == d.sec);
            }
        }
        let usp_alt = self.usp.alt_bus_hit(bus) || self.f.alt_bus_ignore_enable && bus >= self.usp.alt_bus_base && bus <= self.usp.alt_bus_limit;
        if usp_alt {
            for (i, d) in self.dsp.iter().enumerate() {
                let hi = if self.f.alt_bus_exclusive { bus < d.alt_bus_limit } else { bus <= d.alt_bus_limit };
                let en = d.alt_en() || self.f.alt_bus_ignore_enable;
                if en && bus >= d.alt_bus_base && hi {
                    return CfgRoute::Down(i, self.f.alt_bus_as_type0);
                }
            }
        }
        CfgRoute::Ur
    }

    /// What the switch does (with its fault knob).
    pub fn forward(&self, type1: bool, bus: u8, dev: u8) -> CfgRoute {
        match self.route(type1, bus, dev) {
            CfgRoute::Ur if self.f.forward_out_of_range && type1 && bus != self.usp.sec => CfgRoute::Down(0, false),
            r => r,
        }
    }

    pub(crate) fn in_np(&self, d: &Type1, addr: u64) -> bool {
        d.window().is_some_and(|(b, l)| addr >= b && addr <= l)
    }

    pub(crate) fn in_pf(&self, d: &Type1, addr: u64) -> bool {
        // the bug: a window whose upper 32 bits registers are both 0 is decoded on Address[31:0] only
        let addr = if self.f.pf_ignore_upper && d.pf_base_up == 0 && d.pf_limit_up == 0 { addr & 0xFFFF_FFFF } else { addr };
        // the bug: Address[19:0] of the limit taken as 00000h instead of F FFFFh
        d.pf_window().is_some_and(|(b, l)| addr >= b && addr <= if self.f.pf_limit_exclusive { l & !0xF_FFFF } else { l })
    }

    /// The Alternate Memory or Alternate Prefetchable window contains the address (the fault knob moves the limits' low bits).
    pub(crate) fn in_alt(&self, d: &Type1, addr: u64) -> bool {
        let lim = |l: u64| if self.f.alt_limit_exclusive { l & !0xF_FFFF } else { l };
        d.alt_window().is_some_and(|(b, l)| addr >= b && addr <= lim(l)) || d.alt_pf_window().is_some_and(|(b, l)| addr >= b && addr <= lim(l))
    }

    /// How a Type 1 header claims a memory address: its windows with Memory Space Enable, the Alternate windows when Alt Memory and ID Space Enable is set (regardless of Memory
    /// Space Enable, 8.1.5.2), VGA addresses when VGA Enable and Memory Space Enable are set (7.5.1.3.13).
    pub(crate) fn mem_hit(&self, d: &Type1, addr: u64) -> Option<MemHit> {
        if d.mse() {
            if self.in_np(d, addr) {
                return Some(MemHit::Np);
            }
            if self.in_pf(d, addr) {
                return Some(MemHit::Pf);
            }
        }
        if (d.alt_en() || self.f.alt_ignore_enable) && (d.mse() || !self.f.alt_needs_mse) && self.in_alt(d, addr) {
            return Some(MemHit::Alt);
        }
        if d.vga() && !self.f.vga_ignored && crate::swcfg::vga_mem_addr(addr) && (d.mse() || self.f.vga_ignores_mse) {
            return Some(MemHit::Vga);
        }
        None
    }

    pub(crate) fn in_io(&self, d: &Type1, addr: u64) -> bool {
        let w = if self.f.io16_alias && !d.io32 { d.io_window().map(|(b, l)| (b & 0xFFFF, l & 0xFFFF)) } else { d.io_window() };
        let a = if self.f.io16_alias && !d.io32 { addr & 0xFFFF } else { addr };
        // the bug: Address[11:0] of the limit taken as 000h instead of FFFh
        w.is_some_and(|(b, l)| a >= b && a <= if self.f.io_limit_exclusive { l & !0xFFF } else { l })
    }

    /// How a Type 1 header claims an I/O address coming from its primary side: VGA addresses with VGA Enable (independent of the window and of ISA Enable), the window with
    /// I/O Space Enable unless ISA Enable blocks the address (the last 768 bytes of each 1 KB of the first 64 KB, 7.5.1.3.13). `ungated`: the I/O Space Enable gate is ignored.
    pub(crate) fn io_claim(&self, d: &Type1, a: u64, ungated: bool) -> IoClaim {
        let vga16 = d.vga16() && !self.f.vga16_ignored;
        if d.vga() && !self.f.vga_ignored && crate::swcfg::vga_io_addr(a, vga16) && (d.iose() || ungated || self.f.vga_ignores_mse) {
            return IoClaim::Vga;
        }
        if !(d.iose() || ungated) || !self.in_io(d, a) {
            return IoClaim::No;
        }
        let isa = if self.f.isa_blocks_low { a < 0x1_0000 && (a & 0x3FF) < 0x100 } else { crate::swcfg::isa_io_addr(a) };
        if d.isa() && !self.f.isa_ignored && isa { IoClaim::IsaBlocked } else { IoClaim::Window }
    }

    pub(crate) fn bar_hit(&self, addr: u64) -> bool {
        self.usp.bar_hits(addr)
    }

    /// The routing the memory windows prescribe: the Upstream Port's BAR 0 first, then (inside the Upstream Port's own windows, with Memory Space Enable) the Downstream Port
    /// whose BAR 0 contains the address (its own function), whose non-prefetchable, prefetchable or alternate window or VGA decode claims it.
    pub fn route_mem(&self, addr: u64) -> MemRoute {
        if self.bar_hit(addr) {
            return MemRoute::Usp;
        }
        if self.mem_hit(&self.usp, addr).is_none() {
            return MemRoute::Ur;
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if d.bar_hits(addr) {
                return if self.f.dsp_bar_forwards { MemRoute::Down(i) } else { MemRoute::Dsp(i) };
            }
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if self.mem_hit(d, addr).is_some() {
                return MemRoute::Down(i);
            }
        }
        MemRoute::Ur
    }

    /// What the switch does with a memory request (with its fault knobs).
    pub fn forward_mem(&self, addr: u64) -> MemRoute {
        let n = self.dsp.len();
        let pf_hit = |i: usize| self.in_pf(&self.dsp[i], addr) && !self.in_np(&self.dsp[i], addr);
        let alt_hit = |i: usize| self.mem_hit(&self.dsp[i], addr) == Some(MemHit::Alt);
        match self.route_mem(addr) {
            MemRoute::Down(i) if self.f.mem_wrong_port && !pf_hit(i) && !alt_hit(i) => MemRoute::Down((i + 1) % n),
            MemRoute::Down(i) if self.f.pf_wrong_port && pf_hit(i) => MemRoute::Down((i + 1) % n),
            MemRoute::Down(i) if self.f.alt_wrong_port && alt_hit(i) => MemRoute::Down((i + 1) % n),
            MemRoute::Ur if self.f.mem_forward_miss => MemRoute::Down(0),
            r => r,
        }
    }

    /// The routing the I/O windows prescribe (`ungated`: the I/O Space Enable gates are ignored).
    fn io_route(&self, addr: u32, ungated: bool) -> IoRoute {
        let a = addr as u64;
        if !self.io_claim(&self.usp, a, ungated).claims() {
            return IoRoute::Ur;
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if self.io_claim(d, a, ungated).claims() {
                return IoRoute::Down(i);
            }
        }
        IoRoute::Ur
    }

    pub fn route_io(&self, addr: u32) -> IoRoute {
        self.io_route(addr, false)
    }

    /// What the switch does with an I/O request (with its fault knobs).
    pub fn forward_io(&self, addr: u32) -> IoRoute {
        let n = self.dsp.len();
        match self.io_route(addr, self.f.io_ignore_iose) {
            IoRoute::Down(i) if self.f.io_wrong_port => IoRoute::Down((i + 1) % n),
            IoRoute::Ur if self.f.io_forward_miss => IoRoute::Down(0),
            r => r,
        }
    }

    pub fn read_hdr(&self, r: CfgRoute, off: u16) -> u32 {
        match r {
            CfgRoute::Usp => {
                if off == crate::swref::acs::OFF {
                    // the Upstream Port of a single-function device has no ACS capability (6.12.1.3): the list continues with a Null Extended Capability (7.9.28)
                    if self.f.usp_acs_present { 0x0001_000D | (DVSEC_OFF as u32) << 20 } else { (DVSEC_OFF as u32) << 20 }
                } else {
                    self.usp.read32(off)
                }
            }
            CfgRoute::DspHdr(i) => {
                let d = &self.dsp[i];
                let v = if (crate::swref::acs::OFF..AER_OFF).contains(&off) {
                    self.acs[i].read32(off)
                } else if (AER_OFF..DVSEC_OFF).contains(&off) {
                    self.aer[i].read32(off)
                } else if self.f.io_up_writable && off == 0x30 {
                    d.io_base_up as u32 | (d.io_limit_up as u32) << 16
                } else {
                    d.read32(off)
                };
                if self.f.pf_nibble_zero && off == 0x24 { v & !0x0001_0001 } else { v }
            }
            _ => 0xFFFF_FFFF,
        }
    }

    pub fn write_hdr(&mut self, r: CfgRoute, off: u16, v: u32) {
        match r {
            CfgRoute::Usp => {
                self.usp.write32(off, v);
                self.post_write(None, off, v);
            }
            CfgRoute::DspHdr(i) => {
                if (crate::swref::acs::OFF..AER_OFF).contains(&off) {
                    let fa = self.fa;
                    self.acs[i].write32(off, v, &fa);
                } else if (AER_OFF..DVSEC_OFF).contains(&off) {
                    let fa = self.fa;
                    self.aer[i].write32(off, v, &fa);
                } else {
                    self.dsp[i].write32(off, v);
                    self.post_write(Some(i), off, v);
                    if self.f.io_up_writable && off == 0x30 && !self.dsp[i].io32 {
                        self.dsp[i].io_base_up = v as u16;
                        self.dsp[i].io_limit_up = (v >> 16) as u16;
                    }
                }
            }
            _ => {}
        }
    }

    /// The fault knobs of the register file that act after the write.
    fn post_write(&mut self, port: Option<usize>, off: u16, v: u32) {
        let f = self.f;
        let t = match port {
            None => &mut self.usp,
            Some(i) => &mut self.dsp[i],
        };
        if f.alt_ctl_stuck && off == DVSEC_OFF + 0xC {
            t.ext_ctl &= !(EXT_ALT_EN | EXT_ALT_BME);
        }
        if f.alt_nibble_rw && off == DVSEC_OFF + 0x10 {
            t.alt_mem_base |= v as u16 & 0xF;
        }
        if f.bridge_ctl_stuck && off == 0x3C {
            t.bridge_ctl &= !BC_VGA16;
        }
    }
}

/// What the checker sees: the requests arriving at the Upstream Port and what the switch did, the TLPs arriving at a Downstream Port and what the switch did, and the
/// configuration writes and read data of the Type 1 headers, ACS and AER capabilities and the CXL DVSEC for Ports.
#[derive(Clone, Copy, Debug)]
pub enum SwCfgEv {
    /// The registers of the Upstream Port (`None`) or of Downstream Port `i` as decoded state (back-compatible: the checker converts it, applying no mask).
    Program(Option<usize>, Type1),
    /// A configuration write of a register DWORD (raw): the Type 1 header (offset below 100h), the ACS capability (100h), the AER capability (140h) or the DVSEC for Ports (200h).
    Wr { port: Option<usize>, off: u16, val: u32 },
    /// A configuration read of a register DWORD and the data the switch returned.
    Rd { port: Option<usize>, off: u16, val: u32 },
    /// A configuration request and the routing the switch applied.
    Req { type1: bool, bus: u8, dev: u8, did: CfgRoute },
    /// A memory request arrived on the Upstream Port's link and the switch did this with it.
    MemReq { addr: u64, did: MemRoute },
    /// The same with the header format: `wide` is the 64-bit address format (4 DW header).
    MemReqF { addr: u64, wide: bool, did: MemRoute },
    /// An I/O request arrived on the Upstream Port's link.
    IoReq { addr: u32, did: IoRoute },
    /// A Request (memory or I/O) received on the secondary side of Downstream Port `ingress`: its Requester ID, Address Type, whether it is Posted, and what the switch did.
    UpReq { ingress: usize, io: bool, addr: u64, at: u8, rid: u16, posted: bool, did: UpDid },
    /// The same for a Request of any kind (Memory, I/O, Message) with its header fields (for the Header Log of an ACS Violation).
    UpTlpEv { ingress: usize, t: UpTlp, did: UpDid },
    /// A Completion received on the secondary side of Downstream Port `ingress` for the Requester `dest`, its Relaxed Ordering bit, and what the switch did.
    UpCpl { ingress: usize, dest: u16, ro: bool, did: UpDid },
}

/// The reply an independent reference must give for an event: `Code` is `class | port << 8 | status << 16 | type0 << 24` (class 0 reject / Unsupported Request, 1 the Upstream
/// Port, 2 forward / peer on port `port`, 3 Upstream, 4 ACS Violation, 5 the header of Downstream Port `port`, 6 the BAR of Downstream Port `port`; `status` the Completion status
/// sent or 0xFF none) or, for a configuration read, the register value; `Undefined`: the specification leaves the handling undefined; `Skip`: not judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exp {
    Code(u32),
    Undefined,
    Skip,
}

#[derive(Debug)]
pub struct SwCfgChecker {
    pub r: Reporter,
    usp: RefPort,
    dsp: Vec<RefPort>,
}

impl SwCfgChecker {
    pub fn new(ndsp: usize) -> SwCfgChecker {
        SwCfgChecker::with_ports((1..=ndsp as u8).collect())
    }

    pub fn with_ports(ports: Vec<u8>) -> SwCfgChecker {
        SwCfgChecker { r: Reporter::new(), usp: RefPort::usp(), dsp: ports.into_iter().map(RefPort::dsp).collect() }
    }

    /// The reference register file of a port (tests adjust what the switch implements, e.g. a 16-bit I/O bridge).
    pub fn port_mut(&mut self, port: Option<usize>) -> &mut RefPort {
        match port {
            None => &mut self.usp,
            Some(i) => &mut self.dsp[i],
        }
    }

    /// The reference register file of a port.
    pub fn port(&self, port: Option<usize>) -> &RefPort {
        match port {
            None => &self.usp,
            Some(i) => &self.dsp[i],
        }
    }

    /// What an independent reference (the SystemVerilog `cxl_swdec`) must answer for this event, in the reply encoding of `Exp` (call it BEFORE `feed`: a Read expects the
    /// register state before this event, a violation sets Signaled Target Abort and the AER log after it).
    pub fn want_code(&self, ev: &SwCfgEv) -> Exp {
        let class = |c: u32, port: usize, status: Option<u8>, t0: bool| Exp::Code(c | (port as u32) << 8 | (status.unwrap_or(0xFF) as u32) << 16 | (t0 as u32) << 24);
        let up = |d: UpDid| match d {
            UpDid::Usp => class(1, 0, None, false),
            UpDid::Peer(j) => class(2, j, None, false),
            UpDid::Up => class(3, 0, None, false),
            UpDid::Ur(s) => class(0, 0, s, false),
            UpDid::Viol(s) => class(4, 0, s, false),
            UpDid::Dsp(j) => class(6, j, None, false),
        };
        match *ev {
            SwCfgEv::MemReqF { addr, wide, .. } => match swref::want_mem_down(&self.usp, &self.dsp, addr, wide) {
                None => Exp::Undefined,
                Some((MemRoute::Usp, _)) => class(1, 0, None, false),
                Some((MemRoute::Down(i), _)) => class(2, i, None, false),
                Some((MemRoute::Dsp(i), _)) => class(6, i, None, false),
                Some((MemRoute::Ur, _)) => class(0, 0, None, false),
            },
            SwCfgEv::IoReq { addr, .. } => match swref::want_io_down(&self.usp, &self.dsp, addr).0 {
                IoRoute::Down(i) => class(2, i, None, false),
                IoRoute::Ur => class(0, 0, None, false),
            },
            SwCfgEv::Req { type1, bus, dev, .. } => match swref::want_cfg(&self.usp, &self.dsp, type1, bus, dev) {
                CfgRoute::Usp => class(1, 0, None, false),
                CfgRoute::DspHdr(i) => class(5, i, None, false),
                CfgRoute::Down(i, t0) => class(2, i, None, t0),
                CfgRoute::Ur => class(0, 0, None, false),
            },
            SwCfgEv::UpReq { ingress, io, addr, at, rid, posted, .. } => swref::want_up_req(&self.usp, &self.dsp, ingress, io, addr, at, rid, posted).map_or(Exp::Undefined, |w| up(w.0)),
            SwCfgEv::UpTlpEv { ingress, t, .. } => swref::want_up_tlp(&self.usp, &self.dsp, ingress, &t).map_or(Exp::Undefined, |w| up(w.0)),
            SwCfgEv::UpCpl { ingress, dest, ro, .. } => swref::want_up_cpl(&self.dsp, ingress, dest, ro).map_or(Exp::Undefined, |w| up(w.0)),
            SwCfgEv::Rd { port, off, .. } => {
                let p = self.port(port);
                p.rd(off).filter(|_| Self::judged(off)).map_or(Exp::Skip, |v| Exp::Code(v & p.rd_mask(off) & Self::read_mask(off)))
            }
            _ => Exp::Skip,
        }
    }

    /// The register offsets whose reads are judged.
    fn judged(off: u16) -> bool {
        off >= swref::acs::OFF || matches!(off, 0x1C | 0x20 | 0x24 | 0x28 | 0x2C | 0x30 | 0x3C)
    }

    /// The bits of a register DWORD that a read compares (the status half of the DVSEC's second DWORD, the Interrupt Line / Pin of Bridge Control).
    fn read_mask(off: u16) -> u32 {
        match off {
            0x3C => 0xFFFF_0000,
            o if o == DVSEC_OFF + 8 => 0x0000_FFFF,
            _ => u32::MAX,
        }
    }

    /// Feed an event observed at time `t` (ps): violations carry this time.
    pub fn feed_at(&mut self, t: Ps, ev: SwCfgEv) {
        self.r.now = t;
        self.feed(ev);
    }

    pub fn feed(&mut self, ev: SwCfgEv) {
        match ev {
            SwCfgEv::Program(None, t) => self.usp = RefPort::from_type1(&t, 0),
            SwCfgEv::Program(Some(i), t) => {
                let n = self.dsp[i].number;
                let acs = (self.dsp[i].acs_cap, self.dsp[i].acs_ctl, self.dsp[i].ecv);
                self.dsp[i] = RefPort::from_type1(&t, n);
                (self.dsp[i].acs_cap, self.dsp[i].acs_ctl, self.dsp[i].ecv) = acs;
            }
            SwCfgEv::Wr { port, off, val } => self.port_mut(port).wr(off, val),
            SwCfgEv::Rd { port, off, val } => self.check_rd(port, off, val),
            SwCfgEv::MemReq { addr, did } => self.feed(SwCfgEv::MemReqF { addr, wide: addr > u32::MAX as u64, did }),
            SwCfgEv::MemReqF { addr, wide, did } => {
                if let Some((want, gov)) = swref::want_mem_down(&self.usp, &self.dsp, addr, wide) {
                    self.r.chk(gov, want == did, || format!("memory request for {addr:#x}: the Type 1 windows prescribe {want:?}, the switch did {did:?}"));
                }
            }
            SwCfgEv::IoReq { addr, did } => {
                let (want, gov) = swref::want_io_down(&self.usp, &self.dsp, addr);
                self.r.chk(gov, want == did, || format!("I/O request for {addr:#x}: the I/O windows prescribe {want:?}, the switch did {did:?}"));
            }
            SwCfgEv::Req { type1, bus, dev, did } => {
                let (want, gov) = swref::want_cfg_rule(&self.usp, &self.dsp, type1, bus, dev);
                self.r.chk(gov, want == did, || format!("configuration request (Type {}) to bus {bus} device {dev}: the bus numbers prescribe {want:?}, the switch did {did:?}", type1 as u8));
            }
            SwCfgEv::UpReq { ingress, io, addr, at, rid, posted, did } => {
                let t = UpTlp::new(if io { ReqKind::Io } else { ReqKind::Mem }, addr, at, rid, posted);
                self.feed(SwCfgEv::UpTlpEv { ingress, t, did });
            }
            SwCfgEv::UpTlpEv { ingress, t, did } => {
                // what the port that declared a violation does: Signaled Target Abort and the AER log (a switch that missed a violation sets nothing, and that is the missed rule's finding)
                if let UpDid::Viol(_) = did {
                    self.dsp[ingress].sta = true;
                    self.dsp[ingress].aer.log(t.posted, swref::ref_header(&t));
                }
                if let Some((want, gov)) = swref::want_up_tlp(&self.usp, &self.dsp, ingress, &t) {
                    let (rid, addr) = (t.rid, t.addr);
                    self.judge_up(ingress, Some(&t), gov, want, did, || format!("Upstream {:?} request from {rid:#06x} for {addr:#x} (AT={}, posted={}) at Downstream Port {ingress}", t.kind, t.at, t.posted));
                }
            }
            SwCfgEv::UpCpl { ingress, dest, ro, did } => {
                if let Some((want, gov)) = swref::want_up_cpl(&self.dsp, ingress, dest, ro) {
                    self.judge_up(ingress, None, gov, want, did, || format!("Upstream completion for {dest:#06x} (RO={ro}) at Downstream Port {ingress}"));
                }
            }
        }
    }

    /// Compare what the switch did with an Upstream TLP with the prescription. A violation the switch recognised but handled wrongly (wrong status, none) is CXL-AC9, a TLP
    /// that should have been rejected for Bus Master Enable but was answered with the wrong status is CXL-SW11 (CXL-SW15 when Alt BME decides).
    fn judge_up(&mut self, ingress: usize, t: Option<&UpTlp>, gov: Rule, want: UpDid, did: UpDid, what: impl FnOnce() -> String) {
        let same_kind = std::mem::discriminant(&want) == std::mem::discriminant(&did);
        if same_kind && let (UpDid::Viol(a), UpDid::Viol(b)) = (want, did) {
            self.r.chk(Rule::AcsViolation, a == b, || format!("{}: ACS Violation answered with {b:?}, the Completer Abort rule prescribes {a:?}", what()));
            return;
        }
        let (io, msg) = t.map_or((false, false), |t| (t.kind == ReqKind::Io, t.kind == ReqKind::Msg));
        // a violation the prescription does not have: the control whose test fired is the one enabled (Source Validation, Translation Blocking, I/O Request Blocking, the Memory Target Access blocks, Egress Control)
        let mut gov = if matches!(did, UpDid::Viol(_)) && !matches!(want, UpDid::Viol(_)) && gov != Rule::AcsDirectTrans { swref::spurious_violation(&self.dsp[ingress], io, msg).unwrap_or(gov) } else { gov };
        // a request the switch rejected although the prescription lets it pass, with the alternate decoders enabled: Alt BME is the rule that failed (a plain Bus Master Enable fault never rejects)
        if matches!(did, UpDid::Ur(_)) && !matches!(want, UpDid::Ur(_)) && t.is_some() && !msg && self.dsp[ingress].alt_enabled() {
            gov = Rule::SwAltBme;
        }
        self.r.chk(gov, want == did, || format!("{}: prescribed {want:?}, the switch did {did:?}", what()));
    }

    fn check_rd(&mut self, port: Option<usize>, off: u16, val: u32) {
        let p = self.port_mut(port).clone();
        let Some(want) = p.rd(off) else { return };
        let mut mask = p.rd_mask(off) & Self::read_mask(off);
        let rule = if off == swref::acs::OFF {
            if p.acs_cap == 0 { Rule::AcsSingleFn } else { Rule::AcsRegs }
        } else if off > swref::acs::OFF && off < AER_OFF {
            Rule::AcsRegs
        } else if (AER_OFF..DVSEC_OFF).contains(&off) {
            // the rule of the last thing that changed the register: the logging of a violation (status bits: AC19, First Error Pointer and Header Log: AC20) or a configuration write / reset (AC21)
            match p.aer_prov(off) {
                Some(swref::Prov::Log) if matches!(off - AER_OFF, 4 | 0x10) => Rule::AerStatus,
                Some(swref::Prov::Log) => Rule::AerHeader,
                _ => Rule::AerRegs,
            }
        } else if off >= DVSEC_OFF {
            Rule::SwAltRegs
        } else if off == 0x1C {
            // the I/O window bits are register behaviour, Signaled Target Abort belongs to the ACS Violation rule
            let sta = 1u32 << 27;
            self.r.chk(Rule::AcsViolation, (want ^ val) & sta == 0, || format!("Secondary Status of {port:?}: Signaled Target Abort reads {val:#010x}, expected {want:#010x}"));
            mask &= !sta;
            Rule::SwWinRegs
        } else if matches!(off, 0x20 | 0x24 | 0x28 | 0x2C | 0x30 | 0x3C) {
            Rule::SwWinRegs
        } else {
            return;
        };
        self.r.chk(rule, (want ^ val) & mask == 0, || format!("configuration read of {port:?} offset {off:#x}: {val:#010x}, the specification's attributes give {want:#010x}"));
    }
}
