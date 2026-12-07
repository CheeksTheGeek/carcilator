// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The data path: WDQS tracking (divider phase, tDQSS, pulse checks, training monitors), write capture through the unmatched WDQS-DQ path
//! (tWDQS2DQ_I, tDIVW), read bursts (RL, DBIac, DPAR, ECC / SEV, RDQS), data parity, ECC, ECS and the output pins.

use crate::device::{Device, Mode};
use crate::memory::{severity, Addr, Severity, Word};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EcsEntry {
    pub bank: u32,
    pub row: u32,
    pub col: u32,
    pub sev: Severity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snap {
    pub dq: Bits,
    pub dbi: Bits,
    pub ecc: Bits,
    pub dpar: Bits,
    pub sev: Bits,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    pub t: u64,
    pub dq: u64,
    pub dbi: u64,
    pub ecc: u64,
    pub dpar: u64,
    pub snap: Snap,
}

/// One read output beat of a pseudo channel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Beat {
    pub dq: u32,
    pub dq_unk: u32,
    pub dbi: u8,
    pub ecc: u8,
    pub ecc_unk: u8,
    pub sev: u8,
    pub dpar: bool,
}

#[derive(Clone, Debug)]
pub struct RdBurst {
    pub t0: u64,
    pub beats: [Beat; 8],
    pub pre: Beat,
    pub rdbi: bool,
    pub md: bool,
    pub sevr: bool,
    pub rpar: bool,
    pub pl_fs: u64,
    pub post_pulses: u32,
    pub expect_checked: bool,
    /// A DWORD loopback read (§6.8): the beats come from the MISR / LFSR / sticky registers, DPAR carries DQ2 without the parity latency.
    pub lb: bool,
}

#[derive(Clone, Debug)]
pub struct WrBurst {
    pub t_cmd: u64,
    pub addr: Addr,
    pub n0: u64,
    pub next: usize,
    pub word: Word,
    pub wdbi: bool,
    pub md: bool,
    pub wpar: bool,
    pub pl: u32,
    pub wl: u32,
    pub err_cyc: [bool; 2],
    pub x_reported: bool,
    pub div_reported: bool,
    pub strobe_checked: bool,
    pub test_mode: bool,
    /// A DWORD loopback write: the raw pin values per beat (no DBI decode, ECC / SEV as received) go to the MISR registers.
    pub lb: bool,
    pub raw_dq: [u32; 8],
    pub raw_dbi: [u8; 8],
    pub raw_ecc: [u8; 8],
    pub raw_sev: [u8; 8],
    /// Time (fs) the last beat was sampled at (the DWORD loopback registers count it as the last data capture, tSMISR).
    pub t_last: u64,
}

#[derive(Debug, Default)]
pub struct PcData {
    pub level: Option<bool>,
    pub edges: VecDeque<(u64, bool)>,
    pub rise_count: u64,
    pub div_rise_t: Option<u64>,
    pub last_rise_t: Option<u64>,
    pub last_fall_t: Option<u64>,
    pub skew_fs: i64,
    pub wr: VecDeque<WrBurst>,
    pub rd: VecDeque<RdBurst>,
    pub last_beat: Beat,
    pub last_was_write: bool,
    pub dbi_reset_note: bool,
    pub phase_det: bool,
    pub phase_valid: bool,
    pub duty_hi: u64,
    pub duty_lo: u64,
    pub duty_n: u32,
    pub x_reported: bool,
}

impl PcData {
    pub fn dbi_reset(&mut self) {
        self.last_beat = Beat::default();
        self.last_was_write = false;
    }
    /// The WDQS/2 divider returns to its predefined state (after SRX, PDX, power-up and training modes, §6.1).
    pub fn div_reset(&mut self) {
        self.rise_count = 0;
        self.div_rise_t = None;
    }
}

impl Device {
    // ---------------------------------------------------------------- history of DQ-class pins
    pub(crate) fn record_history(&mut self, p: &PinsIn) {
        let l = &self.last_in;
        let (dq, dbi, ecc, dpar, sev) = (p.dq.diff(&l.dq, !0), p.dbi.diff(&l.dbi, 0xff), p.ecc.diff(&l.ecc, 0xf), p.dpar.diff(&l.dpar, 3), p.sev.diff(&l.sev, 0xf));
        if dq | dbi | ecc | dpar | sev != 0 {
            let snap = Snap { dq: p.dq, dbi: p.dbi, ecc: p.ecc, dpar: p.dpar, sev: p.sev };
            self.hist.push_back(crate::data::Change { t: self.now, dq, dbi, ecc, dpar, snap });
            // tDIPW: a pulse narrower than 0.55 UI on a data pin inside a write window (time since the previous change of any of the same pins)
            let w = self.t.tdipw_fs;
            if self.writes_pending() {
                let cur = (dq, dbi, ecc);
                let mut hit = None;
                for prev in self.hist.iter().rev().skip(1) {
                    if prev.dq & cur.0 != 0 || prev.dbi & cur.1 != 0 || prev.ecc & cur.2 != 0 {
                        hit = Some(prev.t);
                        break;
                    }
                }
                if let Some(pt) = hit
                    && self.now - pt < w {
                        self.report(Rule::tDIPW, None, format!("DQ/DBI/ECC pulse {} fs < tDIPW {w} fs", self.now - pt));
                    }
            }
        }
        let keep = self.now.saturating_sub(80 * self.t.ui_fs);
        while self.hist.front().is_some_and(|c| c.t < keep) {
            if self.hist.len() == 1 {
                break;
            }
            self.hist.pop_front();
        }
    }

    pub(crate) fn writes_pending(&self) -> bool {
        self.pcs.iter().any(|p| !p.d.wr.is_empty())
    }

    fn snap_at(&self, t: u64) -> Snap {
        let mut s = Snap { dq: Bits::x(64), dbi: Bits::x(8), ecc: Bits::x(4), dpar: Bits::x(2), sev: Bits::x(4) };
        for c in self.hist.iter() {
            if c.t <= t {
                s = c.snap;
            } else {
                break;
            }
        }
        s
    }

    fn changed_in(&self, from: u64, to: u64, pc: usize, wdbi: bool, md: bool, wpar: bool) -> bool {
        let dqm = 0xffff_ffffu64 << (32 * pc);
        let dbim = 0xfu64 << (4 * pc);
        let eccm = 3u64 << (2 * pc);
        let pm = 1u64 << pc;
        self.hist.iter().any(|c| c.t > from && c.t < to && (c.dq & dqm != 0 || (wdbi && c.dbi & dbim != 0) || (md && c.ecc & eccm != 0) || (wpar && c.dpar & pm != 0)))
    }

    // ---------------------------------------------------------------- WDQS
    pub(crate) fn wdqs_unknown(&mut self, pc: usize) {
        if self.mode == Mode::Normal && !self.pcs[pc].d.x_reported && self.first_edge_done {
            self.pcs[pc].d.x_reported = true;
            self.report(Rule::x_clock, None, format!("WDQS{pc}_t/_c is X or Z"));
        }
    }

    pub(crate) fn wdqs_level(&mut self, pc: usize, level: bool) {
        let now = self.now;
        let (plo, phi) = (self.lit("tWDQS_pct_lo", 45), self.lit("tWDQS_pct_hi", 55));
        let d = &mut self.pcs[pc].d;
        if d.level == Some(level) {
            return;
        }
        let first = d.level.is_none();
        d.level = Some(level);
        if first {
            return;
        }
        d.edges.push_back((now, level));
        while d.edges.len() > 400 {
            d.edges.pop_front();
        }
        let tck = self.t.tck_fs;
        let wd = tck / 2;
        let (prev_rise, prev_fall) = (d.last_rise_t, d.last_fall_t);
        let mut checks: Vec<(Rule, String)> = vec![];
        if level {
            if let Some(f) = prev_fall {
                let _ = f;
            }
            if let (Some(r), Some(f)) = (prev_rise, prev_fall) {
                let per = now - r;
                if per < 3 * wd / 2 + wd {
                    let (hi, _lo) = (f.saturating_sub(r), now - f);
                    if per < self.t.twdqs_min_fs {
                        checks.push((Rule::tWDQS, format!("WDQS period {per} fs below tWDQS(min) {} fs", self.t.twdqs_min_fs)));
                    }
                    if hi * 100 < plo * per || hi * 100 > phi * per {
                        checks.push((Rule::tWDQS, format!("WDQS high {hi} fs of period {per} fs outside 0.45..0.55")));
                    }
                }
            }
            d.rise_count += 1;
            d.last_rise_t = Some(now);
            if d.rise_count % 2 == 1 {
                d.div_rise_t = Some(now);
                // tDQSS: the 0 degree phase of WDQS/2 against the nearest CK rising edge
                if let Some(l) = self.last_rise_t {
                    let delta = now - l;
                    let sk = if delta > tck / 2 { delta as i64 - tck as i64 } else { delta as i64 };
                    d.skew_fs = sk;
                    let lim = self.t.tdqss_fs as i64;
                    let active = self.mode == Mode::Normal && !self.mr.wdqs2ck() && !self.mr.dcm();
                    if active && sk.abs() > lim {
                        checks.push((Rule::tDQSS, format!("WDQS/2 0-degree edge {sk} fs from CK, limit +-{lim} fs")));
                    }
                }
            }
            // duty cycle monitor input
        } else {
            d.last_fall_t = Some(now);
            if let (Some(r), Some(f0)) = (prev_rise, prev_fall) {
                let _ = f0;
                let hi = now - r;
                if hi < wd * 2 {
                    d.duty_hi += hi;
                    d.duty_n += 1;
                }
            }
        }
        if level
            && let (Some(f), true) = (prev_fall, d.duty_n > 0) {
                let lo = now - f;
                if lo < wd * 2 {
                    d.duty_lo += lo;
                }
            }
        let k = self.pcs[pc].d.edges.len();
        let _ = k;
        for (r, m) in checks {
            self.report(r, None, format!("PC{pc}: {m}"));
        }
    }

    /// Duty cycle of the WDQS of `pc` seen by the monitor (§6.11.3), with the DCA code of MR11 applied (defined here: 0.5 % per step).
    pub(crate) fn duty_pct_x10(&self, pc: usize) -> i64 {
        let d = &self.pcs[pc].d;
        let raw = (d.duty_hi * 1000).checked_div(d.duty_hi + d.duty_lo).map_or(500, |x| x as i64);
        let code = self.mr.dca_wdqs(pc);
        let step = if code & 8 != 0 { (code & 7) as i64 } else { -((code & 7) as i64) };
        // codes 0001..0111 decrease, 1001..1111 increase the duty cycle (Table 22 note 1)
        let adj = if code == 0 { 0 } else if code & 8 != 0 { (code & 7) as i64 * 5 } else { -(code as i64) * 5 };
        let _ = step;
        raw + adj
    }

    // ---------------------------------------------------------------- per-eval housekeeping
    pub(crate) fn data_housekeeping(&mut self, _p: &PinsIn) {
        self.resolve_writes();
        self.check_read_strobes();
        let now = self.now;
        let (ui, post) = (self.t.ui_fs, 2 * self.t.twpst1 as u64);
        let mut i = 0;
        while i < self.strobe_chk.len() {
            let (pc, n0) = self.strobe_chk[i];
            if now >= n0 + (8 + post + 2) * ui {
                self.strobe_chk.remove(i);
                if self.mode == Mode::Normal {
                    self.check_write_strobes(pc, n0);
                }
            } else {
                i += 1;
            }
        }
        while self.aerr_win.front().is_some_and(|w| w.1 <= now) {
            self.aerr_win.pop_front();
        }
        for pc in 0..2 {
            while self.derr_win[pc].front().is_some_and(|w| w.1 <= now) {
                self.derr_win[pc].pop_front();
            }
            let keep = now.saturating_sub(40 * self.t.tck_fs);
            let d = &mut self.pcs[pc].d;
            while d.edges.front().is_some_and(|e| e.0 < keep) {
                d.edges.pop_front();
            }
            let ui = self.t.ui_fs;
            let keep_post = 2 * (self.t.twpst2 as u64).max(2 * 4) * ui;
            while d.rd.front().is_some_and(|b| now > b.t0 + b.pl_fs + 8 * ui + keep_post + 4 * ui) {
                d.rd.pop_front();
            }
        }
        // phase detector (WDQS-to-CK alignment training) at CK rising edges
        if self.ck_level == Some(true) && self.last_rise_t == Some(now) && self.mr.wdqs2ck() {
            for pc in 0..2 {
                let tck = self.t.tck_fs;
                let d = &mut self.pcs[pc].d;
                let toggling = d.last_rise_t.is_some_and(|t| now - t <= tck);
                d.phase_valid = toggling && d.rise_count >= 8;
                if toggling {
                    d.phase_det = d.div_rise_t.is_some_and(|r| now >= r && now - r < tck / 2);
                }
            }
        }
        // Rx offset calibration finishes by itself (tOSCAL <= 6 us) and an MRS stops it
    }

    // ---------------------------------------------------------------- write path
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_write(&mut self, t_cmd: u64, hc_cmd: u64, pc: usize, bank: u32, row: u32, col: u32, test_mode: bool) {
        let _ = hc_cmd;
        let wl = self.mr.wl();
        let b = WrBurst {
            t_cmd,
            addr: (pc as u32, bank, row, col),
            n0: t_cmd + wl as u64 * self.t.tck_fs,
            next: 0,
            word: Word::zero(),
            wdbi: self.mr.wdbi(),
            md: self.mr.md(),
            wpar: self.mr.wpar(),
            pl: self.mr.pl(),
            wl,
            err_cyc: [false; 2],
            x_reported: false,
            div_reported: false,
            strobe_checked: false,
            test_mode,
            lb: self.lb_dword() && !test_mode,
            raw_dq: [0; 8],
            raw_dbi: [0; 8],
            raw_ecc: [0; 8],
            raw_sev: [0; 8],
            t_last: 0,
        };
        self.pcs[pc].d.wr.push_back(b);
        self.pcs[pc].d.last_was_write = true;
    }

    pub(crate) fn resolve_writes(&mut self) {
        for pc in 0..2 {
            let mut i = 0;
            while i < self.pcs[pc].d.wr.len() {
                if self.resolve_burst(pc, i) {
                    let b = self.pcs[pc].d.wr.remove(i).unwrap();
                    self.finish_write(pc, b);
                } else {
                    i += 1;
                }
            }
        }
    }

    fn find_edge(&self, pc: usize, center: i64, half: u64) -> Option<u64> {
        let lo = center - half as i64;
        let hi = center + half as i64;
        self.pcs[pc].d.edges.iter().map(|e| e.0).filter(|t| (*t as i64) >= lo && (*t as i64) < hi).min_by_key(|t| (*t as i64 - center).abs())
    }

    /// Resolve every beat that is ready; true when all eight are done.
    fn resolve_burst(&mut self, pc: usize, i: usize) -> bool {
        let ui = self.t.ui_fs;
        let tck = self.t.tck_fs;
        let x = self.t.wdqs2dq_i_fs;
        let divw = self.t.tdivw_fs;
        let now = self.now;
        loop {
            let b = self.pcs[pc].d.wr[i].clone();
            if b.next >= 8 {
                return true;
            }
            let k = b.next;
            let skew = self.pcs[pc].d.skew_fs;
            let nk = b.n0 as i64 + skew + k as i64 * ui as i64;
            let par_delay = if b.wpar { b.pl as u64 * tck } else { 0 };
            let edge = self.find_edge(pc, nk, ui / 2 + 1);
            let (w, missing) = match edge {
                Some(w) => (w, false),
                None => {
                    // no strobe edge for this beat: give up after the latest possible sample time
                    if now < (nk as u64) + ui + x + divw + par_delay + 2 * ui {
                        return false;
                    }
                    (nk as u64, true)
                }
            };
            let s = w + x;
            if now < s + divw / 2 + par_delay + 1 {
                return false;
            }
            // ---- sample beat k
            let snap = self.snap_at(s);
            let dqm = 0xffff_ffffu64;
            let dq = Bits { val: (snap.dq.val >> (32 * pc)) & dqm, unk: (snap.dq.unk >> (32 * pc)) & dqm };
            let dbi = snap.dbi.field(4 * pc as u32, 4);
            let ecc = snap.ecc.field(2 * pc as u32, 2);
            let par = if b.wpar { self.snap_at(s + par_delay).dpar.get(pc as u32) } else { Some(false) };
            let mut unk_dq = dq.unk;
            let mut stable = true;
            if !missing {
                let w0 = s.saturating_sub(divw / 2);
                stable = !self.changed_in(w0, s + divw / 2, pc, b.wdbi, b.md, false);
            }
            let mut violated = false;
            if missing {
                violated = true;
                unk_dq = dqm;
                if !self.pcs[pc].d.wr[i].strobe_checked {
                    self.pcs[pc].d.wr[i].strobe_checked = true;
                    self.report(Rule::wr_strobe, None, format!("PC{pc}: no WDQS edge for write data beat {k}"));
                }
            } else if !stable {
                violated = true;
                unk_dq = dqm;
                if !b.div_reported {
                    self.pcs[pc].d.wr[i].div_reported = true;
                    self.report(Rule::tDIVW, None, format!("PC{pc} beat {k}: data not stable for tDIVW {divw} fs around WDQS + tWDQS2DQ_I"));
                }
            }
            let mut val = dq.val;
            if !violated && dq.unk != 0 && !b.x_reported {
                self.pcs[pc].d.wr[i].x_reported = true;
                self.report(Rule::x_data, None, format!("PC{pc} beat {k}: DQ is X/Z at the sampling point"));
            }
            // DBI on writes: a byte is inverted when DBI is sampled HIGH (§6.2.1)
            let mut dbi_unk = 0u32;
            if b.wdbi && !violated && !b.lb {
                for j in 0..4u32 {
                    match dbi.get(j) {
                        Some(true) => val ^= 0xffu64 << (8 * j),
                        Some(false) => {}
                        None => {
                            dbi_unk |= 0xff << (8 * j);
                        }
                    }
                }
                unk_dq |= dbi_unk as u64;
            }
            let eccv = if b.md { ecc } else { Bits::known(0) };
            let mut w_ = self.pcs[pc].d.wr[i].word;
            w_.set_field(32 * k, 32, val & dqm, unk_dq & dqm);
            w_.set_field(256 + 2 * k, 2, eccv.val, if violated { 3 } else { eccv.unk });
            // data parity (§6.4.2, Table 48)
            if b.wpar && !violated {
                let known = dq.unk == 0 && (!b.wdbi || dbi.unk == 0) && (!b.md || ecc.unk == 0) && par.is_some();
                if known {
                    let mut ones = dq.val.count_ones() + par.unwrap() as u32;
                    if b.wdbi {
                        ones += dbi.val.count_ones();
                    }
                    if b.md {
                        ones += ecc.val.count_ones();
                    }
                    if ones % 2 == 1 {
                        self.pcs[pc].d.wr[i].err_cyc[k / 4] = true;
                    }
                }
            }
            let bb = &mut self.pcs[pc].d.wr[i];
            bb.word = w_;
            if b.lb {
                // the raw pin values: unknown bits count as 0 (the X data are reported above), DBI is assumed 0 with WDBI off (§6.8.2 f)
                bb.raw_dq[k] = (dq.val & !dq.unk) as u32;
                bb.raw_dbi[k] = if b.wdbi { (dbi.val & !dbi.unk) as u8 & 0xf } else { 0 };
                bb.raw_ecc[k] = (ecc.val & !ecc.unk) as u8 & 3;
                let sv = snap.sev.field(2 * pc as u32, 2);
                bb.raw_sev[k] = (sv.val & !sv.unk) as u8 & 3;
                bb.t_last = s;
            }
            bb.next += 1;
        }
    }

    fn finish_write(&mut self, pc: usize, b: WrBurst) {
        // DERR for data parity errors: one tCK pulse per erroneous cycle, tPARDQ after the data cycle
        for c in 0..2usize {
            if b.err_cyc[c] {
                self.report(Rule::data_parity, None, format!("PC{pc}: odd parity in cycle {c} of the write burst"));
                let start = b.t_cmd + (b.wl as u64 + b.pl as u64 + self.t.tpardq / 2 + c as u64) * self.t.tck_fs;
                let end = start + self.t.tck_fs;
                match self.derr_win[pc].back_mut() {
                    Some(w) if w.1 >= start => w.1 = end,
                    _ => self.derr_win[pc].push_back((start, end)),
                }
            }
        }
        self.strobe_chk.push((pc, b.n0));
        if b.lb {
            self.lb_commit_write(pc, &b);
        } else if b.test_mode {
            self.ecc_test_vec[pc] = Some(b.word);
        } else {
            self.mem.write(b.addr, b.word);
        }
    }

    // ---------------------------------------------------------------- command side of the data path
    pub(crate) fn exec_wr(&mut self, t_r: u64, hc_r: u64, pc: usize, bank: u32, col: u32, ap: bool) {
        let hc = hc_r;
        let cmd: &'static str = if ap { "WRA" } else { "WR" };
        let b = Some((pc as u32, bank));
        self.tr(|| format!("{cmd} pc{pc} bank{bank} col{col}"));
        self.last_wr_any = Some(hc);
        self.last_wr_ap = ap;
        if self.mr.wl() == 0 {
            self.report_cmd(Rule::mr_latency, Some(cmd), b, "WRITE before MR1 (WL) is programmed".into());
        }
        let ecs_test = self.mr.ecctm();
        let lbm = self.lb_dword() && !ecs_test;
        if lbm && self.mr.wpar() && !(self.mr.wdbi() && self.mr.md()) {
            self.report_cmd(Rule::lb_par, Some(cmd), b, "write parity on without WDBI and ECC (MD) in a DWORD loopback mode (Table 62: Not Allowed)".into());
        }
        let wl = self.mr.wl() as u64;
        let (open, row, act_hc, bap) = {
            let bk = &self.pcs[pc].banks[bank as usize];
            (bk.open, bk.row, bk.act_hc, bk.ap)
        };
        if !ecs_test {
            // the DWORD loopback modes need no row activation (Table 17 note a)
            if !lbm {
                if bap {
                    self.report_cmd(Rule::ap_illegal, Some(cmd), b, "WRITE to a bank in auto-precharge".into());
                } else if !open {
                    self.report_cmd(Rule::state, Some(cmd), b, "WRITE to a bank without an open row".into());
                }
                let trcd = self.t.trcdwr;
                self.need_hc_c(Rule::tRCDWR, cmd, act_hc, trcd, b, "ACT to WRITE");
            }
            self.cas_spacing(pc, bank, hc, false, cmd);
        }
        let end = hc + 2 * (wl + 2);
        {
            let p = &mut self.pcs[pc];
            p.last_wr = Some((hc, bank));
            let bk = &mut p.banks[bank as usize];
            bk.wr_end_hc = Some(end);
        }
        if ap {
            self.schedule_ap(pc, bank, hc, true);
        }
        self.start_write(t_r, hc, pc, bank, row, col, ecs_test);
    }

    /// RD/WR spacing against earlier column commands of the pseudo channel (Tables 6, 36).
    fn cas_spacing(&mut self, pc: usize, bank: u32, hc: u64, is_rd: bool, cmd: &'static str) {
        let b = Some((pc as u32, bank));
        let bg = self.bg_of(bank);
        let (lr, lw) = (self.pcs[pc].last_rd, self.pcs[pc].last_wr);
        let wl = self.mr.wl() as u64;
        let rl = self.mr.rl() as u64;
        let (ccdl, ccds, ccdr, wtrl, wtrs) = (self.t.tccdl, self.t.tccds, self.t.tccdr, self.t.twtrl, self.t.twtrs);
        let _ = hc;
        if is_rd {
            if let Some((h, _, ob)) = lr {
                let (same_bg, same_sid) = (self.bg_of(ob) == bg, ob / 16 == bank / 16);
                if same_bg {
                    self.need_hc_c(Rule::tCCDL, cmd, Some(h), ccdl, b, "RD to RD same bank group");
                } else if !same_sid {
                    self.need_hc_c(Rule::tCCDR, cmd, Some(h), ccdr, b, "RD to RD different SID");
                } else {
                    self.need_hc_c(Rule::tCCDS, cmd, Some(h), ccds, b, "RD to RD different bank group");
                }
            }
            if let Some((h, ob)) = lw {
                let same_bg = self.bg_of(ob) == bg;
                let base = 2 * (wl + 2);
                if same_bg {
                    self.need_hc_c(Rule::tWTRL, cmd, Some(h), base + wtrl, b, "WRITE to READ same bank group");
                } else {
                    self.need_hc_c(Rule::tWTRS, cmd, Some(h), base + wtrs, b, "WRITE to READ different bank group");
                }
            }
        } else {
            if let Some((h, ob)) = lw {
                if self.bg_of(ob) == bg {
                    self.need_hc_c(Rule::tCCDL, cmd, Some(h), ccdl, b, "WR to WR same bank group");
                } else {
                    self.need_hc_c(Rule::tCCDS, cmd, Some(h), ccds, b, "WR to WR different bank group");
                }
            }
            if let Some((h, t_fs, _)) = lr {
                // tRTW: (RL + BL/4 - WL + 0.5) tCK + tWDQS2DQ_O(max) - tWDQS2DQ_I(min) rounded up (Table 108 note 18)
                let tck = self.t.tck_fs;
                let base = (rl + 2).saturating_sub(wl) * tck + tck / 2 + self.t.wdqs2dq_o_max_fs;
                let need = base.saturating_sub(self.t.wdqs2dq_i_min_fs);
                let need = 2 * crate::timing::ru(need, tck);
                self.need_hc_c(Rule::tRTW, cmd, Some(h), need, b, "READ to WRITE bus turnaround");
                let _ = t_fs;
            }
        }
    }

    pub(crate) fn exec_rd(&mut self, t_r: u64, hc_r: u64, pc: usize, bank: u32, col: u32, ap: bool) {
        let hc = hc_r;
        let cmd: &'static str = if ap { "RDA" } else { "RD" };
        let b = Some((pc as u32, bank));
        self.tr(|| format!("{cmd} pc{pc} bank{bank} col{col}"));
        self.last_rd_any = Some(hc);
        if self.mr.rl() == 0 {
            self.report_cmd(Rule::mr_latency, Some(cmd), b, "READ before MR2 (RL) is programmed".into());
        }
        let test = self.mr.ecctm();
        let lbm = self.lb_dword() && !test;
        let (open, row, act_hc, bap) = {
            let bk = &self.pcs[pc].banks[bank as usize];
            (bk.open, bk.row, bk.act_hc, bk.ap)
        };
        if !test {
            if !lbm {
                if bap {
                    self.report_cmd(Rule::ap_illegal, Some(cmd), b, "READ to a bank in auto-precharge".into());
                } else if !open {
                    self.report_cmd(Rule::state, Some(cmd), b, "READ to a bank without an open row".into());
                }
                let trcd = self.t.trcdrd;
                self.need_hc_c(Rule::tRCDRD, cmd, act_hc, trcd, b, "ACT to READ");
            }
            self.cas_spacing(pc, bank, hc, true, cmd);
        }
        {
            let p = &mut self.pcs[pc];
            p.last_rd = Some((hc, t_r, bank));
            p.banks[bank as usize].last_rd_hc = Some(hc);
        }
        if ap {
            self.schedule_ap(pc, bank, hc, false);
        }
        // flush writes that are due so the array holds them (the standard's spacing makes them complete before the read)
        self.resolve_writes();
        if self.pcs[pc].d.last_was_write {
            self.pcs[pc].d.dbi_reset();
        }
        let addr: Addr = (pc as u32, bank, row, col);
        let (word, sev) = if test { self.ecc_test_read(pc) } else if lbm { (Word::zero(), Severity::Ne) } else { self.mem_read(addr) };
        self.build_burst(t_r, pc, word, sev);
    }

    fn mem_read(&mut self, addr: Addr) -> (Word, Severity) {
        let w = self.mem.read(addr);
        let f = self.mem.faults.get(&addr).copied();
        let sev = f.map_or(Severity::Ne, |m| severity(&m));
        let out = match (sev, f) {
            (Severity::Ue, Some(m)) => w.xor(&m),
            _ => w,
        };
        match sev {
            Severity::Ne => {}
            Severity::Ue => self.report(Rule::ecc_uncorrectable, None, format!("{addr:?}")),
            _ => self.report(Rule::ecc_correctable, None, format!("{addr:?} {sev:?}")),
        }
        (out, sev)
    }

    /// ECC engine test mode read (§6.9.6, Tables 70-71): the outcome of the last injected error vector.
    fn ecc_test_read(&mut self, pc: usize) -> (Word, Severity) {
        let w = self.ecc_test_vec[pc].unwrap_or_else(Word::zero);
        let cw1 = self.mr.eccvec_cw1();
        let mut mask = w;
        if cw1 {
            for i in 0..5 {
                mask.v[i] = !mask.v[i];
            }
            mask.v[4] &= 0xffff;
        }
        let sev = severity(&mask.v);
        let out = match sev {
            Severity::Ue => w,
            _ => {
                let mut o = Word::zero();
                if cw1 {
                    for i in 0..5 {
                        o.v[i] = u64::MAX;
                    }
                    o.v[4] = 0xffff;
                }
                o
            }
        };
        (out, sev)
    }

    #[allow(clippy::needless_range_loop)]
    fn build_burst(&mut self, t_r: u64, pc: usize, word: Word, sev: Severity) {
        if self.lb_dword() && !self.mr.ecctm() {
            let beats = self.lb_read_outs(pc);
            let rl = self.mr.rl() as u64;
            let b = RdBurst {
                t0: t_r + rl * self.t.tck_fs,
                beats,
                pre: Beat::default(),
                rdbi: self.mr.rdbi(),
                md: true,
                sevr: true,
                rpar: false,
                pl_fs: 0,
                post_pulses: self.mr.rpst_pulses(),
                expect_checked: false,
                lb: true,
            };
            self.pcs[pc].d.rd.push_back(b);
            return;
        }
        let rdbi = self.mr.rdbi();
        let md = self.mr.md();
        let sevr = self.mr.sevr();
        let rpar = self.mr.rpar();
        let rl = self.mr.rl() as u64;
        let pl = self.mr.pl() as u64;
        let shown = match sev {
            Severity::Ces if self.errcnt <= self.cfg.options.errth => Severity::Ne,
            s => s,
        };
        let sev_code = match shown {
            Severity::Ne => 0b00,
            Severity::Ces => 0b01,
            Severity::Cem => 0b11,
            Severity::Ue => 0b10,
        };
        let mut prev = self.pcs[pc].d.last_beat;
        let pre = prev;
        let mut beats = [Beat::default(); 8];
        for k in 0..8 {
            let (v, u) = word.field(32 * k, 32);
            let (ev, eu) = word.field(256 + 2 * k, 2);
            let mut bt = Beat { dq: v as u32, dq_unk: u as u32, dbi: 0, ecc: ev as u8, ecc_unk: eu as u8, sev: if k >= 4 { sev_code } else { 0 }, dpar: false };
            if rdbi {
                for j in 0..4u32 {
                    let sh = 8 * j;
                    let byte = (bt.dq >> sh) as u8;
                    let pb = (prev.dq >> sh) as u8;
                    let toggles = (byte ^ pb).count_ones();
                    let prev_dbi = (prev.dbi >> j) & 1 == 1;
                    if toggles > 4 || (toggles == 4 && prev_dbi) {
                        bt.dq ^= 0xff << sh;
                        bt.dbi |= 1 << j;
                    }
                }
            }
            if rpar {
                let mut ones = bt.dq.count_ones();
                if rdbi {
                    ones += bt.dbi.count_ones();
                }
                if md {
                    ones += bt.ecc.count_ones();
                }
                bt.dpar = ones % 2 == 1;
            }
            beats[k] = bt;
            prev = bt;
        }
        self.pcs[pc].d.last_beat = prev;
        self.pcs[pc].d.last_was_write = false;
        let b = RdBurst {
            t0: t_r + rl * self.t.tck_fs,
            beats,
            pre,
            rdbi,
            md,
            sevr,
            rpar,
            pl_fs: pl * self.t.tck_fs,
            post_pulses: self.mr.rpst_pulses(),
            expect_checked: false,
            lb: false,
        };
        self.pcs[pc].d.rd.push_back(b);
    }

    /// The WDQS the controller supplies around a read must toggle for tWPRE2 before and tWPST2 after the data (§10 Table 108).
    pub(crate) fn check_read_strobes(&mut self) {
        let ui = self.t.ui_fs;
        let now = self.now;
        for pc in 0..2 {
            for i in 0..self.pcs[pc].d.rd.len() {
                let b = &self.pcs[pc].d.rd[i];
                if b.expect_checked {
                    continue;
                }
                let end = b.t0 + 8 * ui + 2 * self.t.twpst2 as u64 * ui;
                if now < end + ui {
                    continue;
                }
                let t0 = b.t0;
                self.pcs[pc].d.rd[i].expect_checked = true;
                let skew = self.pcs[pc].d.skew_fs;
                let mut miss_pre = 0;
                let mut miss_post = 0;
                for j in -(2 * self.t.twpre2 as i64)..(8 + 2 * self.t.twpst2 as i64) {
                    if (0..8).contains(&j) {
                        continue;
                    }
                    let c = t0 as i64 + skew + j * ui as i64;
                    if self.find_edge(pc, c, ui / 2 + 1).is_none() {
                        if j < 0 {
                            miss_pre += 1;
                        } else {
                            miss_post += 1;
                        }
                    }
                }
                if miss_pre > 0 && self.mode == Mode::Normal {
                    self.report(Rule::tWPRE2, None, format!("PC{pc}: {miss_pre} of {} WDQS edges missing before the read data", 2 * self.t.twpre2));
                }
                if miss_post > 0 && self.mode == Mode::Normal {
                    self.report(Rule::tWPST2, None, format!("PC{pc}: {miss_post} of {} WDQS edges missing after the read data", 2 * self.t.twpst2));
                }
            }
        }
    }

    /// Check the write strobes of a burst (preamble tWPRE1, postamble tWPST1); called when the burst completes.
    pub(crate) fn check_write_strobes(&mut self, pc: usize, n0: u64) {
        let ui = self.t.ui_fs as i64;
        let skew = self.pcs[pc].d.skew_fs;
        let (mut pre, mut post) = (0, 0);
        for j in -(2 * self.t.twpre1 as i64)..(8 + 2 * self.t.twpst1 as i64) {
            if (0..8).contains(&j) {
                continue;
            }
            let c = n0 as i64 + skew + j * ui;
            if self.find_edge(pc, c, (ui / 2 + 1) as u64).is_none() {
                if j < 0 {
                    pre += 1;
                } else {
                    post += 1;
                }
            }
        }
        if pre > 0 {
            self.report(Rule::tWPRE1, None, format!("PC{pc}: {pre} of {} WDQS preamble edges missing", 2 * self.t.twpre1));
        }
        if post > 0 {
            self.report(Rule::tWPST1, None, format!("PC{pc}: {post} of {} WDQS postamble edges missing", 2 * self.t.twpst1));
        }
    }

    pub(crate) fn schedule_ap(&mut self, pc: usize, bank: u32, hc: u64, wr: bool) {
        let (tras, trtp, trp) = (self.t.tras, self.t.trtp, self.t.trp);
        let act = self.pcs[pc].banks[bank as usize].act_hc.unwrap_or(hc);
        let ras_hc = 2 * self.mr.ras() as u64;
        let rtp_hc = 2 * self.mr.rtp() as u64;
        let wr_hc = 2 * (self.mr.wl() as u64 + 2 + self.mr.wr() as u64);
        let _ = (tras, trtp);
        let mut pre = if wr { hc + wr_hc } else { hc + rtp_hc };
        pre = pre.max(act + ras_hc);
        if pre & 1 == 1 {
            pre += 1; // an internal precharge is issued on a rising edge (§6.3.2.3.1)
        }
        let mut idle = pre + trp;
        if idle & 1 == 1 {
            idle += 1;
        }
        let bk = &mut self.pcs[pc].banks[bank as usize];
        bk.ap = true;
        bk.open = false;
        bk.pre_hc = Some(pre);
        bk.pre_from_wra = wr;
        bk.idle_hc = idle;
    }

    // ---------------------------------------------------------------- ECS (§6.9.4)
    pub(crate) fn ecs_operation(&mut self, _sr: bool) {
        self.ecs_started = true;
        if !(self.mr.ecsref() || self.mr.ecssrf()) {
            return;
        }
        let keys: Vec<Addr> = self.mem.faults.keys().copied().collect();
        if keys.is_empty() {
            return;
        }
        let n = self.cfg.options.ecs_words_per_op.min(keys.len());
        for i in 0..n {
            let a = keys[(self.ecs_ptr + i) % keys.len()];
            let m = self.mem.faults[&a];
            let sev = severity(&m);
            let cem = self.mr.ecscem();
            let fixed = match sev {
                Severity::Ces => true,
                Severity::Cem => cem,
                _ => false,
            };
            if fixed {
                self.mem.faults.remove(&a);
            }
            if sev == Severity::Ces {
                self.errcnt += 1;
            }
            if sev != Severity::Ne {
                let sid = (a.1 / 16).min(3) as usize;
                let slot = &mut self.ecs_log[a.0 as usize][sid];
                let upd = slot.is_none_or(|e| sev >= e.sev);
                if upd {
                    *slot = Some(EcsEntry { bank: a.1, row: a.2, col: a.3, sev });
                }
            }
        }
        self.ecs_ptr = (self.ecs_ptr + n) % keys.len().max(1);
    }

    // ---------------------------------------------------------------- outputs
    pub(crate) fn outputs(&self) -> PinsOut {
        let now = self.now;
        let ui = self.t.ui_fs;
        let mut o = PinsOut { ctl_drv: self.ctl_drv, rdqs_t: Bits::known(0), rdqs_c: Bits::known(3), ..Default::default() };
        if !self.ctl_drv {
            o.rdqs_t = Bits::x(2);
            o.rdqs_c = Bits::x(2);
            o.aerr = Bits::x(1);
            o.derr = Bits::x(2);
            o.cattrip = Bits::x(1);
            return o;
        }
        o.aerr = Bits::bit(self.aerr_win.iter().any(|w| w.0 <= now && now < w.1));
        o.cattrip = Bits::bit(self.cattrip());
        if self.mode == Mode::Reset || self.mode == Mode::InitPd {
            o.derr = Bits::known(0);
            return o;
        }
        let origin = self.last_rise_t.unwrap_or(0);
        let idx = if now >= origin { (now - origin) / ui } else { 0 };
        let mut derr = 0u64;
        for pc in 0..2usize {
            let d = &self.pcs[pc].d;
            let mut dv = self.derr_win[pc].iter().any(|w| w.0 <= now && now < w.1);
            if self.mr.wdqs2ck() {
                dv = d.phase_valid && d.phase_det;
            }
            if let Some(since) = self.dcm_since
                && now >= since + self.t.tdcmm_fs {
                    // Table 75: >= 50 % HIGH; the monitor has a hysteresis of +-0.8 % (defined here: with the 0.5 % DCA step and a 50 % duty cycle it reproduces Table 76): the no flip
                    // measurement switches 0.8 % early, the flipped one 0.8 % late (Table 78)
                    let duty = self.duty_pct_x10(pc);
                    let h = self.lit("dcm_hyst_x10", 8) as i64;
                    dv = if self.mr.dcm_flip() { duty >= 500 + h } else { duty + h >= 500 };
                }
            derr |= (dv as u64) << pc;
            let mut strobe = false;
            for bst in d.rd.iter() {
                let post = 2 * bst.post_pulses as u64 * ui;
                let spans = [(bst.t0 - 4 * ui, bst.t0 + 8 * ui + post)];
                let par_span = (bst.rpar).then(|| (bst.t0 + bst.pl_fs - 4 * ui, bst.t0 + bst.pl_fs + 8 * ui + post));
                for (a, b) in spans.iter().copied().chain(par_span) {
                    if a <= now && now < b {
                        strobe = true;
                    }
                }
                // data pins
                let t0 = bst.t0;
                // gapless bursts: the preconditioning of a burst never overrides the data of the burst before it (§6.2.1.2)
                let pre_blocked = now < t0 && d.rd.iter().any(|o| o.t0 < t0 && now < o.t0 + 8 * ui);
                if pre_blocked {
                    continue;
                }
                for j in 0..4u32 {
                    let start = if j % 2 == 1 { t0 - 4 * ui } else { t0 - 2 * ui };
                    if start <= now && now < t0 + 8 * ui {
                        let bt = if now < t0 { bst.pre } else { bst.beats[((now - t0) / ui).min(7) as usize] };
                        let sh = 8 * j;
                        let base = 32 * pc as u32 + sh;
                        o.dq.val = (o.dq.val & !(0xffu64 << base)) | ((((bt.dq >> sh) & 0xff) as u64) << base);
                        o.dq.unk = (o.dq.unk & !(0xffu64 << base)) | ((((bt.dq_unk >> sh) & 0xff) as u64) << base);
                        o.dq_oe |= 0xffu64 << base;
                        if bst.rdbi {
                            let bit = 4 * pc as u32 + j;
                            o.dbi.val = (o.dbi.val & !(1 << bit)) | (((bt.dbi >> j) & 1) as u64) << bit;
                            o.dbi_oe |= 1 << bit;
                        }
                    }
                }
                if t0 - 2 * ui <= now && now < t0 + 8 * ui {
                    let bt = if now < t0 { bst.pre } else { bst.beats[((now - t0) / ui).min(7) as usize] };
                    if bst.md {
                        let sh = 2 * pc as u32;
                        o.ecc.val = (o.ecc.val & !(3u64 << sh)) | (((bt.ecc & 3) as u64) << sh);
                        o.ecc.unk = (o.ecc.unk & !(3u64 << sh)) | (((bt.ecc_unk & 3) as u64) << sh);
                        o.ecc_oe |= 3u64 << sh;
                    }
                    if bst.sevr {
                        let sh = 2 * pc as u32;
                        let v = if now < t0 { 0 } else { bt.sev };
                        o.sev.val = (o.sev.val & !(3u64 << sh)) | ((v as u64) << sh);
                        o.sev_oe |= 3u64 << sh;
                    }
                }
                if bst.rpar || bst.lb {
                    let ts = t0 + bst.pl_fs;
                    if ts - 2 * ui <= now && now < ts + 8 * ui {
                        let bt = if now < ts { bst.pre } else { bst.beats[((now - ts) / ui).min(7) as usize] };
                        o.dpar.val = (o.dpar.val & !(1 << pc)) | ((bt.dpar as u64) << pc);
                        o.dpar_oe |= 1 << pc;
                    }
                }
            }
            if strobe {
                let hi = idx % 2 == 0;
                let t = if hi { 1u64 << pc } else { 0 };
                o.rdqs_t.val = (o.rdqs_t.val & !(1 << pc)) | t;
                o.rdqs_c.val = (o.rdqs_c.val & !(1 << pc)) | (if hi { 0 } else { 1u64 << pc });
            }
        }
        o.derr = Bits::known(derr);
        o
    }
}
