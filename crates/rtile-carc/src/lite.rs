// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The "Lite PCIe Configuration Space" of the R-tile in TL Bypass mode (guide 683501 3.3.1: "there is a Lite Transaction Layer still active which interfaces with the
//! application logic through the Hard IP Reconfiguration Interface to access the set of PCIe registers related to the R-Tile Avalon-ST IP"; 3.3.3: "The application can
//! only access PCIe controller registers through the Hard IP Reconfiguration interface"). What the guide says is inside it and is served here, byte by byte (the interface
//! is 8 bits wide):
//!
//! * the Power Management capability (Tbl 45: "Need to write back since it is required to trigger a PCI-PM entry"), at 0x40 (Tbl 18's position of the PM capability):
//!   ID 0x01, PM Capabilities version 3, PMCSR with the writable Power State field;
//! * `TLPBYPASS_ERR_STATUS` (0x1310, Tbl 44, write-1-to-clear: "cfg_ecrc_err_sts [0] ... cfg_rcvr_err_sts [8] ... cfg_uncor_internal_err_sts [19]") and
//!   `TLPBYPASS_ERR_EN` (0x1314, Tbl 43, reset value 1 for every implemented bit: "Enable error indication on serr_out_o ...; when this feature is disabled, the
//!   TLPBYPASS_ERR_STATUS bit associated with an error is not set when the error is detected");
//! * the parity error status register 0x1319 is the shell's (`core::PAR_STATUS_ADDR`).
//!
//! The PCI Express capability and the other capability structures are the application's (Tbl 45), they are not here.

/// The Power Management capability.
pub const PM_CAP: u32 = 0x40;
/// `TLPBYPASS_ERR_STATUS` and `TLPBYPASS_ERR_EN` (Tbl 44 / 43).
pub const ERR_STATUS: u32 = 0x1310;
pub const ERR_EN: u32 = 0x1314;
/// The implemented bits of both registers: `[19:8]` and `[0]` (the guide lists them; `[31:20]` and `[7:1]` are reserved read-only 0).
pub const ERR_MASK: u32 = 0x000f_ff01;

#[derive(Clone, Debug)]
pub struct LiteCfg {
    pmcsr: u16,
    err_en: u32,
    err_st: u32,
}

impl Default for LiteCfg {
    fn default() -> Self {
        LiteCfg { pmcsr: 0, err_en: ERR_MASK, err_st: 0 }
    }
}

impl LiteCfg {
    /// One byte for a `hip_reconfig` byte address (`[15:0]` of the address; a PF other than 0 or a VF reads 0).
    pub fn read(&self, addr: u32) -> u8 {
        if addr >> 16 != 0 {
            return 0;
        }
        let word = |base: u32, v: u32| (v >> (8 * (addr - base))) as u8;
        match addr {
            // PM capability: ID 0x01, next pointer 0 (the application links its own capabilities), PMC 0x0003 (version 3)
            0x40..=0x43 => word(PM_CAP, 0x0003_0001),
            0x44..=0x47 => word(PM_CAP + 4, u32::from(self.pmcsr)),
            0x1310..=0x1313 => word(ERR_STATUS, self.err_st),
            0x1314..=0x1317 => word(ERR_EN, self.err_en),
            _ => 0,
        }
    }

    /// A byte written through the interface.
    pub fn write(&mut self, addr: u32, b: u8) {
        if addr >> 16 != 0 {
            return;
        }
        let sh = |base: u32| 8 * (addr - base);
        match addr {
            0x44 => self.pmcsr = (self.pmcsr & !3) | u16::from(b & 3), // Power State (a D1 / D2 write is the application's business: the guide has no D1 / D2)
            0x1310..=0x1313 => self.err_st &= !((u32::from(b) << sh(ERR_STATUS)) & ERR_MASK), // write 1 to clear
            0x1314..=0x1317 => self.err_en = (self.err_en & !(0xff << sh(ERR_EN))) | (u32::from(b) << sh(ERR_EN) & ERR_MASK),
            _ => {}
        }
    }

    /// An error of the Physical / Link Layer is detected: its `TLPBYPASS_ERR_STATUS` bit is set only when the enable bit is.
    pub fn error(&mut self, bit: u32) {
        let m = (1u32 << bit) & ERR_MASK;
        if self.err_en & m != 0 {
            self.err_st |= m;
        }
    }

    pub fn status(&self) -> u32 {
        self.err_st
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd32(l: &LiteCfg, a: u32) -> u32 {
        (0..4).fold(0u32, |v, k| v | u32::from(l.read(a + k)) << (8 * k))
    }

    #[test]
    fn reset_values_and_write_one_to_clear() {
        let mut l = LiteCfg::default();
        assert_eq!(rd32(&l, ERR_EN), 0x000f_ff01, "every implemented enable bit resets to 1 (Tbl 43)");
        assert_eq!(rd32(&l, ERR_STATUS), 0);
        l.error(15); // cfg_mlf_tlp_err_sts
        l.error(0);
        assert_eq!(rd32(&l, ERR_STATUS), 0x8001);
        l.write(ERR_STATUS + 1, 0x80); // W1C of bit 15
        assert_eq!(rd32(&l, ERR_STATUS), 0x0001);
        l.write(ERR_EN, 0x00); // disable the ECRC error: its status bit is not set any more
        l.write(ERR_STATUS, 0x01);
        l.error(0);
        assert_eq!(rd32(&l, ERR_STATUS), 0);
        l.write(ERR_EN + 3, 0xff);
        assert_eq!(rd32(&l, ERR_EN), 0x000f_ff00, "[31:20] are reserved read-only");
    }

    #[test]
    fn the_pm_capability() {
        let mut l = LiteCfg::default();
        assert_eq!(rd32(&l, PM_CAP), 0x0003_0001);
        l.write(PM_CAP + 4, 0xff);
        assert_eq!(rd32(&l, PM_CAP + 4), 3, "only the Power State field is writable");
        assert_eq!(l.read(0x0004_0040), 0, "no other function");
    }
}
