// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-die termination at the pins (JESD209-5C §7.6.4 data bus ODT, §7.6.5 non-target ODT, §7.5.7 CS ODT).
//!
//! The termination states are device outputs (`PinsOut::odt_dq`, `odt_dq_nt`, `odt_cs`); a host cannot violate their limits, so they are not rules:
//! the limits are verified to the picosecond by probing the outputs (`tests/odt.rs`) and every limit is a mutation target (`lit:` keys below).
//!
//! * Target ODT (MR11 OP[2:0] != 0, Table 262 / 263, Table 292 / 293): the DQ / DMI / RDQS_t termination is Hi-Z; every WRITE / MASK WRITE turns it on
//!   from `ODTLon` (+ tODTon,min .. tODTon,max) to `ODTLoff` (+ tODToff,min .. tODToff,max) counted from the R1 edge of the command.
//! * Non-target ODT (MR11 OP[3] = 1, Tables 274-284): the pins are terminated with the NT value (MR41) at rest; a write moves them to the target value for
//!   the same window (Tables 275 / 276), a read takes the termination off while the die drives the bus: off at `ODTLoff_RD` (+ tODT_RDoff), on again from
//!   `ODTLon_RD` (+ tODT_RDon) (Tables 277-279, 284). The reading of the tables is defined here as: RDQS disabled = Table 277, RDQS enabled = Table 278
//!   (Table 279 for MR10 OP[5:4,1] = 110B); MR0 OP[0] = 1B (Tables 280-283 / 294-296, separate DQ and RDQS timing) is not modelled, and above 6400 Mbps (800 MHz
//!   clock) the read tables of this model end (Table 277-279 title "up to 6400 Mbps"): no NT read window is reported there.
//! * Data bus ODT is off in power-down, self refresh and deep sleep (§7.6.4.2, first paragraph).
//! * CS ODT (MR17 OP[4] = 0 and MR21 OP[3] = 1, notes 5 / 7 of Table 120): terminated except in the power-down states; off within tPDECSODTOFF(max) of the
//!   entry (PDE, SRE with PD, deep sleep entry), back on within tPDXCSODTON(max) of the exit (Tables 245 / 249). Only the maxima are printed: the output is
//!   TurningOff / TurningOn up to them (defined here: from the entry / exit edge).

use crate::device::{lit, Device, Pm};
use crate::pins::OdtState;
use crate::timing::Org;
use std::collections::VecDeque;

/// Open ODT windows of the die: writes (ODTLon reference, ODTLoff reference) and reads (ODTLoff_RD reference, ODTLon_RD reference), in ps.
#[derive(Clone, Debug, Default)]
pub(crate) struct OdtWin {
    pub wr: VecDeque<(u64, u64)>,
    pub rd: VecDeque<(u64, u64)>,
}

/// k of `ODTLon = WL - k` and of `ODTLoff_RD = RL - k` (Tables 262, 277), by clock frequency (MHz band of the table row) and WCK:CK ratio.
fn k_band(ckr: u8, f_mhz: f64) -> i64 {
    if ckr == 2 {
        match f_mhz {
            f if f <= 133.0 => 1,
            f if f <= 400.0 => 2,
            f if f <= 688.0 => 3,
            _ => 4,
        }
    } else {
        match f_mhz {
            f if f <= 200.0 => 1,
            f if f <= 467.0 => 2,
            f if f <= 800.0 => 3,
            _ => 4,
        }
    }
}

/// ODTLon of a write: WL - k (Tables 262 / 275 / 292).
pub fn odtl_on_wr(wl: i64, ckr: u8, f_mhz: f64) -> i64 {
    wl - k_band(ckr, f_mhz)
}

/// ODTLoff of a write: WL + the offset of the organization / burst length (Tables 262 / 275 / 292): 16B and 8B differ by ratio and burst, BG mode only exists at 4:1.
pub fn odtl_off_wr(wl: i64, ckr: u8, org: Org, bl32: bool) -> i64 {
    wl + match (ckr, org, bl32) {
        (2, Org::B16, false) => 5,
        (2, _, _) => 9,
        (_, Org::B16, false) => 3,
        (_, Org::Bg, false) => 3,
        (_, Org::Bg, true) => 7,
        _ => 5,
    }
}

/// (ODTLoff_RD, ODTLon_RD) of a read in clocks from the RL, or None where the tables of this model do not reach (Tables 277-279).
pub fn odtl_rd(rl: i64, ckr: u8, f_mhz: f64, org: Org, bl32: bool, rdqs: bool, mr10_110: bool) -> Option<(i64, i64)> {
    if f_mhz > 800.0 {
        return None;
    }
    let k = k_band(ckr, f_mhz);
    let late = if ckr == 2 { f_mhz > 400.0 } else { f_mhz > 467.0 };
    let base = match (ckr, org, bl32) {
        (2, Org::B16, false) => 5,
        (2, _, _) => 9,
        (_, Org::B16, false) => 3,
        (_, Org::Bg, false) => 3,
        (_, Org::Bg, true) => 7,
        _ => 5,
    };
    let (mut off, mut on) = (rl - k, rl + base + late as i64);
    if rdqs {
        off -= if ckr == 2 { 2 } else { 1 };
        on += if ckr == 2 { 2 } else { 1 };
        if mr10_110 && ckr == 4 {
            off -= 1;
        }
    }
    Some((off, on))
}

fn rank(s: OdtState) -> u8 {
    match s {
        OdtState::HiZ => 0,
        OdtState::TurningOff => 1,
        OdtState::TurningOn => 2,
        OdtState::On => 3,
    }
}

impl Device {
    fn f_mhz(&self) -> f64 {
        1.0e6 / self.tck_meas.max(1) as f64
    }

    /// True when the data bus ODT of the die is in play (MR11 OP[3:0] != 0).
    fn odt_nt(&self) -> bool {
        self.mr.get(11) & 8 != 0
    }
    fn odt_target(&self) -> bool {
        self.mr.get(11) & 7 != 0
    }

    /// A WRITE / MASK WRITE with R1 at `t0`: schedule the ODT window of the die.
    pub(crate) fn odt_on_write(&mut self, t0: u64, bl32: bool) {
        if !self.odt_target() && !self.odt_nt() {
            return;
        }
        let (wl, ckr, tck) = (self.lat.wl as i64, self.mode.ckr, self.tck_meas);
        let on = odtl_on_wr(wl, ckr, self.f_mhz()).max(0) as u64;
        let off = odtl_off_wr(wl, ckr, self.mode.org, bl32).max(0) as u64;
        self.odt.wr.push_back((t0 + on * tck, t0 + off * tck));
        while self.odt.wr.len() > 64 {
            self.odt.wr.pop_front();
        }
    }

    /// A READ with R1 at `t0` (non-target ODT): the termination is off from ODTLoff_RD to ODTLon_RD.
    pub(crate) fn odt_on_read(&mut self, t0: u64, bl32: bool) {
        if !self.odt_nt() {
            return;
        }
        let mr10 = self.mr.get(10);
        let mr10_110 = (mr10 >> 5) & 1 == 1 && (mr10 >> 4) & 1 == 1 && (mr10 >> 1) & 1 == 0;
        let Some((off, on)) = odtl_rd(self.lat.rl as i64, self.mode.ckr, self.f_mhz(), self.mode.org, bl32, self.mr.rdqs_mode() != 0, mr10_110) else { return };
        let tck = self.tck_meas;
        self.odt.rd.push_back((t0 + off.max(0) as u64 * tck, t0 + on.max(0) as u64 * tck));
        while self.odt.rd.len() > 64 {
            self.odt.rd.pop_front();
        }
    }

    /// The data bus termination at `t`: (state, true when the pins are terminated with the non-target value). Ties go to the later state (a boundary
    /// instant belongs to the state that starts there).
    pub(crate) fn odt_dq_at(&self, t: u64) -> (OdtState, bool) {
        if !matches!(self.pm, Pm::Normal) {
            return (OdtState::HiZ, false);
        }
        // command bus training (Tables 28 / 31): the DQ ODT and the NT-ODT are turned off within tCBTODTOFF / tCBTNTODTOFF of DQ7 going high
        if let Some(c) = self.cbt.as_ref() {
            if let (Some(h), None) = (c.dq7_hi_t, c.exit_t) {
                if !self.odt_target() && !self.odt_nt() {
                    return (OdtState::HiZ, false);
                }
                let off = lit("tCBTODTOFF_max", self.tm_ps_max("tCBTODTOFF"));
                return (if t < h + off { OdtState::TurningOff } else { OdtState::HiZ }, false);
            }
        }
        let dv = self.mr.dvfsc() == 2;
        let on_min = lit("tODTon_min", self.tm_ps("tODTon"));
        let off_min = lit("tODToff_min", self.tm_ps("tODToff"));
        let (on_max, off_max) = if dv {
            (lit("tODTon_max_edvfsc", self.tm_ps_max("tODTon_edvfsc")), lit("tODToff_max_edvfsc", self.tm_ps_max("tODToff_edvfsc")))
        } else {
            (lit("tODTon_max", self.tm_ps_max("tODTon")), lit("tODToff_max", self.tm_ps_max("tODToff")))
        };
        let mut st = OdtState::HiZ;
        for &(a, b) in self.odt.wr.iter() {
            let s = if t < a + on_min {
                OdtState::HiZ
            } else if t < a + on_max {
                OdtState::TurningOn
            } else if t < b + off_min {
                OdtState::On
            } else if t < b + off_max {
                OdtState::TurningOff
            } else {
                OdtState::HiZ
            };
            if rank(s) > rank(st) {
                st = s;
            }
        }
        if !self.odt_nt() {
            return (st, false);
        }
        // non-target ODT: the pins rest on the NT value; the write window carries the target value, a read takes it off
        let rd_on_min = lit("tODT_RDon_min", self.tm_ps("tODT_RDon"));
        let rd_on_max = lit("tODT_RDon_max", self.tm_ps_max("tODT_RDon"));
        let rd_off_min = lit("tODT_RDoff_min", self.tm_ps("tODT_RDoff"));
        let rd_off_max = lit("tODT_RDoff_max", self.tm_ps_max("tODT_RDoff"));
        if st == OdtState::HiZ {
            // at rest (NT value); inside a read window the termination goes off and comes back
            for &(a, b) in self.odt.rd.iter() {
                if t >= a + rd_off_min && t < b + rd_on_max {
                    let s = if t < a + rd_off_max {
                        OdtState::TurningOff
                    } else if t < b + rd_on_min {
                        OdtState::HiZ
                    } else {
                        OdtState::TurningOn
                    };
                    return (s, false);
                }
            }
            return (OdtState::On, true);
        }
        (st, false)
    }

    /// The CS termination at `t`: terminated except in the power-down states (see the module comment).
    pub(crate) fn odt_cs_at(&self, t: u64) -> OdtState {
        let m17 = self.mr.get(17);
        let m21 = self.mr.get_wr(21);
        if m17 & 0x10 != 0 || m21 & 0x08 == 0 || matches!(self.pm, Pm::Reset | Pm::Init) {
            return OdtState::HiZ;
        }
        let off_max = lit("tPDECSODTOFF_max", 10_000 + self.tck_meas);
        let on_max = lit("tPDXCSODTON_max", self.tm_ps_max("tPDXCSODTON"));
        let in_pd = matches!(self.pm, Pm::PowerDown | Pm::SelfRefreshPd | Pm::DeepSleep);
        if in_pd {
            return if t < self.pd_entry_t + off_max { OdtState::TurningOff } else { OdtState::HiZ };
        }
        match self.pd_exit_t {
            Some(x) if t < x + on_max => OdtState::TurningOn,
            _ => OdtState::On,
        }
    }
}
