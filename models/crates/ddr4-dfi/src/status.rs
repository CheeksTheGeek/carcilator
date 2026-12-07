// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PHY side of the DFI status, update, low-power and training interfaces: shared by the pin-level PHY and the DFI-level
//! memory so both answer the controller identically (DFI 4.0, docs/ref/dfi/rules.md). Everything is instant success after a fixed
//! number of DFI clocks:
//!
//! * `dfi_init_complete` after `tinit_complete` DFI clocks of `dfi_init_start`, then held for good: the PHY ignores frequency change
//!   requests (a PHY "may respond or ignore" them, s4.10.1) and never drops the signal when the controller drops `dfi_init_start`
//!   (Table 15: it falls only as the acknowledge of a frequency change);
//! * `dfi_ctrlupd_ack` two DFI clocks long, starting one clock after the request (Table 13: before `tctrlupd_min`, ended by the PHY);
//! * `dfi_lp_ack` two clocks after either low power request, held while it is asserted (Table 21; `tlp_resp` = 7 here);
//! * leveling responses (all byte lanes) `tphy_lvl_resp` clocks after the enable;
//! * PHY-initiated update requests on demand ([`Status::request_phyupd`]), held until the controller acknowledges and then for a few clocks.

use crate::dfi::{CtlCycle, DfiTiming, PhyCycle};

/// Clocks `dfi_ctrlupd_ack` stays asserted.
const CTRLUPD_ACK_LEN: u32 = 2;
/// Clocks after the acknowledge before the PHY releases `dfi_phyupd_req` (capped by `tphyupd_typeX - 1`).
const PHYUPD_BUSY: u32 = 4;

#[derive(Clone, Debug)]
pub struct Status {
    t: DfiTiming,
    init_cnt: u32,
    complete: bool,
    upd_cnt: u32,
    lp_cnt: u32,
    wrlvl_cnt: u32,
    rdlvl_cnt: u32,
    lanes_mask: u16,
    /// PHY-initiated update in flight: (type, clocks left after the acknowledge, acknowledged).
    phyupd: Option<(u8, u32, bool)>,
    /// Test hook: suppress `dfi_init_complete` (for negative tests).
    pub stall_init: bool,
}

impl Status {
    pub fn new(t: DfiTiming, lanes: usize) -> Status {
        Status {
            t,
            init_cnt: 0,
            complete: false,
            upd_cnt: 0,
            lp_cnt: 0,
            wrlvl_cnt: 0,
            rdlvl_cnt: 0,
            lanes_mask: ((1u32 << lanes) - 1) as u16,
            phyupd: None,
            stall_init: false,
        }
    }

    /// Raise `dfi_phyupd_req` with `dfi_phyupd_type` = `ty` (0..=3); it stays until the controller's `dfi_phyupd_ack`, then for
    /// `min(4, tphyupd_typeX - 1)` more clocks.
    pub fn request_phyupd(&mut self, ty: u8) {
        if self.phyupd.is_none() {
            self.phyupd = Some((ty & 3, 0, false));
        }
    }

    /// The controller's signals of one cycle arrived (mid-cycle latch).
    pub fn latch(&mut self, c: &CtlCycle) {
        if !self.complete {
            if c.init_start {
                self.init_cnt = self.init_cnt.saturating_add(1);
                if self.init_cnt >= self.t.tinit_complete && !self.stall_init {
                    self.complete = true;
                }
            } else {
                self.init_cnt = 0;
            }
        }
        self.upd_cnt = if c.ctrlupd_req { self.upd_cnt.saturating_add(1) } else { 0 };
        self.lp_cnt = if c.lp_ctrl_req || c.lp_data_req { self.lp_cnt.saturating_add(1) } else { 0 };
        self.wrlvl_cnt = if c.wrlvl_en { self.wrlvl_cnt.saturating_add(1) } else { 0 };
        self.rdlvl_cnt = if c.rdlvl_en || c.rdlvl_gate_en { self.rdlvl_cnt.saturating_add(1) } else { 0 };
        if let Some((ty, left, acked)) = self.phyupd.as_mut() {
            if !*acked {
                if c.phyupd_ack {
                    *acked = true;
                    *left = PHYUPD_BUSY.min(self.t.tphyupd_type[*ty as usize].saturating_sub(1));
                }
            } else if *left > 0 {
                *left -= 1;
            } else {
                self.phyupd = None;
            }
        }
    }

    /// The status outputs during the next cycle (the data fields of `r` are the caller's).
    pub fn fill(&mut self, r: &mut PhyCycle) {
        r.init_complete = self.complete;
        r.ctrlupd_ack = (1..=CTRLUPD_ACK_LEN).contains(&self.upd_cnt);
        r.lp_ack = self.lp_cnt >= 2;
        r.wrlvl_resp = if self.wrlvl_cnt >= self.t.tphy_lvl_resp { self.lanes_mask } else { 0 };
        r.rdlvl_resp = if self.rdlvl_cnt >= self.t.tphy_lvl_resp { self.lanes_mask } else { 0 };
        if let Some((ty, _, _)) = self.phyupd {
            r.phyupd_req = true;
            r.phyupd_type = ty;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dfi::{CtlCycle, DfiCfg};
    use crate::DfiChecker;

    /// A scripted controller against the PHY status model, every DFI cycle through the checker: the PHY side must be clean.
    #[test]
    fn model_phy_answers_obey_the_rules() {
        let cfg = DfiCfg::new(4, 8, 12, 18);
        let t = cfg.timing;
        let mut st = Status::new(t, 8);
        let mut chk = DfiChecker::new(cfg);
        let mut found = Vec::new();
        let mut phy_req = false;
        for n in 0..400u64 {
            let mut r = PhyCycle::default();
            st.fill(&mut r);
            let mut c = CtlCycle::idle(true, true);
            // initialization: init_start held, dropped later (the PHY keeps complete), then a frequency change request it ignores
            c.init_start = n < 150 || (300..300 + t.tinit_start as u64).contains(&n);
            // MC update: held tctrlupd_min
            c.ctrlupd_req = (40..40 + t.tctrlupd_min as u64).contains(&n);
            // low power: requested for tlp_resp, acknowledged by the PHY
            c.lp_ctrl_req = (60..60 + t.tlp_resp as u64).contains(&n);
            c.lp_wakeup = 3;
            // leveling
            c.wrlvl_en = (80..90).contains(&n);
            c.wrlvl_strobe = (82..90).contains(&n);
            if n == 100 {
                st.request_phyupd(2);
            }
            c.phyupd_ack = r.phyupd_req && phy_req;
            phy_req = r.phyupd_req;
            // the controller acknowledges one clock after seeing the request
            for v in chk.check(&c, &r) {
                found.push(v);
            }
            st.latch(&c);
        }
        assert!(found.is_empty(), "{found:?}");
    }
}
