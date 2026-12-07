// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The "Lite PCIe Configuration Space" behind the Hard IP reconfiguration interface of both tiles in TL / TLP Bypass mode (R-tile guide 683501 3.3.3, F-tile 683140 3.3.3: "The majority of
//! the PCIe standard capability structures are implemented in the application logic outside of the R-Tile Avalon-ST IP. However, the following PCIe capability structures are still
//! implemented inside": the Power Management capability, a portion of the PCI Express capability (the Link registers), the Secondary PCI Express, Data Link Feature, Physical Layer 16.0 / 32.0 GT/s
//! and Lane Margining extended capabilities and the Advanced Error Reporting capability; Tbl 45: "Capability Registers to be Updated by the Application Logic via the Hard IP Reconfiguration
//! Interface": Power Management ("Need to write back since it is required to trigger a PCI-PM entry"), PCI Express ("Write-back is required"), Secondary PCI Express, Data Link Feature, Physical
//! Layer 16.0 GT/s, Lane Margining ("device specific"), Advanced Error Reporting ("Write-back to error status registers is required for TL Bypass")), plus `TLPBYPASS_ERR_EN` /
//! `TLPBYPASS_ERR_STATUS` (R-tile Tbl 43 / 44, F-tile Tbl 42 / 43).
//!
//! `[I]` The guides give neither the register offsets of the Lite space (the "Configuration Space Registers" chapter is a separate document) nor the effect of a write-back: the model puts
//! the structures at the offsets of the inner core's configuration space (Power Management 0x40, PCI Express 0x60, Advanced Error Reporting 0x100: `docs/design/rtile-shell.md` RS20) and gives
//! each write-back its effect from PCIe Base 6.0: the Power State of the PMCSR (7.5.2.2), the Link Control of a Downstream port (Link Disable and Retrain Link, 7.5.3.7: reserved in an Upstream
//! port), the write-1-to-clear error status registers of AER (7.8.4) which the IP sets itself when it drops a malformed TLP or detects an ECRC error.

pub use pcie4_axis::bypass::lite::*;
/// `TLPBYPASS_ERR_STATUS` and `TLPBYPASS_ERR_EN` (R-tile Tbl 44 / 43: 0x1310 / 0x1314; F-tile Tbl 43 / 42: 0x104190 / 0x104194).
pub const ERR_STATUS: u32 = 0x1310;
pub const ERR_EN: u32 = 0x1314;
pub const P_ERR_STATUS: u32 = 0x10_4190;
pub const P_ERR_EN: u32 = 0x10_4194;
/// The implemented bits of both registers: `[19:8]` and `[0]` (the guide lists them; `[31:20]` and `[7:1]` are reserved read-only 0).
pub const ERR_MASK: u32 = 0x000f_ff01;
/// `coreclkout_hip` cycles the link takes to retrain after Retrain Link (Link Status bit 11 high meanwhile) `[I]`.
pub const RETRAIN_CYCLES: u32 = 200;

#[derive(Clone, Debug)]
pub struct LiteCfg {
    pmcsr: u16,
    err_en: u32,
    err_st: u32,
    /// The byte addresses of `TLPBYPASS_ERR_STATUS` and `TLPBYPASS_ERR_EN` (the tile's).
    st_addr: u32,
    en_addr: u32,
    /// A Downstream port: Link Disable and Retrain Link act (they are reserved in an Upstream port).
    downstream: bool,
    lnk_ctl: u16,
    /// Link Status: current speed (Gen4 = 4), negotiated width, DL Layer active.
    lnk_speed: u8,
    lnk_width: u8,
    dl_active: bool,
    retrain: u32,
    retrain_req: bool,
    ue_st: u32,
    ue_mask: u32,
    ue_sev: u32,
    ce_st: u32,
    ce_mask: u32,
    aer_ctl: u32,
    hdr_log: [u32; 4],
    ext: Vec<u8>,
    /// Bytes the application wrote through the interface (a count for the run summary).
    pub writes: u64,
}

impl Default for LiteCfg {
    fn default() -> Self {
        LiteCfg::new(ERR_STATUS, ERR_EN)
    }
}

impl LiteCfg {
    pub fn new(st_addr: u32, en_addr: u32) -> LiteCfg {
        LiteCfg {
            pmcsr: 0,
            err_en: ERR_MASK,
            err_st: 0,
            st_addr,
            en_addr,
            downstream: false,
            lnk_ctl: 0,
            lnk_speed: 4,
            lnk_width: 8,
            dl_active: false,
            retrain: 0,
            retrain_req: false,
            ue_st: 0,
            ue_mask: 0,
            ue_sev: 0x0006_2030,
            ce_st: 0,
            ce_mask: 0x0000_2000,
            aer_ctl: 0x0000_00a0,
            hdr_log: [0; 4],
            ext: vec![0; (EXT_HI - EXT_LO) as usize],
            writes: 0,
        }
    }

    /// A Downstream port's Lite space (Link Disable / Retrain Link act).
    pub fn downstream(mut self) -> LiteCfg {
        self.downstream = true;
        self
    }

    /// The link the Link Status register reports.
    pub fn set_link(&mut self, speed: u8, width: u8, dl_active: bool) {
        self.lnk_speed = speed;
        self.lnk_width = width;
        self.dl_active = dl_active;
    }

    /// One byte for a `hip_reconfig` byte address (anything else, a PF other than 0 or a VF included, reads 0).
    pub fn read(&self, addr: u32) -> u8 {
        let word = |base: u32, v: u32| (v >> (8 * (addr - base))) as u8;
        let within = |base: u32, n: u32| (base..base + n).contains(&addr);
        if within(PM_CAP, 4) {
            return word(PM_CAP, 0x0003_0001); // ID 0x01, next pointer 0 (the application links its own capabilities), PMC 0x0003 (version 3)
        }
        if within(PM_CAP + 4, 4) {
            return word(PM_CAP + 4, u32::from(self.pmcsr));
        }
        if within(LNK_CAP, 4) {
            // Maximum Link Speed (Gen4), Maximum Link Width, ASPM support none, Port Number 0
            return word(LNK_CAP, 4 | u32::from(self.lnk_width) << 4);
        }
        if within(LNK_CTL, 2) {
            return word(LNK_CTL, u32::from(self.lnk_ctl));
        }
        if within(LNK_STS, 2) {
            let st = u32::from(self.lnk_speed) | u32::from(self.lnk_width) << 4 | u32::from(self.retrain > 0) << 11 | u32::from(self.dl_active) << 13;
            return word(LNK_STS, st);
        }
        if within(AER_CAP, 4) {
            return word(AER_CAP, 0x0002_0001);
        }
        for (reg, v) in [(AER_UE_STATUS, self.ue_st), (AER_UE_MASK, self.ue_mask), (AER_UE_SEV, self.ue_sev), (AER_CE_STATUS, self.ce_st), (AER_CE_MASK, self.ce_mask), (AER_CTL, self.aer_ctl)] {
            if within(reg, 4) {
                return word(reg, v);
            }
        }
        if within(AER_HDR_LOG, 16) {
            return word(AER_HDR_LOG + (addr - AER_HDR_LOG) / 4 * 4, self.hdr_log[((addr - AER_HDR_LOG) / 4) as usize]);
        }
        if (EXT_LO..EXT_HI).contains(&addr) {
            return self.ext[(addr - EXT_LO) as usize];
        }
        if (self.st_addr..self.st_addr + 4).contains(&addr) {
            return word(self.st_addr, self.err_st);
        }
        if (self.en_addr..self.en_addr + 4).contains(&addr) {
            return word(self.en_addr, self.err_en);
        }
        0
    }

    /// A byte written through the interface.
    pub fn write(&mut self, addr: u32, b: u8) {
        self.writes += 1;
        let sh = |base: u32| 8 * (addr - base);
        let within = |base: u32, n: u32| (base..base + n).contains(&addr);
        if within(PM_CAP + 4, 2) {
            let s = sh(PM_CAP + 4);
            self.pmcsr = (self.pmcsr & !(0xff << s)) | (u16::from(b) << s & PMCSR_W); // Power State [1:0] (a D1 / D2 write is the application's business: the guide has no D1 / D2), PME_En [8]
        } else if within(LNK_CTL, 2) {
            let s = sh(LNK_CTL);
            let mut v = u16::from(b) << s & LNK_CTL_W;
            if self.downstream {
                if v & 0x20 != 0 && s == 0 {
                    self.retrain_req = true; // Retrain Link: write 1, self-clearing
                }
            } else {
                v &= !0x30; // Link Disable and Retrain Link are reserved in an Upstream port
            }
            v &= !0x20;
            self.lnk_ctl = (self.lnk_ctl & !(0xff << s)) | v;
        } else if within(AER_UE_STATUS, 4) {
            self.ue_st &= !((u32::from(b) << sh(AER_UE_STATUS)) & UE_IMPL); // write 1 to clear
            if self.ue_st == 0 {
                self.hdr_log = [0; 4];
                self.aer_ctl &= !0x1f;
            }
        } else if within(AER_UE_MASK, 4) {
            let s = sh(AER_UE_MASK);
            self.ue_mask = (self.ue_mask & !(0xff << s)) | (u32::from(b) << s & UE_IMPL);
        } else if within(AER_UE_SEV, 4) {
            let s = sh(AER_UE_SEV);
            self.ue_sev = (self.ue_sev & !(0xff << s)) | (u32::from(b) << s & UE_IMPL);
        } else if within(AER_CE_STATUS, 4) {
            self.ce_st &= !((u32::from(b) << sh(AER_CE_STATUS)) & CE_IMPL);
        } else if within(AER_CE_MASK, 4) {
            let s = sh(AER_CE_MASK);
            self.ce_mask = (self.ce_mask & !(0xff << s)) | (u32::from(b) << s & CE_IMPL);
        } else if within(AER_CTL, 4) {
            let s = sh(AER_CTL);
            self.aer_ctl = (self.aer_ctl & !(0xff << s)) | (u32::from(b) << s & 0x0000_0140); // ECRC Generation / Check Enable
        } else if (EXT_LO..EXT_HI).contains(&addr) {
            self.ext[(addr - EXT_LO) as usize] = b;
        } else if (self.st_addr..self.st_addr + 4).contains(&addr) {
            self.err_st &= !((u32::from(b) << (8 * (addr - self.st_addr))) & ERR_MASK); // write 1 to clear
        } else if (self.en_addr..self.en_addr + 4).contains(&addr) {
            let sh = 8 * (addr - self.en_addr);
            self.err_en = (self.err_en & !(0xff << sh)) | (u32::from(b) << sh & ERR_MASK);
        }
    }

    /// An error of the Physical / Link Layer or an error of the receive path is detected: its `TLPBYPASS_ERR_STATUS` bit is set only when the enable bit is.
    pub fn error(&mut self, bit: u32) {
        let m = (1u32 << bit) & ERR_MASK;
        if self.err_en & m != 0 {
            self.err_st |= m;
        }
    }

    /// The status bit set although its enable bit is clear (a fault of the model: the enable is ignored).
    pub fn force_status(&mut self, bit: u32) {
        self.err_st |= (1u32 << bit) & ERR_MASK;
    }

    /// Is the `TLPBYPASS_ERR_EN` bit set (the error is reported on `serr_out_o` and in `TLPBYPASS_ERR_STATUS`)?
    pub fn en_bit(&self, bit: u32) -> bool {
        self.err_en >> bit & 1 != 0
    }

    pub fn err_en(&self) -> u32 {
        self.err_en
    }

    pub fn status(&self) -> u32 {
        self.err_st
    }

    /// The IP logs an error in the AER capability: Uncorrectable Error Status bit `ue_bit`, the First Error Pointer and the header log of the first error since the status was cleared.
    pub fn aer_log(&mut self, ue_bit: u32, hdr: &[u32]) {
        if self.ue_st == 0 {
            self.aer_ctl = (self.aer_ctl & !0x1f) | ue_bit;
            self.hdr_log = [0; 4];
            for (k, d) in hdr.iter().take(4).enumerate() {
                self.hdr_log[k] = *d;
            }
        }
        self.ue_st |= 1 << ue_bit;
    }

    pub fn ue_status(&self) -> u32 {
        self.ue_st
    }

    /// Link Control: Link Disable is set (a Downstream port: the link is held down).
    pub fn link_disabled(&self) -> bool {
        self.downstream && self.lnk_ctl & 0x10 != 0
    }

    /// Retrain Link was written: the link goes down for [`RETRAIN_CYCLES`]. Consumed once.
    pub fn take_retrain(&mut self) -> bool {
        std::mem::take(&mut self.retrain_req)
    }

    /// Link Status "Link Training" bit follows the retraining the shell reports.
    pub fn set_training(&mut self, left: u32) {
        self.retrain = left;
    }

    /// The Power State of the PMCSR (0 = D0, 3 = D3hot).
    pub fn power_state(&self) -> u8 {
        (self.pmcsr & 3) as u8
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
        l.write(PM_CAP + 5, 0xff);
        assert_eq!(rd32(&l, PM_CAP + 4), 0x103, "PME_En is writable");
        assert_eq!(l.read(0x0004_0040), 0, "no other function");
        let p = LiteCfg::new(P_ERR_STATUS, P_ERR_EN);
        assert_eq!(rd32(&p, P_ERR_EN), 0x000f_ff01, "the F-tile's registers at 0x104194 / 0x104190 have the same layout");
        assert_eq!(rd32(&p, ERR_EN), 0);
    }

    #[test]
    fn aer_logs_the_first_error_and_clears_by_write_back() {
        let mut l = LiteCfg::default();
        l.aer_log(UE_MALFORMED, &[0x0300_0000, 1, 2]);
        l.aer_log(UE_ECRC, &[0x4000_0001, 3, 4, 5]);
        assert_eq!(rd32(&l, AER_UE_STATUS), 1 << 18 | 1 << 19);
        assert_eq!(rd32(&l, AER_CTL) & 0x1f, 18, "First Error Pointer: the first error");
        assert_eq!(rd32(&l, AER_HDR_LOG), 0x0300_0000, "header log of the first error");
        l.write(AER_UE_STATUS + 2, 0x04); // W1C of bit 18
        assert_eq!(rd32(&l, AER_UE_STATUS), 1 << 19);
        l.write(AER_UE_STATUS + 2, 0x08);
        assert_eq!(rd32(&l, AER_UE_STATUS), 0);
        assert_eq!(rd32(&l, AER_HDR_LOG), 0, "cleared with the status");
        assert_eq!(rd32(&l, AER_UE_SEV), 0x0006_2030, "Malformed TLP is fatal by default");
        l.write(AER_UE_MASK + 2, 0x04);
        assert_eq!(rd32(&l, AER_UE_MASK), 1 << 18);
        l.write(AER_CAP + 0x28, 0xff);
        assert_eq!(l.read(AER_CAP + 0x28), 0, "the header log is read-only");
    }

    #[test]
    fn link_control_of_a_downstream_port() {
        let mut up = LiteCfg::default();
        up.write(LNK_CTL, 0x33);
        assert_eq!(l_ctl(&up), 0x03, "Link Disable and Retrain Link are reserved in an Upstream port");
        assert!(!up.link_disabled() && !up.take_retrain());
        let mut dn = LiteCfg::default().downstream();
        dn.write(LNK_CTL, 0x30);
        assert!(dn.link_disabled(), "Link Disable");
        assert_eq!(l_ctl(&dn), 0x10, "Retrain Link reads 0");
        assert!(dn.take_retrain());
        assert!(!dn.take_retrain());
        dn.write(LNK_CTL, 0x00);
        assert!(!dn.link_disabled());
        dn.set_link(4, 8, true);
        dn.set_training(5);
        assert_eq!(rd32(&dn, LNK_STS - 2) >> 16 & 0xffff, 4 | 8 << 4 | 1 << 11 | 1 << 13, "Link Status");
    }

    fn l_ctl(l: &LiteCfg) -> u16 {
        u16::from(l.read(LNK_CTL)) | u16::from(l.read(LNK_CTL + 1)) << 8
    }

    #[test]
    fn the_extended_capability_store_reads_back() {
        let mut l = LiteCfg::default();
        l.write(EXT_LO + 7, 0xa5);
        assert_eq!(l.read(EXT_LO + 7), 0xa5);
        assert_eq!(l.read(EXT_HI), 0);
    }
}
