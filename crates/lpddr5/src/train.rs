// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training functions: command bus training mode 1 (§4.2.2), WCK2CK leveling (§4.2.5), read DQ calibration (§4.2.9), write / read FIFO (§4.2.10).

use crate::device::{lim, Device, WrKind};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

#[derive(Clone, Debug)]
pub struct Cbt {
    pub fsp: usize,
    pub entry_t: u64,
    pub entry_cy: u64,
    pub dq7_hi_t: Option<u64>,
    pub exit_t: Option<u64>,
    pub ca: Bits,
    pub last_cap_cy: Option<u64>,
    pub first_wck_seen: bool,
    pub captures: u32,
}

/// Per-lane WCK2CK leveling burst tracking.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lvl {
    pub edges: [u32; 2],
    pub first_rise: [Option<u64>; 2],
    pub last_edge: [Option<u64>; 2],
    pub prev_end: [Option<u64>; 2],
    pub first_wck_checked: bool,
}

impl Device {
    // ------------------------------------------------------------------ CBT
    pub(crate) fn cbt_active(&self) -> bool {
        self.cbt.as_ref().is_some_and(|c| c.dq7_hi_t.is_some() && c.exit_t.is_none())
    }

    pub(crate) fn cbt_enter(&mut self, fsp: usize, cy: u64) {
        self.mr.cbt_fsp = Some(fsp.saturating_sub(1).min(2));
        self.cbt = Some(Cbt {
            fsp,
            entry_t: self.t_rise.unwrap_or(self.now),
            entry_cy: cy,
            dq7_hi_t: None,
            exit_t: None,
            ca: Bits::x(7),
            last_cap_cy: None,
            first_wck_seen: false,
            captures: 0,
        });
    }

    pub(crate) fn cbt_exit_mrw(&mut self, cy: u64, name: &'static str) {
        if let Some(c) = self.cbt.take() {
            if c.dq7_hi_t.is_some() && c.exit_t.is_none() {
                self.v(Rule::CBT_mode, Some(name), None, "MRW exit from command bus training while DQ7 is still high".into());
            }
            if let Some(x) = c.exit_t {
                let at = self.t_rise.unwrap_or(self.now);
                let need = lim(Rule::tDQ7LWCK, 5_000u64.max(12 * self.tck_meas / self.mode.ckr as u64));
                if at.saturating_sub(x) < need {
                    self.v(Rule::tDQ7LWCK, Some(name), None, format!("CBT exit MRW {} ps after DQ7 low, tDQ7LWCK = {need} ps", at - x));
                }
            }
            self.cbt_exit_cy = Some(cy);
        }
        self.mr.cbt_fsp = None;
    }

    /// DQ7 sampling: high enters the pattern phase, low leaves it.
    pub(crate) fn cbt_dq7(&mut self, t: u64, p: &PinsIn) {
        let Some(c) = self.cbt.as_mut() else { return };
        match p.dq.get(7) {
            Some(true) if c.dq7_hi_t.is_none() && c.exit_t.is_none() => c.dq7_hi_t = Some(t),
            Some(false) if c.dq7_hi_t.is_some() && c.exit_t.is_none() => {
                c.exit_t = Some(t);
            }
            _ => {}
        }
    }

    pub(crate) fn cbt_sample(&mut self, t: u64, p: &PinsIn, rising: bool) {
        let fall = self.cbt.as_ref().is_some_and(|c| c.fsp > 0) && self.mr.cbt_phase_fall();
        if rising == fall {
            return;
        }
        if p.cs.level() != Some(true) {
            return;
        }
        let cy = self.cycle;
        let (hi, last) = {
            let c = self.cbt.as_ref().unwrap();
            (c.dq7_hi_t.unwrap_or(t), c.last_cap_cy)
        };
        if last.is_none() {
            let need = lim(Rule::tCAENT, self.tm_ps("tCAENT"));
            if t.saturating_sub(hi) < need {
                self.v(Rule::tCAENT, None, None, format!("first CA pattern {} ps after DQ7 high, tCAENT = {need} ps", t - hi));
            }
        } else {
            let need = self.nck("tCACD");
            self.chk(Rule::tCACD, last, need, "CBT", None, "CA pattern to CA pattern");
        }
        let c = self.cbt.as_mut().unwrap();
        c.ca = p.ca;
        c.last_cap_cy = Some(cy);
        c.captures += 1;
    }

    // ------------------------------------------------------------------ WCK2CK leveling
    pub(crate) fn leveling_update(&mut self, op: u8, _cy: u64) {
        if op & 0x40 != 0 {
            if self.mr.ckr() != 2 {
                self.v(Rule::WL_mode, Some("MRW"), None, "WCK2CK leveling requires WCK:CK = 2:1 (MR18 OP[7] = 1)".into());
            }
            self.lvl_entry_t = Some(self.t_rise.unwrap_or(self.now));
            self.lvl = Default::default();
            self.lvl_out = [None; 2];
        } else {
            self.lvl_entry_t = None;
            self.lvl_out = [None; 2];
        }
    }

    pub(crate) fn leveling_edge(&mut self, t: u64, l: usize, rising: bool) {
        // CBT: static WCK before the first toggle
        if let Some(c) = self.cbt.as_mut() {
            if !c.first_wck_seen {
                c.first_wck_seen = true;
                let el = t.saturating_sub(c.entry_t);
                let need = lim(Rule::tCBTWCKPRE_static, self.tm.pristine("tCBTWCKPRE_static")) * self.tck_meas;
                let need = need.max(self.tm_ps("tCBTWCKPRE_static"));
                if el < need {
                    self.v(Rule::tCBTWCKPRE_static, None, None, format!("WCK toggles {el} ps after CBT entry, static period {need} ps"));
                }
            }
        }
        let Some(entry) = self.lvl_entry_t else { return };
        if !self.lvl.first_wck_checked {
            self.lvl.first_wck_checked = true;
            let need = lim(Rule::tWLMRD, self.nck("tWLMRD")) * self.tck_meas;
            if t.saturating_sub(entry) < need {
                self.v(Rule::tWLMRD, None, None, format!("first WCK edge {} ps after the leveling MRW, tWLMRD = {need} ps", t - entry));
            }
        }
        if self.lvl.edges[l] == 0 {
            if let Some(pe) = self.lvl.prev_end[l] {
                let need = lim(Rule::tWCK_INT, self.nck("tWCK_INT")) * self.tck_meas;
                if t.saturating_sub(pe) < need {
                    self.v(Rule::tWCK_INT, None, None, format!("phase detection started {} ps after the previous one, tWCK_INT = {need} ps", t - pe));
                }
            }
            if rising {
                self.lvl.first_rise[l] = Some(t);
            }
        }
        self.lvl.edges[l] += 1;
        self.lvl.last_edge[l] = Some(t);
    }

    /// Close a phase detection burst once WCK has been idle for a CK cycle.
    pub(crate) fn lvl_tick(&mut self, t: u64) {
        if let Some(p) = self.pde_wait {
            let _ = p;
        }
        self.cbt_dq7_pending(t);
        if self.lvl_entry_t.is_none() {
            return;
        }
        for l in 0..self.lanes() {
            let Some(last) = self.lvl.last_edge[l] else { continue };
            if self.lvl.edges[l] > 0 && t.saturating_sub(last) > self.tck_meas {
                let n = self.lvl.edges[l];
                let want = lim(Rule::tWCKTGGL, 15) as u32;
                if n != want {
                    self.v(Rule::tWCKTGGL, None, None, format!("{n} WCK transitions in a phase detection, 7.5 cycles = {want} transitions"));
                }
                if let Some(fr) = self.lvl.first_rise[l] {
                    let tck = self.tck_meas as i64;
                    let tw = tck / 2;
                    let d0 = (fr as i64 - self.t_rise.unwrap_or(0) as i64).rem_euclid(tck);
                    let d1 = d0 % tw;
                    // WCK later than CK (0 < d1 <= tWCK / 2): high; earlier (or aligned): low (aligned is defined here as low)
                    self.lvl_out[l] = Some(d1 > 0 && d1 <= tw / 2);
                }
                self.lvl.prev_end[l] = Some(last);
                self.lvl.edges[l] = 0;
                self.lvl.first_rise[l] = None;
            }
        }
    }

    fn cbt_dq7_pending(&mut self, _t: u64) {}

    pub(crate) fn drive_training(&self, o: &mut PinsOut) {
        if self.cbt_active() {
            let c = self.cbt.as_ref().unwrap();
            o.dq = Bits::new(c.ca.val, c.ca.unk);
            o.dq_oe = 0x7f;
        }
        if self.lvl_entry_t.is_some() {
            for l in 0..2 {
                if let Some(r) = self.lvl_out[l] {
                    let m = 0xffu32 << (8 * l);
                    o.dq = Bits::new((o.dq.val & !m) | if r { m } else { 0 }, o.dq.unk & !m);
                    o.dq_oe |= m;
                }
            }
        }
    }

    // ------------------------------------------------------------------ RDC / WFF / RFF
    pub(crate) fn rdc(&mut self, name: &'static str) {
        let cy = self.cycle;
        if !self.sync_ok_dir(name, true) {
            return;
        }
        self.sync_wr = false;
        let rl = self.lat.rl as u64;
        let t0 = self.t_rise.unwrap_or(self.now) + rl * self.tck_meas;
        let b33 = self.mr.get(33);
        let b34 = self.mr.get(34);
        let stream: Vec<u8> = (0..16).map(|u| if u < 8 { (b33 >> u) & 1 } else { (b34 >> (u - 8)) & 1 }).collect();
        let fixed = self.mr.get(20) & 0x80 != 0;
        let inv = [self.mr.get(31), self.mr.get(32)];
        let mut data = vec![];
        let mut dmi = vec![];
        for u in 0..16 {
            let mut w = 0u16;
            for dq in 0..16 {
                let invbit = (inv[dq / 8] >> (dq % 8)) & 1;
                let b = if fixed { 0 } else { stream[u] ^ invbit };
                w |= (b as u16) << dq;
            }
            data.push((w, 0));
            let dm = if self.mr.get(20) & 0x40 != 0 { 0 } else { stream[u] };
            dmi.push(dm | dm << 1);
        }
        let (_, _, blmax) = self.bln(false, true);
        self.sync_until = Some(cy + rl + blmax + self.wckpst_nck());
        let lm = self.lane_mask();
        for d in dmi.iter_mut() {
            *d &= lm;
        }
        self.push_read(t0, data, dmi, lm);
    }

    pub(crate) fn wff(&mut self, name: &'static str) {
        let cy = self.cycle;
        if !self.sync_ok(name) {
            return;
        }
        if self.fifo.wp >= 8 {
            self.v(Rule::FIFO_seq, Some(name), None, "WFF with all eight FIFO entries written".into());
        }
        let wl = self.lat.wl as u64;
        let t0 = self.t_rise.unwrap_or(self.now) + wl * self.tck_meas;
        self.sync_wr = true;
        self.push_write(t0, 0, 0, 0, false, false, WrKind::Fifo);
        let (_, _, blmax) = self.bln(false, true);
        self.sync_until = Some(cy + wl + blmax + self.wckpst_nck());
    }

    pub(crate) fn rff(&mut self, name: &'static str) {
        let cy = self.cycle;
        if !self.sync_ok_dir(name, true) {
            return;
        }
        self.sync_wr = false;
        let rl = self.lat.rl as u64;
        let t0 = self.t_rise.unwrap_or(self.now) + rl * self.tck_meas;
        let rp = self.fifo.rp % 8;
        let data: Vec<(u16, u16)> = if self.fifo.written[rp] { self.fifo.entries[rp].to_vec() } else { vec![(0, 0xffff); 16] };
        self.fifo.rp = (rp + 1) % 8;
        let (_, _, blmax) = self.bln(false, true);
        self.sync_until = Some(cy + rl + blmax + self.wckpst_nck());
        let lm = self.lane_mask();
        self.push_read(t0, data, vec![0; 16], lm);
    }
}
