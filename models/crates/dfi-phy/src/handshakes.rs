// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The status, update and low power handshakes of a PHY that acknowledges every request one clock after it sees it (shared by the model PHYs).

use dfi::{McCycle, PhyCycle};

#[derive(Default)]
pub struct Handshakes {
    n: u64,
    lpc: bool,
    lpd: bool,
    cu: bool,
    phyupd_at: Option<u64>,
    pu_state: u8,
}

impl Handshakes {
    /// Index of the DFI clock being processed (the number of `respond` calls so far).
    pub fn step_count(&self) -> u64 {
        self.n
    }

    /// Raise one `dfi_phyupd_req` at the next DFI clock.
    pub fn request_phyupd(&mut self) {
        self.phyupd_at = Some(self.n);
    }

    /// Set the acknowledges of this DFI clock from the controller's requests; the last call of a step.
    pub fn respond(&mut self, mc: &McCycle, phy: &mut PhyCycle) {
        phy.lp_ctrl_ack = mc.lp_ctrl_req && self.lpc;
        phy.lp_data_ack = mc.lp_data_req && self.lpd;
        phy.ctrlupd_ack = mc.ctrlupd_req && self.cu;
        self.lpc = mc.lp_ctrl_req;
        self.lpd = mc.lp_data_req;
        self.cu = mc.ctrlupd_req;
        match self.pu_state {
            0 if self.phyupd_at == Some(self.n) => self.pu_state = 1,
            1 if mc.phyupd_ack => self.pu_state = 2,
            2 => self.pu_state = 3,
            // ready for the next request once the controller has dropped its acknowledge
            3 if !mc.phyupd_ack => self.pu_state = 0,
            _ => {}
        }
        phy.phyupd_req = self.pu_state == 1 || self.pu_state == 2;
        self.n += 1;
    }
}
