// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The WCK / data path (docs/design/gddr6.md G3, G6): WCK crossing tracking, the WCK2CK phase detector, write sampling at the WCK crossings (JESD250D §7.7,
//! Figure 53), read / EDC drive on the WCK grid (§7.10, §7.14), CA training capture (§5.2) and the Vendor ID / temperature readout (§3.3, §7.26).
//!
//! Timing model: the device is evaluated on every input change. WCK crossings (in WCK QDR mode also WCK90 crossings) are one unit interval apart and mark the
//! data grid. A burst is anchored to the grid crossing nearest to `command CK edge + latency`; outputs are a pure function of the evaluation time.

use crate::command::WKind;
use crate::crc;
use crate::device::{Device, EdcLane, Frame, LaneWr, Mode, RdLane, WrBurst};
use crate::memory::{Addr, Cell};
use crate::pins::{Bits, PinsIn};
use crate::rules::Rule;

/// A scheduled write burst (command fields).
pub(crate) struct WrReq {
    pub kind: WKind,
    pub bank: u8,
    pub row: u32,
    pub col: u16,
    pub ap: bool,
    pub tainted: bool,
    pub training: bool,
}

/// A scheduled read burst (command fields and the CRC framing).
pub(crate) struct RdReq {
    pub bank: u8,
    pub row: u32,
    pub col: u16,
    pub crc_on: bool,
    pub crcrl: u64,
    pub tainted: bool,
    pub training: bool,
}

fn lvl(t: Bits, c: Bits, b: u32) -> Option<bool> {
    match (t.get(b), c.get(b)) {
        (Some(x), Some(y)) if x != y => Some(x),
        _ => None,
    }
}

impl Device {
    /// Align `nominal` to the data grid of lane (c, b): the WCK crossing grid, or `nominal` itself while WCK never toggled.
    pub(crate) fn grid_align(&self, c: usize, b: usize, nominal: u64) -> u64 {
        let ui = self.ui();
        match self.lanes[c][b].grid {
            Some(x0) if nominal >= x0 => x0 + (nominal - x0 + ui / 2) / ui * ui,
            Some(x0) => x0 - (x0 - nominal + ui / 2) / ui * ui,
            None => nominal,
        }
    }

    pub(crate) fn wck_active(&self, c: usize, b: usize) -> bool {
        self.lanes[c][b].last_event_ps.is_some_and(|e| self.t_now.saturating_sub(e) <= 2 * self.tck())
    }

    pub(crate) fn lanes_eval(&mut self, p: &PinsIn) {
        for c in 0..2 {
            for b in 0..2 {
                if self.lanes[c][b].enabled {
                    self.wck_track(c, b, p);
                }
            }
        }
        self.resolve_writes();
        self.drive_lanes();
    }

    fn wck_track(&mut self, c: usize, b: usize, p: &PinsIn) {
        let t = self.t_now;
        let ch = &p.ch[c];
        let new = lvl(ch.wck_t, ch.wck_c, b as u32);
        let new90 = lvl(ch.wck90_t, ch.wck90_c, b as u32);
        let qdr = self.ch[c].mr.wck_qdr();
        if let (Some(old), Some(n)) = (self.lanes[c][b].wck, new)
            && old != n
        {
            let ratio = self.ch[c].mr.wck_ratio() as u64;
            let (mrs_ps, tmrstwck) = (self.ch[c].train_mrs_ps, self.tim.ps("tMRSTWCK"));
            let training = self.ch[c].wck2ck_in;
            let mut late = false;
            // WCK frequency against MR10 OP9 (DDR: WCK = 4 x CK, QDR: 2 x CK; tolerance half a UI, defined here)
            let tck = self.tck();
            let mut ratio_err = None;
            // (only once MR10 is in force: from the MRS that enters WCK2CK training on, WCK may run at any rate before that)
            let rate_defined = self.ch[c].synced || self.ch[c].wck2ck_in;
            if n && rate_defined && let Some(lr) = self.lanes[c][b].last_rise_ps && t - lr <= tck {
                let expect = tck / ratio;
                let tol = tck / 16;
                let l = &mut self.lanes[c][b];
                if t - lr + tol < expect || t - lr > expect + tol {
                    if !l.ratio_bad {
                        l.ratio_bad = true;
                        ratio_err = Some((t - lr, expect));
                    }
                } else {
                    l.ratio_bad = false;
                }
            }
            if let Some((got, expect)) = ratio_err {
                self.viol(c, Rule::tWCK_ratio, format!("WCK{b} period {got} ps, expected {expect} ps for MR10 OP9 = {}", u8::from(qdr)));
            }
            {
                let l = &mut self.lanes[c][b];
                l.last_event_ps = Some(t);
                l.grid = Some(t);
                if n {
                    if l.reset_div {
                        l.reset_div = false;
                        l.div_phase = ratio - 1;
                        l.restart_ps = Some(t);
                        late = true;
                    }
                    l.div_phase = (l.div_phase + 1) % ratio;
                    if l.div_phase == 0 {
                        l.div_edge_ps = Some(t);
                    }
                    l.last_rise_ps = Some(t);
                }
            }
            if late && training && t < mrs_ps + tmrstwck {
                self.viol(c, Rule::tMRSTWCK, format!("WCK restarted {} ps after the MRS entering WCK2CK training, tMRSTWCK = {tmrstwck} ps", t - mrs_ps));
            }
        }
        if let Some(n) = new {
            self.lanes[c][b].wck = Some(n);
        }
        if let (Some(old), Some(n)) = (self.lanes[c][b].wck90, new90)
            && old != n
            && qdr
        {
            self.lanes[c][b].grid = Some(t);
            self.lanes[c][b].last_event_ps = Some(t);
        }
        if let Some(n) = new90 {
            self.lanes[c][b].wck90 = Some(n);
        }
    }

    /// WCK2CK phase detector at a CK rising edge (JESD250D §5.3, Figure 17, Table 24): EDC = HIGH when the divided WCK is early, LOW when late, X when aligned.
    pub(crate) fn phase_detector_at_ck(&mut self) {
        let t = self.t_now;
        let tck = self.tck() as i64;
        for c in 0..2 {
            for b in 0..2 {
                if !self.lanes[c][b].enabled {
                    continue;
                }
                let active = self.wck_active(c, b);
                let shift = self.ch[c].mr.wck_shift(b) as i64 * tck / 4;
                let pin = if self.ch[c].mr.wck_ap_balls() { 0 } else { self.cfg.options.wck2ckpin_ps as i64 };
                let eps = match self.lanes[c][b].div_edge_ps {
                    Some(d) if active => {
                        let mut e = (d as i64 + shift - t as i64 + pin).rem_euclid(tck);
                        if e > tck / 2 {
                            e -= tck;
                        }
                        Some(e)
                    }
                    _ => None,
                };
                let training = self.ch[c].wck2ck_in;
                let settle = self.lanes[c][b].restart_ps.is_some_and(|r| t < r + self.tim.ps("tWCK2TR"));
                let l = &mut self.lanes[c][b];
                l.eps = eps;
                if training {
                    l.force_out = true;
                    l.out_edc_oe = true;
                    l.out_dq_oe = false;
                    l.out_dbi_oe = false;
                    l.out_edc = match eps {
                        Some(e) if !settle && e.abs() > 1 => Some(e < 0),
                        _ => None,
                    };
                }
            }
        }
    }

    /// MR10 OP8 changed: enter or exit WCK2CK training (JESD250D §5.3).
    pub(crate) fn wck2ck_change(&mut self, c: usize, enable: bool) {
        let t = self.t_now;
        let tck = self.tck();
        if enable {
            if self.ch[c].banks.iter().any(|b| b.open) {
                self.viol(c, Rule::wck2ck_entry, "WCK2CK training entered with an active bank");
            }
            self.ch[c].wck2ck_in = true;
            self.ch[c].synced = false;
            self.ch[c].train_mrs_ps = t;
            self.ch[c].train_pll_reset_cycle = None;
            let need = self.tim.ps("tWCK2MRS");
            for b in 0..2 {
                if !self.lanes[c][b].enabled {
                    continue;
                }
                let l = &self.lanes[c][b];
                let stopped = l.wck == Some(false) && l.last_event_ps.is_none_or(|e| t.saturating_sub(e) >= 2 * tck);
                let dur = t - l.last_event_ps.unwrap_or(0);
                if stopped {
                    if dur < need {
                        self.viol(c, Rule::tWCK2MRS, format!("WCK stopped {dur} ps before the MRS, tWCK2MRS = {need} ps"));
                    }
                    self.lanes[c][b].reset_div = true;
                    self.lanes[c][b].restart_ps = None;
                }
                let l = &mut self.lanes[c][b];
                l.force_out = true;
                l.out_edc_oe = true;
                l.out_edc = None;
            }
        } else {
            let sync = self.tim.max("tWCK2CKSYNC").ps as i64;
            for b in 0..2 {
                if !self.lanes[c][b].enabled {
                    continue;
                }
                match self.lanes[c][b].eps {
                    Some(e) if e.abs() <= sync => {}
                    Some(e) => self.viol(c, Rule::tWCK2CKSYNC, format!("WCK and CK {e} ps apart at WCK2CK training exit, tWCK2CKSYNC = +-{sync} ps")),
                    None => self.viol(c, Rule::tWCK2CKSYNC, "WCK not toggling at WCK2CK training exit"),
                }
                let l = &mut self.lanes[c][b];
                l.sync_eps = l.eps.unwrap_or(0);
                l.force_out = false;
                l.out_edc_oe = false;
            }
            if self.ch[c].mr.pll_on() {
                let tlk = self.tim.nck("tLK");
                match self.ch[c].train_pll_reset_cycle {
                    Some(pc) => self.need(c, Rule::wck2ck_pll, Some(pc), tlk, "PLL/DLL reset to WCK2CK training exit (tLK)"),
                    None => self.viol(c, Rule::wck2ck_pll, "WCK2CK training exit without a PLL/DLL reset"),
                }
            }
            self.ch[c].wck2ck_in = false;
            self.ch[c].synced = true;
            self.ch[c].fifo.wptr = 0;
            self.ch[c].fifo.rptr = 0;
        }
    }

    /// READ / WRITE need a completed WCK2CK training, a toggling WCK and a WCK phase within tWCK2CK of the trained one.
    pub(crate) fn wck_ready_check(&mut self, c: usize, what: &str) {
        if !self.ch[c].synced {
            self.viol(c, Rule::wck2ck_training, format!("{what} without completed WCK2CK training"));
            return;
        }
        let drift = self.tim.max("tWCK2CK").ps as i64;
        for b in 0..2 {
            if !self.lanes[c][b].enabled {
                continue;
            }
            if !self.wck_active(c, b) {
                self.viol(c, Rule::wck2ck_training, format!("{what} while WCK{b} is not toggling"));
                continue;
            }
            let l = &self.lanes[c][b];
            if let Some(e) = l.eps
                && (e - l.sync_eps).abs() > drift
            {
                let msg = format!("{what}: WCK{b} phase moved {} ps from the trained value, tWCK2CK = +-{drift} ps", e - l.sync_eps);
                self.viol(c, Rule::tWCK2CK, msg);
            }
        }
    }

    pub(crate) fn read_bus_note(&mut self, c: usize, _start: u64, end: u64) {
        self.ch[c].rd_bus_end = self.ch[c].rd_bus_end.max(end);
    }

    pub(crate) fn write_bus_check(&mut self, c: usize, start: u64) {
        if start < self.ch[c].rd_bus_end {
            let e = self.ch[c].rd_bus_end;
            self.viol(c, Rule::bus, format!("write data due at cycle {start} while read data occupies the bus until cycle {e}"));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------ writes

    pub(crate) fn sched_write(&mut self, c: usize, req: WrReq, t_r: u64, wl: u64) {
        let WrReq { kind, bank, row, col, ap, tainted, training } = req;
        let nom = t_r + wl * self.tck();
        let id = self.ch[c].next_burst_id;
        self.ch[c].next_burst_id += 1;
        let mut lanes: [LaneWr; 2] = Default::default();
        for (b, lw) in lanes.iter_mut().enumerate() {
            lw.active = self.lanes[c][b].enabled;
            lw.origin = self.grid_align(c, b, nom);
        }
        let burst = WrBurst {
            id,
            kind,
            training,
            bank,
            row,
            col,
            ap,
            ce: true,
            cmd_cycle: self.cycle,
            t_cmd: t_r,
            start_ps: nom,
            mask: [0; 2],
            mask_cycles_left: kind.mask_cycles(),
            mask_got: 0,
            tainted,
            lanes,
        };
        self.ch[c].wr_bursts.push(burst);
    }

    fn hist_at(&self, c: usize, t: u64) -> (Bits, Bits) {
        let mut v = (Bits::x(16), Bits::x(2));
        for (ht, dq, dbi) in self.hist[c].iter() {
            if *ht <= t {
                v = (*dq, *dbi);
            } else {
                break;
            }
        }
        v
    }

    fn hist_changes(&self, c: usize, lo: u64, hi: u64) -> bool {
        self.hist[c].iter().any(|(ht, _, _)| *ht > lo && *ht <= hi)
    }

    pub(crate) fn resolve_writes(&mut self) {
        let t = self.t_now;
        let ui = self.ui() as i64;
        let tdivw = self.tim.row("tDIVW").and_then(|r| r.min).map_or(0, |x| x.ps) as i64;
        let half = tdivw / 2;
        let off = self.cfg.options.wck2dqi_ps as i64;
        let eye = self.cfg.options.eye;
        let strict_x = self.cfg.options.strict_x;
        for c in 0..2 {
            let mut finished = vec![];
            for bi in 0..self.ch[c].wr_bursts.len() {
                for b in 0..2usize {
                    loop {
                        let burst = &self.ch[c].wr_bursts[bi];
                        let lw = &burst.lanes[b];
                        if !lw.active || lw.done {
                            break;
                        }
                        let n = lw.taken as i64;
                        let s = lw.origin as i64 + n * ui + off;
                        if (t as i64) < s + half + 1 {
                            break;
                        }
                        let (dq, dbi) = self.hist_at(c, s.max(0) as u64);
                        let hit = eye && self.hist_changes(c, (s - half).max(0) as u64, (s + half) as u64);
                        let mut v = ((dq.val >> (8 * b)) & 0xFF) as u8;
                        let mut u = ((dq.unk >> (8 * b)) & 0xFF) as u8;
                        let mut dv = (dbi.val >> b) & 1 == 1;
                        let mut du = (dbi.unk >> b) & 1 == 1;
                        if !self.ch[c].mr.wdbi() {
                            // write DBI disabled: DBI_n is not sampled, its level counts as HIGH in the CRC (JESD250D §7.14)
                            dv = true;
                            du = false;
                        }
                        if hit {
                            u = 0xFF;
                            du = true;
                            v = 0;
                            dv = false;
                        }
                        let (xrep, erep);
                        {
                            let lw = &mut self.ch[c].wr_bursts[bi].lanes[b];
                            let k = lw.taken as usize;
                            lw.dq[k] = v;
                            lw.dq_unk[k] = u;
                            lw.dbi[k] = dv;
                            lw.dbi_unk[k] = du;
                            lw.taken += 1;
                            erep = hit && lw.resolved & 1 == 0;
                            xrep = !hit && (u != 0 || du) && lw.resolved & 2 == 0;
                        if erep {
                                lw.resolved |= 1;
                            }
                            if xrep {
                                lw.resolved |= 2;
                            }
                            if lw.taken == 16 {
                                lw.done = true;
                            }
                        }
                        if erep {
                            self.viol(c, Rule::tDIVW, format!("DQ/DBI_n of byte {b} changed within tDIVW = {tdivw} ps of the sample point (beat {n})"));
                        }
                        if xrep && strict_x {
                            self.viol(c, Rule::x_data, format!("X/Z on DQ/DBI_n of byte {b} at beat {n} of a write burst"));
                        }
                    }
                }
                let bu = &self.ch[c].wr_bursts[bi];
                let alldone = bu.lanes.iter().all(|l| !l.active || l.done);
                let committed = bu.lanes.iter().any(|l| l.resolved & 4 != 0);
                if alldone && !committed {
                    finished.push(bi);
                }
            }
            for bi in finished {
                self.commit_write(c, bi);
                for l in self.ch[c].wr_bursts[bi].lanes.iter_mut() {
                    l.resolved |= 4;
                }
            }
        }
    }

    fn commit_write(&mut self, c: usize, bi: usize) {
        let bu = self.ch[c].wr_bursts[bi].clone();
        let crcwl = self.ch[c].mr.crcwl().unwrap_or(10) as u64;
        let (wcrc, half, wdbi) = (self.ch[c].mr.wrcrc(), self.ch[c].mr.edc_half(), self.ch[c].mr.wdbi());
        let tck = self.tck();
        let addr = Addr { bank: bu.bank, row: bu.row, col: bu.col };
        for b in 0..2usize {
            let lw = &bu.lanes[b];
            if !lw.active {
                continue;
            }
            let mut dbi_b = [true; 16];
            let mut gunk = [false; 2];
            for (k, d) in dbi_b.iter_mut().enumerate() {
                *d = lw.dbi[k] || lw.dbi_unk[k];
                if lw.dq_unk[k] != 0 || lw.dbi_unk[k] {
                    gunk[k / 8] = true;
                }
            }
            if bu.training {
                let f = &mut self.ch[c].fifo;
                let w = f.wptr;
                f.dq[w][b] = std::array::from_fn(|k| lw.dq[k] & !lw.dq_unk[k]);
                f.dbi[w][b] = dbi_b;
                continue;
            }
            if wcrc {
                let bits = crc::edc_bits(&lw.dq, &dbi_b, half);
                let mut ob = [None; 16];
                for k in 0..16 {
                    let unk = if half { gunk[0] || gunk[1] } else { gunk[k / 8] };
                    ob[k] = if unk { None } else { Some(bits[k]) };
                }
                let e = EdcLane { start_ps: lw.origin + crcwl * tck, bits: ob, k: 0 };
                let q = &mut self.lanes[c][b].edc;
                let pos = q.iter().position(|x| x.start_ps > e.start_ps).unwrap_or(q.len());
                q.insert(pos, e);
            }
            // array data: undo DBI, apply masks
            let mut cell = Cell { val: [0; 16], unk: [0; 16] };
            for k in 0..16 {
                let (mut v, mut u) = (lw.dq[k], lw.dq_unk[k]);
                if wdbi {
                    if lw.dbi_unk[k] {
                        u = 0xFF;
                    } else if !lw.dbi[k] {
                        v = !v;
                    }
                }
                if bu.tainted {
                    u = 0xFF;
                }
                cell.val[k] = ((v & !u) as u16) << (8 * b);
                cell.unk[k] = (u as u16) << (8 * b);
            }
            let beat_mask = !bu.mask[b];
            self.mem[c].write(addr, &cell, 0xFFu16 << (8 * b), beat_mask);
        }
        if bu.training {
            let f = &mut self.ch[c].fifo;
            f.wptr = (f.wptr + 1) % 6;
        }
    }

    pub(crate) fn expire_bursts(&mut self) {
        for c in 0..2 {
            self.ch[c].wr_bursts.retain(|b| !b.lanes.iter().any(|l| l.resolved & 4 != 0));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------- reads

    pub(crate) fn sched_read(&mut self, c: usize, req: RdReq, t_r: u64, rl: u64) {
        let RdReq { bank, row, col, crc_on, crcrl, tainted, training } = req;
        let nom = t_r + rl * self.tck();
        // earlier writes to the array must be in (tWTR keeps the data order legal)
        self.resolve_writes();
        let cell = if training { Cell { val: [0; 16], unk: [0; 16] } } else { self.mem[c].read(Addr { bank, row, col }) };
        let (rdbi, half) = (self.ch[c].mr.rdbi(), self.ch[c].mr.edc_half());
        let tck = self.tck();
        for b in 0..2usize {
            if !self.lanes[c][b].enabled {
                continue;
            }
            let start = self.grid_align(c, b, nom);
            let mut dq = [0u8; 16];
            let mut unk = [0u8; 16];
            let mut dbi: [Option<bool>; 16] = [Some(true); 16];
            let mut edcb = [false; 16];
            if training {
                let f = &self.ch[c].fifo;
                for k in 0..16 {
                    dq[k] = f.dq[f.rptr][b][k];
                    dbi[k] = Some(if rdbi { f.dbi[f.rptr][b][k] } else { true });
                    edcb[k] = f.edc[f.rptr][b][k];
                }
            } else {
                for k in 0..16 {
                    let mut v = ((cell.val[k] >> (8 * b)) & 0xFF) as u8;
                    let mut u = ((cell.unk[k] >> (8 * b)) & 0xFF) as u8;
                    if tainted {
                        u = 0xFF;
                    }
                    if rdbi {
                        if u != 0 {
                            dbi[k] = None;
                        } else if v.count_zeros() > 4 {
                            v = !v;
                            dbi[k] = Some(false);
                        }
                    }
                    dq[k] = v;
                    unk[k] = u;
                }
            }
            if crc_on {
                let dbib: [bool; 16] = std::array::from_fn(|k| dbi[k].unwrap_or(true));
                let mut ob: [Option<bool>; 16] = [None; 16];
                if training {
                    for k in 0..16 {
                        ob[k] = Some(edcb[k]);
                    }
                } else {
                    let bits = crc::edc_bits(&dq, &dbib, half);
                    let g = [0usize, 1].map(|g| (0..8).any(|k| unk[g * 8 + k] != 0 || dbi[g * 8 + k].is_none()));
                    for k in 0..16 {
                        let u = if half { g[0] || g[1] } else { g[k / 8] };
                        ob[k] = if u { None } else { Some(bits[k]) };
                    }
                }
                let e = EdcLane { start_ps: start + crcrl * tck, bits: ob, k: 0 };
                let q = &mut self.lanes[c][b].edc;
                let pos = q.iter().position(|x| x.start_ps > e.start_ps).unwrap_or(q.len());
                q.insert(pos, e);
            }
            let r = RdLane { start_ps: start, dq, unk, dbi, drive_dbi: rdbi, beat: 0 };
            let q = &mut self.lanes[c][b].rd;
            let pos = q.iter().position(|x| x.start_ps > r.start_ps).unwrap_or(q.len());
            q.insert(pos, r);
        }
    }

    /// Recompute the data outputs of every lane at `t_now`.
    fn drive_lanes(&mut self) {
        let t = self.t_now;
        let ui = self.ui();
        let hold_from = self.rst.rise_ps.map_or(u64::MAX, |r| r + self.tim.ps("tATH"));
        for c in 0..2 {
            let normal = matches!(self.ch[c].mode, Mode::Normal);
            let cadt = self.ch[c].cadt != 0;
            let (hold, inv, hiz) = (self.ch[c].mr.edc_hold(), self.ch[c].mr.edc_inv(), self.ch[c].mr.edc_hiz());
            for b in 0..2usize {
                if !self.lanes[c][b].enabled {
                    continue;
                }
                let toggling = self.wck_active(c, b);
                let l = &mut self.lanes[c][b];
                if l.force_out {
                    continue;
                }
                l.out_dq_oe = false;
                l.out_dbi_oe = false;
                l.out_edc_oe = false;
                if !normal {
                    l.rd.clear();
                    l.edc.clear();
                    continue;
                }
                while let Some(f) = l.rd.front() {
                    let end = f.start_ps + 16 * ui;
                    if t >= end {
                        l.post = f.drive_dbi;
                        l.post_until = end + ui;
                        l.rd.pop_front();
                    } else {
                        break;
                    }
                }
                if let Some(v) = l.info_dq {
                    l.out_dq_oe = true;
                    l.out_dq = v;
                    l.out_dq_unk = 0;
                } else if let Some(f) = l.rd.front().filter(|f| t >= f.start_ps) {
                    let k = ((t - f.start_ps) / ui) as usize;
                    l.out_dq_oe = true;
                    l.out_dq = f.dq[k];
                    l.out_dq_unk = f.unk[k];
                    if f.drive_dbi {
                        l.out_dbi_oe = true;
                        l.out_dbi = f.dbi[k];
                    }
                } else if t < l.post_until {
                    l.out_dq_oe = true;
                    l.out_dq = 0xFF;
                    l.out_dq_unk = 0;
                    if l.post {
                        l.out_dbi_oe = true;
                        l.out_dbi = Some(true);
                    }
                }
                while let Some(f) = l.edc.front() {
                    if t >= f.start_ps + 16 * ui {
                        l.edc.pop_front();
                    } else {
                        break;
                    }
                }
                if let Some(f) = l.edc.front().filter(|f| t >= f.start_ps) {
                    let k = ((t - f.start_ps) / ui) as usize;
                    l.out_edc_oe = true;
                    l.out_edc = f.bits[k];
                } else if toggling && !cadt && !hiz && t >= hold_from {
                    let k = ((t / ui) % 4) as u32;
                    let mut bit = (hold >> k) & 1 == 1;
                    if inv && b == 1 {
                        bit = !bit;
                    }
                    l.out_edc_oe = true;
                    l.out_edc = Some(bit);
                }
            }
        }
    }

    // --------------------------------------------------------------------------------------------------------------------------- CA training

    pub(crate) fn cat_capture(&mut self, c: usize, _rca: u16, _fca: u16) {
        let tmod = self.tim.nck("tMOD");
        self.need(c, Rule::cat_pass, self.ch[c].last_mrs, tmod, "MR15 to CAT (tMOD)");
        // A CAT command is the first CKE_n HIGH cycle of a CKE_n pulse (Table 30), so two CAT commands are always at least two clocks apart by encoding:
        // the "CAT min spacing 2 tCK" part of the rule cannot be violated and has no separate check.
        let Some((r, f)) = self.ch[c].raw else { return };
        let mode = self.ch[c].mr.cadt();
        let cabi_en = self.ch[c].mr.cabi();
        let (mut v, mut u, mut dbi, mut edc): (u8, u8, Option<bool>, Option<bool>) = (0, 0, None, None);
        let bit = |fr: &Frame, i: u32| -> Option<bool> {
            if (fr.ca_unk >> i) & 1 == 1 { None } else { Some((fr.ca >> i) & 1 == 1) }
        };
        match mode {
            1 | 2 => {
                let fr = if mode == 1 { r } else { f };
                for i in 0..8 {
                    match bit(&fr, i) {
                        Some(x) => v |= (x as u8) << i,
                        None => u |= 1 << i,
                    }
                }
                dbi = bit(&fr, 8);
                edc = bit(&fr, 9);
            }
            3 => {
                u = 0xFF;
                for (fr, dq_cabi, dq_ca10) in [(&r, 7u32, 6u32), (&f, 5, 4)] {
                    let cabi = if cabi_en { fr.cabi_n } else { None };
                    if let Some(x) = cabi {
                        u &= !(1 << dq_cabi);
                        v |= (x as u8) << dq_cabi;
                    }
                    if let Some(x) = bit(fr, 10) {
                        u &= !(1 << dq_ca10);
                        v |= (x as u8) << dq_ca10;
                    }
                }
            }
            _ => {}
        }
        let l = &mut self.lanes[c][c];
        l.force_out = true;
        l.out_dq_oe = true;
        l.out_dq = v;
        l.out_dq_unk = u;
        l.out_dbi_oe = true;
        l.out_dbi = dbi;
        l.out_edc_oe = true;
        l.out_edc = edc;
    }

    pub(crate) fn mr15(&mut self, c: usize, old: u16, op: u16) {
        let new = ((op >> 2) & 3) as u32;
        let was = ((old >> 2) & 3) as u32;
        self.ch[c].cadt = new;
        if was == 0 && new != 0 {
            let l = &mut self.lanes[c][c];
            l.force_out = true;
            l.out_dq_oe = true;
            l.out_dq = 0;
            l.out_dq_unk = 0xFF;
            l.out_dbi_oe = true;
            l.out_dbi = None;
            l.out_edc_oe = true;
            l.out_edc = None;
        }
        if new == 0 && was != 0 {
            for b in 0..2 {
                let l = &mut self.lanes[c][b];
                l.force_out = false;
                l.out_dq_oe = false;
                l.out_dbi_oe = false;
                l.out_edc_oe = false;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------- info readout

    /// MR3 OP[7:6]: Vendor ID1 / temperature / Vendor ID2 on DQ (JESD250D §3.3 Tables 5-6, §7.26 Table 54). Values are DEFINED HERE (README gap 6).
    pub(crate) fn info_readout(&mut self, c: usize, _old: u16, op: u16) {
        let info = (op >> 6) & 3;
        let dens = match self.cfg.density {
            crate::config::Density::Gb8 => 1u16,
            crate::config::Density::Gb12 => 2,
            crate::config::Density::Gb16 => 3,
            crate::config::Density::Gb24 => 4,
            crate::config::Density::Gb32 => 5,
        };
        let id1: u16 = (dens << 8) | (3 << 13);
        let id2: u16 = (1 << 1) | (1 << 2);
        let temp = ((self.cfg.options.temp_c.clamp(-40, 120) + 40) / 2) as u8;
        for b in 0..2 {
            self.lanes[c][b].info_dq = match info {
                1 => Some((id1 >> (8 * b)) as u8),
                3 => Some((id2 >> (8 * b)) as u8),
                2 => Some(temp),
                _ => None,
            };
        }
    }
}
