// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The bridge register file behind the AXI4-Lite control port (PG194 v3.0 "Memory Map", Tables 12-36), Endpoint configuration.
//! Pure state, no clock: the shell calls [`Regs::read`] / [`Regs::write`] for a 32-bit access at a register offset and [`Regs::raise`] for a cause.

use crate::fault::{self, Fault};

/// The interrupt causes of the Interrupt Decode register (Table 16) an Endpoint can raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    LinkDown,
    HotReset,
    /// Slave Unsupported Request (a completion with status UR).
    SlvUr,
    /// Slave Unexpected Completion.
    SlvUc,
    /// Slave Error Poison (EP set in a completion).
    SlvEp,
    /// Slave Completer Abort.
    SlvCa,
    /// Slave Illegal Burst.
    SlvIb,
    MstDecerr,
    MstSlverr,
}

impl Cause {
    pub fn bit(self) -> u32 {
        1 << match self {
            Cause::LinkDown => 0,
            Cause::HotReset => 3,
            Cause::SlvUr => 20,
            Cause::SlvUc => 21,
            Cause::SlvEp => 23,
            Cause::SlvCa => 24,
            Cause::SlvIb => 25,
            Cause::MstDecerr => 26,
            Cause::MstSlverr => 27,
        }
    }
}

/// Bits of Interrupt Decode that exist on an Endpoint (Table 16, "Only applicable to Root Port cores" bits left out).
pub const DECODE_EP: u32 = 1 | 1 << 3 | 0x0fb0_0000;
/// Bits of Interrupt Mask an Endpoint can write (Table 17: "Only writable for EP configurations" / RW without a Root Port note).
pub const MASK_EP: u32 = 1 | 1 << 3 | 1 << 20 | 1 << 21 | 1 << 23 | 1 << 24 | 1 << 25 | 1 << 26 | 1 << 27;

pub const OFF_INFO: u32 = 0x130;
pub const OFF_STATUS: u32 = 0x134;
pub const OFF_DECODE: u32 = 0x138;
pub const OFF_MASK: u32 = 0x13c;
pub const OFF_BUS: u32 = 0x140;
pub const OFF_PHY: u32 = 0x144;
pub const OFF_CFGCTL: u32 = 0x168;
pub const OFF_VSEC_CAP2: u32 = 0x200;
pub const OFF_VSEC_HDR2: u32 = 0x204;
pub const OFF_XLAT: u32 = 0x208;

/// What the registers report about the link and the function (from the PCIe block).
#[derive(Clone, Copy, Debug, Default)]
pub struct LinkInfo {
    pub up: bool,
    /// Current link rate 1..=3 (2.5, 5, 8 GT/s).
    pub speed: u32,
    /// Current link width in lanes.
    pub width: u32,
    pub bus: u8,
    pub device: u8,
    /// LTSSM state encoding of the block (6 bits are reported).
    pub ltssm: u8,
}

#[derive(Clone, Debug)]
pub struct Regs {
    pub gen2: bool,
    pub gen3: bool,
    pub decode: u32,
    pub mask: u32,
    pub global_disable: bool,
    /// AXIBAR2PCIEBAR_n as the registers hold them (n = 0..axibar_num).
    pub xlat: Vec<u64>,
    /// Number of translation registers pairs that exist.
    cfgctl_pulse: u32,
    was_up: bool,
    fault: Fault,
}

impl Regs {
    pub fn new(gen2: bool, gen3: bool, xlat: Vec<u64>) -> Regs {
        Regs { gen2, gen3, decode: 0, mask: 0, global_disable: false, xlat, cfgctl_pulse: 0, was_up: false, fault: fault::current() }
    }

    pub fn raise(&mut self, c: Cause) {
        self.decode |= c.bit();
    }

    /// Link state seen at one clock: Link Down is raised on a 1 -> 0 transition only ("Not asserted unless link-up had previously been seen").
    pub fn note_link(&mut self, up: bool) {
        if self.was_up && !up {
            self.raise(Cause::LinkDown);
        }
        self.was_up = up;
    }

    /// `interrupt_out` (Table 3, Table 15 bit 8).
    pub fn interrupt_out(&self) -> bool {
        let f = self.fault;
        (!self.global_disable || f == Fault::GlobalDisableIgnored) && self.decode & (if f == Fault::IntOutUnmasked { u32::MAX } else { self.mask }) != 0
    }

    /// One `axi_aclk` edge: the Configuration Control pulse bits fall back to 0.
    pub fn tick(&mut self) {
        if self.fault != Fault::CfgCtlSticky {
            self.cfgctl_pulse = 0;
        }
    }

    /// The `(uncorrectable, correctable)` internal-error pulses the Configuration Control register is driving this cycle.
    pub fn cfg_ctl_pulses(&self) -> (bool, bool) {
        (self.cfgctl_pulse & 1 != 0, self.cfgctl_pulse & 2 != 0)
    }

    pub fn read(&self, off: u32, link: LinkInfo, cfg_header: &dyn Fn(u32) -> u32) -> u32 {
        let o = off & !3;
        match o {
            0x000..=0x0ff => cfg_header(o),
            OFF_INFO => {
                let v = u32::from(self.gen2) | u32::from(self.gen3) << 3;
                if self.fault == Fault::InfoReserved { v | 1 << 4 } else { v }
            }
            OFF_STATUS => u32::from(self.global_disable) << 8,
            OFF_DECODE => self.decode & DECODE_EP,
            OFF_MASK => self.mask,
            OFF_BUS => u32::from(link.device & 0x1f) << 3 | u32::from(link.bus) << if self.fault == Fault::BusNumber { 16 } else { 8 },
            OFF_PHY => phy(link, self.gen3) | if self.fault == Fault::PhyLinkUp { 1 << 11 } else { 0 },
            OFF_CFGCTL => self.cfgctl_pulse,
            OFF_VSEC_CAP2 => (if self.fault == Fault::VsecWrongId { 0x000a } else { 0x000b }) | 1 << 16,
            OFF_VSEC_HDR2 => 0x038 << 20,
            0x208..=0x234 => {
                let n = ((o - OFF_XLAT) / 8) as usize;
                let swap = self.fault == Fault::XlatSwapped;
                match self.xlat.get(n) {
                    Some(v) if (o & 4 == 0) != swap => (v >> 32) as u32,
                    Some(v) => *v as u32,
                    None => 0,
                }
            }
            _ if self.fault == Fault::ReservedReadsNonZero && o == 0x180 => 0x5a5a_5a5a,
            _ => 0,
        }
    }

    pub fn write(&mut self, off: u32, v: u32) {
        let o = off & !3;
        match o {
            OFF_STATUS => self.global_disable = v & 0x100 != 0,
            OFF_DECODE => {
                if self.fault != Fault::DecodeNoClear {
                    self.decode &= !(v & DECODE_EP);
                }
            }
            OFF_MASK => self.mask = v & if self.fault == Fault::MaskAll { u32::MAX } else { MASK_EP },
            OFF_CFGCTL => self.cfgctl_pulse = v & 3,
            0x208..=0x234 => {
                let n = ((o - OFF_XLAT) / 8) as usize;
                if let Some(r) = self.xlat.get_mut(n) {
                    if o & 4 == 0 {
                        *r = *r & 0xffff_ffff | u64::from(v) << 32;
                    } else {
                        *r = *r & !0xffff_ffff | u64::from(v);
                    }
                }
            }
            // the configuration header, Bridge Info, Bus Location, PHY Status, VSEC and everything unmapped: no effect
            _ => {}
        }
    }
}

/// PHY Status/Control (Table 19).
pub fn phy(link: LinkInfo, gen3_capable: bool) -> u32 {
    let _ = gen3_capable;
    let w = match link.width {
        0 | 1 => 0,
        2 => 1,
        4 => 2,
        _ => 3,
    };
    u32::from(link.speed == 2) | w << 1 | u32::from(link.ltssm & 0x3f) << 3 | u32::from(link.up) << 11 | u32::from(link.speed >= 3) << 12 | u32::from(link.width == 16) << 13
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_mask_constant() {
        assert_eq!(DECODE_EP, 1 | 1 << 3 | 0x0fb0_0000);
        assert_eq!(DECODE_EP & 1 << 22, 0);
    }
}
