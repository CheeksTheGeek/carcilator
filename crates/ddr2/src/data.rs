// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The data path (JESD79-2F §3.6): READ / WRITE commands, write capture on DQS, read drive, the DM mask and the OCD drive mode.

use crate::config::Width;
use crate::device::{Device, Rank};
use crate::memory::Addr;
use crate::mr::{Ocd, burst_col};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;
use crate::timing::nck_ceil;

/// One captured write beat of one lane.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Beat {
    pub dq: Bits,
    pub dm: Bits,
}

#[derive(Clone, Debug)]
pub(crate) struct WriteBurst {
    pub cmd_cycle: u64,
    pub bank: u32,
    pub row: u32,
    pub col: u32,
    /// Effective burst length (4 when a BL8 burst was interrupted).
    pub bl: u32,
    pub bt: crate::mr::BurstType,
    /// Time of the CK edge the first DQS rising edge is aligned to.
    pub e_ps: i64,
    pub beats: Vec<Vec<Option<Beat>>>,
    pub next: Vec<u32>,
    pub committed: bool,
    pub strobe_bad: bool,
    pub x_reported: bool,
}

impl WriteBurst {
    /// The burst still expects data at cycle `n` (until two clocks after its last beat).
    pub fn active_until(&self, _n: u64) -> bool {
        !self.committed
    }
    fn done(&self) -> bool {
        self.next.iter().all(|&k| k >= self.bl)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ReadBurst {
    /// Half index (2 x cycle + phase) of the first beat.
    pub start_half: u64,
    pub bl: u32,
    pub data: Vec<Bits>,
    pub end_cycle: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Lane {
    /// DQS level: None = unknown / undriven.
    pub state: Option<bool>,
    pub low_since: Option<u64>,
    pub last_rise: Option<u64>,
    pub last_fall: Option<u64>,
    pub dq_change: Option<u64>,
    pub last_capture: Option<u64>,
    pub bit_change: [Option<u64>; 8],
    pub dm_change: Option<u64>,
    /// Index into `Device::writes` ids: the burst this lane is capturing.
    pub cur: Option<u64>,
    pub post_watch: Option<u64>,
}

impl Device {
    fn burst_cols(&self, col: u32, bl: u32, bt: crate::mr::BurstType) -> Vec<u32> {
        let mask = if bl == 4 { 3 } else { 7 };
        (0..bl).map(|i| (col & !mask) | burst_col(bl, bt, col & mask, i)).collect()
    }

    fn col_ok(&mut self, ba: u32, col: u32) -> bool {
        if col >= (1 << self.geo.col_bits) {
            self.report(Rule::cmd_illegal, Some(ba), format!("column {col} outside {} column bits", self.geo.col_bits));
            return false;
        }
        true
    }

    fn column_gate(&mut self, ba: u32, read: bool) -> bool {
        if ba >= self.geo.banks {
            self.report(Rule::cmd_illegal, Some(ba), format!("bank address {ba} does not exist"));
            return false;
        }
        let b = self.banks[ba as usize].clone();
        if b.row.is_none() {
            self.report(Rule::state, Some(ba), format!("{} to a bank with no open row", if read { "RD" } else { "WR" }));
            return false;
        }
        // tRCD with posted CAS: the command may precede the internal tRCD by AL, and follows the ACT by at least one clock
        let need = (self.nrcd() - self.lat.al).max(1);
        self.need(Rule::tRCD, b.act, need, Some(ba), "ACT to RD/WR");
        true
    }

    pub(crate) fn cmd_rd(&mut self, n: u64, ba: u32, col: u32, ap: bool) {
        if !self.column_gate(ba, true) || !self.col_ok(ba, col) {
            return;
        }
        let bl = self.bl();
        let mut x_data = !self.tm_ok_for_read();
        if let Some(dl) = self.dll_lock
            && n < dl
        {
            self.report(Rule::dll_lock, Some(ba), format!("READ {} nCK before the DLL is locked", dl - n));
            x_data = true;
        }
        self.trace_line(|| format!("RD ba{ba} col {col} ap {ap}"));
        let bank = self.banks[ba as usize].clone();
        if let Some(a) = bank.act
            && (n as i64) < a as i64 + (self.nrcd() - self.lat.al).max(1)
        {
            x_data = true;
        }
        // column command spacing
        let tccd = self.nck("tCCD");
        if let Some((pc, pbl, pap)) = self.last_rd {
            let gap = n as i64 - pc as i64;
            if !self.need(Rule::tCCD, Some(pc), tccd, Some(ba), "RD to RD") {
            } else if (pbl == 8 && gap == 2 && pap) || (pbl == 8 && gap == 3) || (pbl == 8 && pap && gap < 4) {
                self.report(Rule::rd_interrupt, Some(ba), format!("RD {gap} nCK after a BL8 read that cannot be interrupted there"));
            } else if pbl == 8 && gap == 2 && !pap {
                // the previous burst ends after four beats
                if let Some(r) = self.reads.iter_mut().rev().find(|r| r.end_cycle > n) {
                    r.bl = 4;
                    r.data.truncate(4);
                    r.end_cycle = pc + (self.lat.rl() + 2) as u64;
                }
            }
        }
        if let Some((wc, wbl, _)) = self.last_wr {
            let g = self.lat.cl - 1 + (wbl as i64) / 2 + self.nck("tWTR");
            self.need(Rule::tWTR, Some(wc), g, Some(ba), "WR to RD");
        }
        let row = bank.row.unwrap();
        let cols = self.burst_cols(col, bl as u32, self.mr.burst_type());
        let mask = self.dq_mask();
        let data: Vec<Bits> = cols
            .iter()
            .map(|&c| if x_data { Bits::x(self.cfg.width.dq_bits()) } else { self.mem.read(Addr { ba, row, col: c }).masked(mask) })
            .collect();
        let start_half = 2 * (n + self.lat.rl() as u64);
        let end_cycle = n + self.lat.rl() as u64 + bl as u64 / 2;
        self.reads.push(ReadBurst { start_half, bl: bl as u32, data, end_cycle });
        self.last_rd = Some((n, bl as u32, ap));
        let bk = &mut self.banks[ba as usize];
        bk.last_rd = Some((n, bl as u32));
        bk.rd_busy_until = bk.rd_busy_until.max(end_cycle);
        if ap {
            let nrtp = self.nck("tRTP").max(2);
            let mut pre = n as i64 + self.lat.al + bl / 2 + nrtp - 2;
            let nras = nck_ceil(self.tm.tras_ps, self.tck_ps);
            if let Some(a) = bank.act {
                pre = pre.max(a as i64 + nras);
            }
            let nrp = self.nrp();
            let bk = &mut self.banks[ba as usize];
            bk.pre = Some(pre as u64);
            bk.pre_n = nrp;
            bk.pre_all = false;
            bk.pre_from_wra = false;
            bk.row = None;
        }
    }

    fn tm_ok_for_read(&self) -> bool {
        true
    }

    pub(crate) fn cmd_wr(&mut self, n: u64, ba: u32, col: u32, ap: bool) {
        if !self.column_gate(ba, false) || !self.col_ok(ba, col) {
            return;
        }
        let bl = self.bl();
        let tccd = self.nck("tCCD");
        if let Some((pc, pbl, pap)) = self.last_wr {
            let gap = n as i64 - pc as i64;
            if !self.need(Rule::tCCD, Some(pc), tccd, Some(ba), "WR to WR") {
            } else if (pbl == 8 && gap == 3) || (pbl == 8 && pap && gap < 4) {
                self.report(Rule::wr_interrupt, Some(ba), format!("WR {gap} nCK after a BL8 write that cannot be interrupted there"));
            } else if pbl == 8 && gap == 2 && !pap
                && let Some(w) = self.writes.iter_mut().rev().find(|w| w.cmd_cycle == pc)
            {
                w.bl = 4;
                for b in self.banks.iter_mut() {
                    if let Some(we) = b.last_wr_end
                        && we == pc + self.lat.wl() as u64 + 4
                    {
                        b.last_wr_end = Some(pc + self.lat.wl() as u64 + 2);
                    }
                }
            }
        }
        if let Some((rc, rbl, _)) = self.last_rd {
            let g = rbl as i64 / 2 + 2;
            self.need(Rule::tRTW, Some(rc), g, Some(ba), "RD to WR");
        }
        self.trace_line(|| format!("WR ba{ba} col {col} ap {ap}"));
        let bank = self.banks[ba as usize].clone();
        let row = bank.row.unwrap();
        let wl = self.lat.wl();
        let e_ps = self.ck_time(n + wl as u64);
        let lanes = self.cfg.width.lanes();
        self.writes.push(WriteBurst {
            cmd_cycle: n,
            bank: ba,
            row,
            col,
            bl: bl as u32,
            bt: self.mr.burst_type(),
            e_ps,
            beats: vec![vec![None; 8]; lanes],
            next: vec![0; lanes],
            committed: false,
            strobe_bad: false,
            x_reported: false,
        });
        self.last_wr = Some((n, bl as u32, ap));
        let end = n + wl as u64 + bl as u64 / 2;
        let nwr_mr = self.lat.wr;
        let bk = &mut self.banks[ba as usize];
        bk.last_wr_end = Some(end);
        bk.last_wr = Some((ba, row, col));
        bk.wr_busy_until = bk.wr_busy_until.max(end);
        if ap {
            let mut pre = end as i64 + nwr_mr;
            let nras = nck_ceil(self.tm.tras_ps, self.tck_ps);
            if let Some(a) = bank.act {
                pre = pre.max(a as i64 + nras);
            }
            let nrp = self.nrp();
            let bk = &mut self.banks[ba as usize];
            bk.pre = Some(pre as u64);
            bk.pre_n = nrp;
            bk.pre_all = false;
            bk.pre_from_wra = true;
            bk.row = None;
        }
    }

    // ------------------------------------------------------------------ write data capture

    /// Track DQ / DM changes (setup bookkeeping, hold and pulse width checks).
    pub(crate) fn track_dq(&mut self, t: u64, p: &PinsIn) {
        if self.driving || !matches!(self.rank, Rank::Active | Rank::Init) {
            return;
        }
        let tdh = self.tm.t("tDH(base)").ps as u64;
        let tdipw = self.tm.frac("tDIPW").0.map_or(0, |f| (f * self.tck_ps / 1_000_000) as u64);
        let lanes = self.cfg.width.lanes();
        let mut hold: Option<(usize, u64)> = None;
        let mut pw: Option<usize> = None;
        for l in 0..lanes {
            let mask = self.lane_dq_mask(l);
            let ch_dq = p.dq.diff(&self.pins.dq, mask);
            let ch_dm = p.dm.diff(&self.pins.dm, 1 << l);
            if ch_dq == 0 && ch_dm == 0 {
                continue;
            }
            let lane = &mut self.lanes[l];
            if let Some(te) = lane.last_capture
                && t >= te
                && t - te < tdh
            {
                hold.get_or_insert((l, t - te));
            }
            let recent = lane.last_capture.is_some_and(|te| t - te < 3 * self.tck_ps as u64) || self.writes.iter().any(|w| !w.committed);
            let sh = if self.cfg.width == Width::X16 { 8 * l as u32 } else { 0 };
            for bit in 0..8u32 {
                if (ch_dq >> (sh + bit)) & 1 == 1 {
                    if recent && let Some(c) = lane.bit_change[bit as usize] && t - c < tdipw {
                        pw.get_or_insert(l);
                    }
                    lane.bit_change[bit as usize] = Some(t);
                }
            }
            if ch_dm != 0 {
                if recent && let Some(c) = lane.dm_change && t - c < tdipw {
                    pw.get_or_insert(l);
                }
                lane.dm_change = Some(t);
            }
            lane.dq_change = Some(t);
        }
        if let Some((l, d)) = hold {
            self.report(Rule::tDH, None, format!("DQ/DM of lane {l} changed {d} ps after the DQS edge (tDH {tdh} ps)"));
        }
        if let Some(l) = pw {
            self.report(Rule::tDIPW, None, format!("DQ/DM pulse of lane {l} narrower than tDIPW {tdipw} ps"));
        }
    }

    pub(crate) fn track_dqs(&mut self, p: &PinsIn, _prev: &PinsIn) {
        let t = self.t;
        let lanes = self.cfg.width.lanes();
        if self.driving {
            for l in 0..lanes {
                self.lanes[l].state = None;
            }
            return;
        }
        for l in 0..lanes {
            let new = p.dqs_t.get(l as u32);
            let old = self.lanes[l].state;
            if new == old {
                continue;
            }
            self.lanes[l].state = new;
            let tck = self.tck_ps;
            match (old, new) {
                (Some(false), Some(true)) => {
                    // a further rising edge continues the strobe: no postamble to check
                    self.lanes[l].post_watch = None;
                    self.dqs_rise(l, t, p)
                }
                (Some(true), Some(false)) => self.dqs_fall(l, t, p),
                _ => {}
            }
            if new.is_none() || old.is_none() {
                // strobe leaves / enters the driven state: postamble check
                if let Some(tf) = self.lanes[l].post_watch.take() {
                    let (lo, hi) = self.tm.frac("tWPST");
                    let min = lo.unwrap_or(0) * tck / 1_000_000;
                    let max = hi.map(|h| h * tck / 1_000_000);
                    if ((t - tf) as i64) < min {
                        self.report(Rule::tWPST, None, format!("DQS left the postamble {} ps after the last falling edge (tWPST min {min} ps)", t - tf));
                    } else if max.is_some_and(|m| (t - tf) as i64 > m) {
                        self.report(Rule::tWPST, None, format!("DQS left the postamble {} ps after the last falling edge (tWPST max {} ps)", t - tf, max.unwrap()));
                    }
                }
            }
            if new == Some(false) {
                self.lanes[l].low_since = Some(t);
            }
            if new != Some(false) && old == Some(false) {
                // low phase ends
            }
        }
    }

    fn find_burst(&mut self, l: usize, t: u64) -> Option<usize> {
        let half = self.tck_ps / 2;
        if let Some(id) = self.lanes[l].cur
            && let Some(i) = self.writes.iter().position(|w| w.cmd_cycle == id)
            && self.writes[i].next[l] < self.writes[i].bl
        {
            return Some(i);
        }
        // the first burst of this lane whose window contains t
        self.writes.iter().position(|w| !w.committed && w.next[l] == 0 && (t as i64 - w.e_ps).abs() <= half)
    }

    fn capture(&mut self, bi: usize, l: usize, t: u64, p: &PinsIn, k: u32) {
        let mask = self.lane_dq_mask(l);
        let shift = if self.cfg.width == Width::X16 { 8 * l as u32 } else { 0 };
        let dq = Bits { val: (p.dq.val & mask) >> shift, unk: (p.dq.unk & mask) >> shift };
        let dm = Bits { val: (p.dm.val >> l) & 1, unk: (p.dm.unk >> l) & 1 };
        // tDS
        let tds = self.tm.t("tDS(base)").ps as u64;
        if let Some(c) = self.lanes[l].dq_change.max(self.lanes[l].dm_change)
            && t >= c
            && t - c < tds
            && self.lanes[l].last_capture != Some(t)
        {
            self.report(Rule::tDS, None, format!("DQ/DM of lane {l} changed {} ps before the DQS edge (tDS {tds} ps)", t - c));
        }
        self.lanes[l].last_capture = Some(t);
        let w = &mut self.writes[bi];
        w.beats[l][k as usize] = Some(Beat { dq, dm });
        w.next[l] += 1;
    }

    fn dqs_rise(&mut self, l: usize, t: u64, p: &PinsIn) {
        let tck = self.tck_ps;
        let Some(bi) = self.find_burst(l, t) else { return };
        let k = self.writes[bi].next[l];
        let id = self.writes[bi].cmd_cycle;
        if k % 2 == 1 {
            // a second rising edge without the falling edge
            self.writes[bi].strobe_bad = true;
            self.report(Rule::wr_strobe, None, format!("DQS rose twice in a row (beat {k}, lane {l})"));
            return;
        }
        if k == 0 {
            // tDQSS
            let e = self.writes[bi].e_ps;
            let dt = t as i64 - e;
            let (lo, hi) = (self.tm.frac("tDQSS").0.unwrap_or(0), self.tm.frac("tDQSS").1.unwrap_or(0));
            if (dt as i128) * 1_000_000 < lo as i128 * tck as i128 || (dt as i128) * 1_000_000 > hi as i128 * tck as i128 {
                self.report(Rule::tDQSS, None, format!("first DQS rising edge {dt} ps from its clock edge (tDQSS [{lo}, {hi}] millionths of tCK)"));
            }
            // tWPRE: DQS low before the first rising edge
            let pre = self.tm.frac("tWPRE").0.unwrap_or(0) * tck / 1_000_000;
            match self.lanes[l].low_since {
                Some(ls) if (t - ls) as i64 >= pre => {}
                Some(ls) => self.report(Rule::tWPRE, None, format!("DQS low {} ps before the first rising edge (tWPRE {pre} ps)", t - ls)),
                None => self.report(Rule::tWPRE, None, "DQS not driven low before the first rising edge".into()),
            }
            self.lanes[l].post_watch = None;
        } else if let Some(lf) = self.lanes[l].last_fall {
            let min = self.tm.frac("tDQSL").0.unwrap_or(0) * tck / 1_000_000;
            if ((t - lf) as i64) < min {
                self.report(Rule::tDQSL, None, format!("DQS low pulse {} ps (tDQSL {min} ps)", t - lf));
            }
        }
        self.lanes[l].last_rise = Some(t);
        self.lanes[l].cur = Some(id);
        self.capture(bi, l, t, p, k);
    }

    fn dqs_fall(&mut self, l: usize, t: u64, p: &PinsIn) {
        let tck = self.tck_ps;
        let Some(id) = self.lanes[l].cur else { return };
        let Some(bi) = self.writes.iter().position(|w| w.cmd_cycle == id) else { return };
        let k = self.writes[bi].next[l];
        if k.is_multiple_of(2) || k >= self.writes[bi].bl {
            self.writes[bi].strobe_bad = true;
            self.report(Rule::wr_strobe, None, format!("extra DQS falling edge (beat {k}, lane {l})"));
            return;
        }
        if let Some(lr) = self.lanes[l].last_rise {
            let min = self.tm.frac("tDQSH").0.unwrap_or(0) * tck / 1_000_000;
            if ((t - lr) as i64) < min {
                self.report(Rule::tDQSH, None, format!("DQS high pulse {} ps (tDQSH {min} ps)", t - lr));
            }
        }
        // tDSS / tDSH against the clock (the previous and the next CK rising edge)
        if let Some(rt) = self.rise_t {
            let d_after = t as i64 - rt as i64;
            let d_before = rt as i64 + tck - t as i64;
            let m = self.tm.frac("tDSH").0.unwrap_or(0) * tck / 1_000_000;
            if d_after < m && d_after >= 0 {
                self.report(Rule::tDSH, None, format!("DQS fell {d_after} ps after CK (tDSH {m} ps)"));
            }
            let m = self.tm.frac("tDSS").0.unwrap_or(0) * tck / 1_000_000;
            if d_before < m && d_before >= 0 {
                self.report(Rule::tDSS, None, format!("DQS fell {d_before} ps before CK (tDSS {m} ps)"));
            }
        }
        self.lanes[l].last_fall = Some(t);
        self.capture(bi, l, t, p, k);
        if self.writes[bi].next[l] >= self.writes[bi].bl {
            self.lanes[l].post_watch = Some(t);
            self.lanes[l].cur = None;
        }
        if self.writes[bi].done() {
            self.commit(bi);
        }
    }

    /// Write the captured beats into the array (DM masks, X data) and retire the burst.
    pub(crate) fn commit(&mut self, bi: usize) {
        let w = self.writes[bi].clone();
        let cols = self.burst_cols(w.col, w.bl, w.bt);
        let lanes = self.cfg.width.lanes();
        for (k, &c) in cols.iter().enumerate() {
            let mut val = 0u32;
            let mut unk = 0u32;
            let mut wmask = 0u16;
            let mut x_dm = false;
            for l in 0..lanes {
                let sh = if self.cfg.width == Width::X16 { 8 * l as u32 } else { 0 };
                let lm = (self.lane_dq_mask(l) >> sh) as u16;
                match w.beats[l][k] {
                    Some(b) => {
                        if b.dm.unk != 0 {
                            x_dm = true;
                            wmask |= lm << sh;
                            unk |= (lm as u32) << sh;
                        } else if b.dm.val == 0 {
                            wmask |= lm << sh;
                            val |= (b.dq.val & lm as u32) << sh;
                            unk |= (b.dq.unk & lm as u32) << sh;
                        }
                    }
                    None => {
                        wmask |= lm << sh;
                        unk |= (lm as u32) << sh;
                    }
                }
            }
            if (unk != 0 || x_dm) && !self.writes[bi].x_reported && !w.strobe_bad {
                self.writes[bi].x_reported = true;
                self.report(Rule::x_data, Some(w.bank), "X/Z on DQ or DM of an unmasked write beat".into());
            }
            self.mem.write(Addr { ba: w.bank, row: w.row, col: c }, Bits::new(val, unk), wmask);
        }
        self.writes[bi].committed = true;
    }

    /// Retire write bursts whose strobe never arrived (or finished only partially): data X, wr_strobe.
    pub(crate) fn expire_writes(&mut self) {
        let n = self.cyc;
        let wl = self.lat.wl() as u64;
        for bi in 0..self.writes.len() {
            let (committed, cyc0, wbl, bank, missing) = {
                let w = &self.writes[bi];
                (w.committed, w.cmd_cycle, w.bl, w.bank, !w.done())
            };
            if committed {
                continue;
            }
            if n > cyc0 + wl + wbl as u64 / 2 + 2 {
                if missing {
                    let id = cyc0;
                    self.writes[bi].strobe_bad = true;
                    self.report(Rule::wr_strobe, Some(bank), format!("write burst of cycle {id} lacks DQS edges"));
                    for l in 0..self.lanes.len() {
                        if self.lanes[l].cur == Some(id) {
                            self.lanes[l].cur = None;
                        }
                    }
                }
                self.commit(bi);
            }
        }
        self.writes.retain(|w| !w.committed);
    }

    // ------------------------------------------------------------------ outputs

    pub(crate) fn update_outputs(&mut self, h: u64) {
        self.cur_half = h;
        if h.is_multiple_of(2) {
            self.expire_writes();
        }
        self.reads.retain(|r| h <= r.start_half + r.bl as u64);
        let lanes = self.cfg.width.lanes();
        let mut out = PinsOut::default();
        let dqm = self.dq_mask();
        let mut drive_dq = false;
        let mut dq = Bits::known(0);
        let mut dqs: Option<bool> = None;
        if !self.mr.qoff() && matches!(self.rank, Rank::Active | Rank::Init) {
            for r in &self.reads {
                if h >= r.start_half && h < r.start_half + r.bl as u64 {
                    let k = (h - r.start_half) as usize;
                    dq = r.data[k];
                    drive_dq = true;
                    dqs = Some(k.is_multiple_of(2));
                } else if h + 2 >= r.start_half && h < r.start_half && dqs.is_none() {
                    dqs = Some(false);
                }
            }
            if let Some((_, Some(o))) = self.ocd_drive {
                // OCD drive mode: all outputs driven tOIT after the enter command (modelled at the next clock after tMRD)
                let v = o == Ocd::Drive1;
                drive_dq = true;
                dq = Bits::known(if v { dqm } else { 0 });
                dqs = Some(v);
            }
        }
        self.driving = dqs.is_some();
        if drive_dq {
            out.dq = dq;
            out.dq_oe = dqm;
        }
        if let Some(d) = dqs {
            let oe = (1u32 << lanes) - 1;
            out.dqs_t = Bits::known(if d { oe } else { 0 });
            out.dqs_oe = oe;
            if self.mr.dqs_diff() {
                out.dqs_c = Bits::known(if d { 0 } else { oe });
            } else {
                out.dqs_c = Bits::x(lanes as u32);
            }
            out.rdqs_on = self.mr.rdqs() && self.cfg.width == Width::X8;
        }
        out.rtt_dq = self.out.rtt_dq;
        out.rtt_dqs = self.out.rtt_dqs;
        self.out = out;
        self.update_rtt();
    }
}
