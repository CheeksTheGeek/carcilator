// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! xHCI register map (xHCI 2.0 chapter 5, extended capabilities chapter 7): offsets, bit positions and the register-space layout of
//! the controller model (a choice of this model: `CAPLENGTH` 0x20, operational registers at 0x20, ports at 0x420, runtime registers
//! at `RTSOFF`, doorbells at `DBOFF`, extended capabilities from `xECP`).

/// Capability registers (5.3), byte offsets from the BAR base.
pub mod cap {
    pub const CAPLENGTH: u64 = 0x00; // 8 bits; HCIVERSION is bits 31:16 of the same dword
    pub const HCSPARAMS1: u64 = 0x04;
    pub const HCSPARAMS2: u64 = 0x08;
    pub const HCSPARAMS3: u64 = 0x0c;
    pub const HCCPARAMS1: u64 = 0x10;
    pub const DBOFF: u64 = 0x14;
    pub const RTSOFF: u64 = 0x18;
    pub const HCCPARAMS2: u64 = 0x1c;
}

/// Operational registers (5.4), offsets from the operational base (= CAPLENGTH).
pub mod op {
    pub const USBCMD: u64 = 0x00;
    pub const USBSTS: u64 = 0x04;
    pub const PAGESIZE: u64 = 0x08;
    pub const DNCTRL: u64 = 0x14;
    pub const CRCR: u64 = 0x18; // 64-bit, two dwords
    pub const DCBAAP: u64 = 0x30; // 64-bit
    pub const CONFIG: u64 = 0x38;
    /// Port register sets start here, 0x10 bytes per port (5.4.8).
    pub const PORT_BASE: u64 = 0x400;
    pub const PORT_STRIDE: u64 = 0x10;
    pub const PORTSC: u64 = 0x0;
    pub const PORTPMSC: u64 = 0x4;
    pub const PORTLI: u64 = 0x8;
    pub const PORTHLPMC: u64 = 0xc;
}

pub mod usbcmd {
    pub const RS: u32 = 1;
    pub const HCRST: u32 = 1 << 1;
    pub const INTE: u32 = 1 << 2;
    pub const HSEE: u32 = 1 << 3;
    pub const LHCRST: u32 = 1 << 7;
    pub const CSS: u32 = 1 << 8;
    pub const CRS: u32 = 1 << 9;
    pub const EWE: u32 = 1 << 10;
}

pub mod usbsts {
    pub const HCH: u32 = 1;
    pub const HSE: u32 = 1 << 2;
    pub const EINT: u32 = 1 << 3;
    pub const PCD: u32 = 1 << 4;
    pub const SSS: u32 = 1 << 8;
    pub const RSS: u32 = 1 << 9;
    pub const SRE: u32 = 1 << 10;
    pub const CNR: u32 = 1 << 11;
    pub const HCE: u32 = 1 << 12;
    /// RW1C bits (5.4.2).
    pub const RW1C: u32 = HSE | EINT | PCD | SRE;
}

pub mod crcr {
    pub const RCS: u64 = 1;
    pub const CS: u64 = 1 << 1;
    pub const CA: u64 = 1 << 2;
    pub const CRR: u64 = 1 << 3;
    pub const PTR_MASK: u64 = !0x3f;
}

/// PORTSC bits (5.4.8).
pub mod portsc {
    pub const CCS: u32 = 1;
    pub const PED: u32 = 1 << 1;
    pub const OCA: u32 = 1 << 3;
    pub const PR: u32 = 1 << 4;
    pub const PLS_SHIFT: u32 = 5;
    pub const PLS_MASK: u32 = 0xf << 5;
    pub const PP: u32 = 1 << 9;
    pub const SPEED_SHIFT: u32 = 10;
    pub const SPEED_MASK: u32 = 0xf << 10;
    pub const PIC_MASK: u32 = 3 << 14;
    pub const LWS: u32 = 1 << 16;
    pub const CSC: u32 = 1 << 17;
    pub const PEC: u32 = 1 << 18;
    pub const WRC: u32 = 1 << 19;
    pub const OCC: u32 = 1 << 20;
    pub const PRC: u32 = 1 << 21;
    pub const PLC: u32 = 1 << 22;
    pub const CEC: u32 = 1 << 23;
    pub const CAS: u32 = 1 << 24;
    pub const WCE: u32 = 1 << 25;
    pub const WDE: u32 = 1 << 26;
    pub const WOE: u32 = 1 << 27;
    pub const DR: u32 = 1 << 30;
    pub const WPR: u32 = 1 << 31;
    /// Write-1-to-clear change bits.
    pub const CHANGE: u32 = CSC | PEC | WRC | OCC | PRC | PLC | CEC;
    /// Link states (PLS, 5.4.8).
    pub const U0: u32 = 0;
    pub const U3: u32 = 3;
    pub const DISABLED: u32 = 4;
    pub const RXDETECT: u32 = 5;
    pub const POLLING: u32 = 7;
    pub const RESUME: u32 = 15;
}

/// Runtime registers (5.5), offsets from RTSOFF.
pub mod rt {
    pub const MFINDEX: u64 = 0x00;
    pub const IR_BASE: u64 = 0x20;
    pub const IR_STRIDE: u64 = 0x20;
    pub const IMAN: u64 = 0x00;
    pub const IMOD: u64 = 0x04;
    pub const ERSTSZ: u64 = 0x08;
    pub const ERSTBA: u64 = 0x10; // 64-bit
    pub const ERDP: u64 = 0x18; // 64-bit
}

pub mod iman {
    pub const IP: u32 = 1;
    pub const IE: u32 = 2;
}

pub mod erdp {
    pub const DESI_MASK: u64 = 7;
    pub const EHB: u64 = 8;
    pub const PTR_MASK: u64 = !0xf;
}

/// Extended capability IDs (7).
pub mod xcap {
    pub const LEGACY: u8 = 1;
    pub const PROTOCOL: u8 = 2;
    pub const DEBUG: u8 = 10;
}

/// USB Legacy Support Capability bits (7.1.1).
pub mod legsup {
    pub const BIOS_OWNED: u32 = 1 << 16;
    pub const OS_OWNED: u32 = 1 << 24;
}

/// Debug Capability register offsets from the capability base (7.6.8).
pub mod dbc {
    pub const DCID: u64 = 0x00;
    pub const DCDB: u64 = 0x04;
    pub const DCERSTSZ: u64 = 0x08;
    pub const DCERSTBA: u64 = 0x10;
    pub const DCERDP: u64 = 0x18;
    pub const DCCTRL: u64 = 0x20;
    pub const DCST: u64 = 0x24;
    pub const DCPORTSC: u64 = 0x28;
    pub const DCCP: u64 = 0x30;
    pub const DCDDI1: u64 = 0x38;
    pub const DCDDI2: u64 = 0x3c;
    pub const SIZE: u64 = 0x40;
}

/// Protocol of a root port (the Supported Protocol capabilities, 7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proto {
    Usb2,
    Usb3,
}

/// Controller configuration (what the capability registers advertise).
#[derive(Clone, Debug)]
pub struct XhciCfg {
    pub max_slots: u8,
    pub max_intrs: u16,
    /// Per root port, in port-number order.
    pub ports: Vec<Proto>,
    /// log2 of the maximum ERST size (HCSPARAMS2.ERST Max).
    pub erst_max: u8,
    /// Scratchpad buffers requested.
    pub scratchpads: u16,
    pub csz64: bool,
    pub ac64: bool,
    pub ist: u8,
}

impl Default for XhciCfg {
    fn default() -> XhciCfg {
        XhciCfg { max_slots: 16, max_intrs: 4, ports: vec![Proto::Usb2, Proto::Usb2, Proto::Usb3, Proto::Usb3], erst_max: 4, scratchpads: 2, csz64: false, ac64: true, ist: 0 }
    }
}

pub const CAPLENGTH_V: u64 = 0x20;
/// HCCPARAMS1.MaxPSASize of the model (5.3.6, Table 5-13): the Primary Stream Array holds 2^(4+1) = 32 Stream Contexts (defined here); PAE is set.
pub const MAX_PSA_SIZE: u8 = 4;
pub const HCIVERSION_V: u32 = 0x0100;
pub const RTSOFF_V: u64 = 0x600;
pub const DBOFF_V: u64 = 0x800;
pub const XECP_OFF: u64 = 0x900;
/// Doorbell register address of device slot `n` (n = 0 is the host controller doorbell).
pub fn doorbell(n: u8) -> u64 {
    DBOFF_V + 4 * u64::from(n)
}
pub fn ir_base(n: u16) -> u64 {
    RTSOFF_V + rt::IR_BASE + rt::IR_STRIDE * u64::from(n)
}
pub fn portsc_off(port: u8) -> u64 {
    CAPLENGTH_V + op::PORT_BASE + op::PORT_STRIDE * u64::from(port - 1) + op::PORTSC
}
pub fn op_off(reg: u64) -> u64 {
    CAPLENGTH_V + reg
}

impl XhciCfg {
    pub fn hcsparams1(&self) -> u32 {
        u32::from(self.max_slots) | (u32::from(self.max_intrs) << 8) | ((self.ports.len() as u32) << 24)
    }
    pub fn hcsparams2(&self) -> u32 {
        let sp = u32::from(self.scratchpads);
        u32::from(self.ist) | (u32::from(self.erst_max) << 4) | ((sp >> 5 & 0x1f) << 21) | ((sp & 0x1f) << 27) | (u32::from(self.scratchpads > 0) << 26)
    }
    pub fn hccparams1(&self) -> u32 {
        u32::from(self.ac64) | (u32::from(self.csz64) << 2) | (1 << 8) | (u32::from(MAX_PSA_SIZE) << 12) | (((XECP_OFF / 4) as u32) << 16)
    }
}

#[cfg(test)]
mod t {
    use super::*;
    #[test]
    fn layout() {
        let c = XhciCfg::default();
        assert_eq!(c.hcsparams1(), 16 | 4 << 8 | 4 << 24);
        assert_eq!(c.hcsparams2() >> 27, 2);
        assert_eq!(portsc_off(1), 0x420);
        assert_eq!(ir_base(0), 0x620);
        assert_eq!(doorbell(3), 0x80c);
        assert_eq!(RTSOFF_V % 32, 0);
    }
}
