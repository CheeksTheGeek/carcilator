// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training functions: command bus training mode 1 (§4.2.2), WCK2CK leveling (§4.2.5), read DQ calibration (§4.2.9), write / read FIFO (§4.2.10).

use crate::device::{lim, lit, Device, WrKind};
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
    /// CBT mode 2 (MR13 OP[6] at entry, §4.2.2.4): DMI[0] strobes DQ[6:0] into VREF(CA); the CA pattern is output on DQ[6:0] from a CS-high sample until DMI[0] is low.
    pub mode2: bool,
    /// DQ[6:0] (value, unknown mask) seen last, the time they last changed.
    pub dq_prev: Option<(u8, u8)>,
    pub dq_chg_t: Option<u64>,
    pub dmi_prev: Option<bool>,
    pub dmi_hi_t: Option<u64>,
    pub dmi_lo_t: Option<u64>,
    /// The VREF(CA) code of the training set point, the time it was last updated and whether the last update was a step of 2 or more.
    pub vref: Option<u8>,
    pub vref_t: Option<u64>,
    pub vref_long: bool,
    pub ca_out: bool,
    pub last_ca_t: Option<u64>,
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
            mode2: self.mr.cbt_mode2(),
            dq_prev: None,
            dq_chg_t: None,
            dmi_prev: None,
            dmi_hi_t: None,
            dmi_lo_t: None,
            vref: None,
            vref_t: None,
            vref_long: true,
            ca_out: false,
            last_ca_t: None,
        });
    }

    /// 12 nWCK (one WCK period is tCK / CKR) and the printed 5 ns / 20 ns floors of the CBT mode 2 items (Table 31).
    fn cbt2_ps(&self, row: &str, floor_ns: u64) -> u64 {
        let _ = floor_ns;
        self.tm_ps(row).max(12 * self.tck_meas / self.mode.ckr as u64)
    }

    /// CBT mode 2 pins: DQ[6:0] (inputs for VREF(CA) between DMI[0] strobes) and DMI[0] (the strobe). A DMI[0] rising edge latches DQ[6:0] into VREF(CA); DMI[0] low turns the
    /// DQ[6:0] outputs off. The WCK sampling of DMI[0] / DQ7 is treated as the edge itself (defined here: WCK is required valid and toggling, tCBTWCKPRE_static is checked).
    pub(crate) fn cbt2_pins(&mut self, t: u64, p: &PinsIn) {
        let Some(c) = self.cbt.as_ref() else { return };
        if !c.mode2 || c.dq7_hi_t.is_none() || c.exit_t.is_some() {
            return;
        }
        let hold = lim(Rule::tDHtrain, self.cbt2_ps("tDHtrain", 5));
        let setup = lim(Rule::tDStrain, self.cbt2_ps("tDStrain", 5));
        let dq = ((p.dq.val & 0x7f) as u8, (p.dq.unk & 0x7f) as u8);
        let out = c.ca_out;
        let mut dq_changed = false;
        if !out && c.dq_prev != Some(dq) {
            dq_changed = true;
        }
        let dmi = p.dmi.get(0);
        let (hi_edge, lo_edge) = (dmi == Some(true) && c.dmi_prev != Some(true), dmi == Some(false) && c.dmi_prev == Some(true));
        let (hi_t, lo_t, dq7_t, last_ca) = (c.dmi_hi_t, c.dmi_lo_t, c.dq7_hi_t.unwrap(), c.last_ca_t);
        let (dq_chg_t, vref, vref_t, vref_long) = (c.dq_chg_t, c.vref, c.vref_t, c.vref_long);
        let _ = (vref_t, vref_long);
        if dq_changed {
            if let Some(h) = hi_t {
                if t.saturating_sub(h) < hold && c.dq_prev.is_some() {
                    self.v(Rule::tDHtrain, None, None, format!("DQ[6:0] changed {} ps after the DMI[0] strobe, tDHtrain = {hold} ps", t - h));
                }
            }
        }
        if hi_edge {
            let need = lim(Rule::tDQ72DQ, self.tm_ps("tDQ72DQ"));
            if t.saturating_sub(dq7_t) < need {
                self.v(Rule::tDQ72DQ, None, None, format!("DMI[0] strobe {} ps after DQ7 high, tDQ72DQ = {need} ps", t - dq7_t));
            }
            if let Some(chg) = dq_chg_t {
                if t.saturating_sub(chg) < setup {
                    self.v(Rule::tDStrain, None, None, format!("DQ[6:0] changed {} ps before the DMI[0] strobe, tDStrain = {setup} ps", t - chg));
                }
            }
            if let Some(l) = lo_t {
                let need = lim(Rule::tCBTRTW, self.cbt2_ps("tCBTRTW", 20));
                if t.saturating_sub(l) < need {
                    self.v(Rule::tCBTRTW, None, None, format!("DMI[0] strobe {} ps after DMI[0] low, tCBTRTW = {need} ps", t - l));
                }
            }
        }
        if lo_edge {
            if let Some(ca) = last_ca {
                let need = lim(Rule::tCA2DMIL, self.tm_ps("tCA2DMIL"));
                if t.saturating_sub(ca) < need {
                    self.v(Rule::tCA2DMIL, None, None, format!("DMI[0] low {} ps after the CBT command, tCA2DMIL = {need} ps", t - ca));
                }
            }
            if let Some(h) = hi_t {
                if t.saturating_sub(h) < hold {
                    self.v(Rule::tDHtrain, None, None, format!("DMI[0] high for {} ps, tDHtrain = {hold} ps", t - h));
                }
            }
        }
        let c = self.cbt.as_mut().unwrap();
        if dq_changed {
            c.dq_prev = Some(dq);
            c.dq_chg_t = Some(t);
        }
        c.dmi_prev = dmi;
        if hi_edge {
            c.dmi_hi_t = Some(t);
            if dq.1 == 0 {
                let new = dq.0;
                c.vref_long = match vref {
                    Some(o) => (o as i32 - new as i32).abs() >= 2,
                    None => true,
                };
                c.vref = Some(new);
                c.vref_t = Some(t);
            }
        }
        if lo_edge {
            c.dmi_lo_t = Some(t);
            c.ca_out = false;
            c.dq_prev = None;
            c.dq_chg_t = None;
        }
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
        self.cbt2_pins(t, p);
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
        let mode2 = self.cbt.as_ref().unwrap().mode2;
        if mode2 {
            // §4.2.2.4 step 3: at least one VREF(CA) setting before the CA training; step 4: it settles for tVREFCA_long (tVREFCA_short for a single step)
            let (vref, vref_t, long) = {
                let c = self.cbt.as_ref().unwrap();
                (c.vref, c.vref_t, c.vref_long)
            };
            match (vref, vref_t) {
                (Some(_), Some(vt)) => {
                    let base = if long { 250_000 } else { 200_000 };
                    let need = lim(Rule::tVREFCA, base + self.tck_meas / 2);
                    if t.saturating_sub(vt) < need {
                        self.v(Rule::tVREFCA, None, None, format!("CA pattern {} ps after the VREF(CA) update, settling time {need} ps", t - vt));
                    }
                }
                _ => self.v(Rule::CBT_mode, None, None, "CBT mode 2: CA training before any VREF(CA) setting (§4.2.2.4 step 3)".into()),
            }
            if let Some(c) = self.cbt.as_mut() {
                c.ca_out = true;
                c.last_ca_t = Some(t);
            }
        }
        if mode2 {
            if let Some(l) = last {
                let _ = l;
                let need = self.nck("tCACD");
                self.chk(Rule::tCACD, last, need, "CBT", None, "CA pattern to CA pattern");
            }
        } else if last.is_none() {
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
                let need = lim(Rule::tCBTWCKPRE_static, self.nck("tCBTWCKPRE_static") * self.tck_meas);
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
            if !c.mode2 || c.ca_out {
                o.dq = Bits::new(c.ca.val, c.ca.unk);
                o.dq_oe = 0x7f;
            }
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
        if self.fifo.wp as u64 >= lit("FIFO_depth", 8) {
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
