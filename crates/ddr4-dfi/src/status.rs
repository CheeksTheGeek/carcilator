// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The PHY side of the DFI status, update, low-power and training interfaces: shared by the pin-level PHY and the DFI-level
//! memory so both answer the controller identically. Everything is instant success after a fixed number of DFI clocks:
//! `dfi_init_complete` after `tinit_complete`, `dfi_ctrlupd_ack` one clock after the request, `dfi_lp_ack` two clocks after
//! the request, leveling responses (all byte lanes) `tphy_lvl_resp` clocks after the enable.

use crate::dfi::{CtlCycle, DfiTiming, PhyCycle};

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
    /// Test hook: PHY-initiated update request (`dfi_phyupd_req`) for this many more cycles.
    pub phyupd_req_cycles: u32,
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
            phyupd_req_cycles: 0,
            stall_init: false,
        }
    }

    /// The controller's signals of one cycle arrived (mid-cycle latch).
    pub fn latch(&mut self, c: &CtlCycle) {
        if c.init_start {
            self.init_cnt = self.init_cnt.saturating_add(1);
            if self.init_cnt >= self.t.tinit_complete && !self.stall_init {
                self.complete = true;
            }
        } else {
            self.init_cnt = 0;
            self.complete = false;
        }
        self.upd_cnt = if c.ctrlupd_req { self.upd_cnt.saturating_add(1) } else { 0 };
        self.lp_cnt = if c.lp_ctrl_req { self.lp_cnt.saturating_add(1) } else { 0 };
        self.wrlvl_cnt = if c.wrlvl_en { self.wrlvl_cnt.saturating_add(1) } else { 0 };
        self.rdlvl_cnt = if c.rdlvl_en || c.rdlvl_gate_en { self.rdlvl_cnt.saturating_add(1) } else { 0 };
    }

    /// The status outputs during the next cycle (the data fields of `r` are the caller's).
    pub fn fill(&mut self, r: &mut PhyCycle) {
        r.init_complete = self.complete;
        r.ctrlupd_ack = self.upd_cnt >= 1;
        r.lp_ack = self.lp_cnt >= 2;
        r.wrlvl_resp = if self.wrlvl_cnt >= self.t.tphy_lvl_resp { self.lanes_mask } else { 0 };
        r.rdlvl_resp = if self.rdlvl_cnt >= self.t.tphy_lvl_resp { self.lanes_mask } else { 0 };
        if self.phyupd_req_cycles > 0 {
            r.phyupd_req = true;
            self.phyupd_req_cycles -= 1;
        }
    }
}
