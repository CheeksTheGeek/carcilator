// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Column commands, the WDQS/RDQS strobe grid, write capture, read generation, data parity, ECC reads and ECS
//! (JESD238B.01 §6.3.3, §6.2, §6.4.2, §6.9; docs/design/hbm3.md HD1-HD6).

use crate::cmd::Gate;
use crate::command::BankAddr;
use crate::config::Uninit;
use crate::datapath::{Burst, DataPath, OutUi};
use crate::device::{BankState, Channel, Mode};
use crate::memory::{CellAddr, Fault, Severity, Word};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

fn bid(b: BankAddr) -> Option<(u8, u16)> {
    Some((b.pc, b.index() as u16))
}

impl Channel {
    // ------------------------------------------------------------------------------------------------------ column checks
    /// Checks common to RD/RDA/WR/WRA; returns the open row.
    fn col_checks(&mut self, b: BankAddr, hc: u64, t: u64, write: bool, name: &'static str) -> Option<u32> {
        self.gate_t(name, Gate::Col, hc, t);
        let bi = bid(b);
        if (b.sid as u32) >= self.cfg.n_sid() {
            self.report(Rule::addr_range, Some(name), bi, format!("SID {} outside the stack", b.sid));
            return None;
        }
        self.settle_to(hc);
        let (pc, idx, g) = (b.pc as usize, b.index(), b.group());
        let bk = self.pcs[pc].banks[idx].clone();
        // the DWORD loopback modes need no row activation (Table 18 note a)
        let lbm = self.lb_dword();
        if bk.state != BankState::Active && !lbm {
            self.report(Rule::state, Some(name), bi, format!("{name} to a bank with no open row"));
            return None;
        }
        if !lbm {
            let (rule, l) = if write { (Rule::tRCDWR, self.lim(Rule::tRCDWR)) } else { (Rule::tRCDRD, self.lim(Rule::tRCDRD)) };
            self.gap(rule, bk.act_hc, hc, l, name, bi);
        }
        let (lg, la, wg, wa, rg, ra) = {
            let p = &self.pcs[pc];
            (p.last_rd_group[g], p.last_rd_any, p.last_wr_group[g], p.last_wr_any, p.last_rd_group.clone(), p.last_rd_any)
        };
        let _ = (rg, ra);
        if write {
            // WRITE to WRITE: tCCDL / tCCDS
            let l = self.lim(Rule::tCCDL);
            self.gap(Rule::tCCDL, wg, hc, l, name, bi);
            if let Some((h, g2)) = wa
                && g2 != g
            {
                let l = self.lim(Rule::tCCDS);
                self.gap(Rule::tCCDS, Some(h), hc, l, name, bi);
            }
            // READ to WRITE: bus turnaround
            if let Some((h, _)) = la {
                let l = self.lim(Rule::tRTW);
                self.gap(Rule::tRTW, Some(h), hc, l, name, bi);
            }
        } else {
            let l = self.lim(Rule::tCCDL);
            self.gap(Rule::tCCDL, lg, hc, l, name, bi);
            if let Some((h, g2)) = la
                && g2 != g
            {
                let diff_sid = g2 / 4 != g / 4;
                if diff_sid {
                    let l = self.lim(Rule::tCCDR);
                    self.gap(Rule::tCCDR, Some(h), hc, l, name, bi);
                } else {
                    let l = self.lim(Rule::tCCDS);
                    self.gap(Rule::tCCDS, Some(h), hc, l, name, bi);
                }
            }
            // internal WRITE to READ
            let l = self.lim(Rule::tWTRL);
            self.gap(Rule::tWTRL, wg, hc, l, name, bi);
            if let Some((h, g2)) = wa
                && g2 != g
            {
                let l = self.lim(Rule::tWTRS);
                self.gap(Rule::tWTRS, Some(h), hc, l, name, bi);
            }
        }
        Some(bk.row)
    }

    fn schedule_ap(&mut self, b: BankAddr, hc: u64, write: bool) {
        let bk = self.pcs[b.pc as usize].banks[b.index()].clone();
        let ras_end = bk.act_hc.map_or(0, |a| a + 2 * self.mr.ras() as u64);
        let trp = self.lim(Rule::tRP);
        let (ap, dal) = if write {
            let ap = (hc + 2 * (self.mr.wl() as u64 + 2 + self.mr.wr() as u64)).max(ras_end);
            (ap, (ap + trp).max(hc + self.lim(Rule::tDAL)))
        } else {
            let ap = (hc + 2 * self.mr.rtp() as u64).max(ras_end);
            (ap, ap + trp)
        };
        let k = &mut self.pcs[b.pc as usize].banks[b.index()];
        k.ap_hc = Some(ap);
        k.dal_hc = Some(dal);
    }

    pub(crate) fn exec_rd(&mut self, b: BankAddr, col: u8, ap: bool, hc: u64, t: u64) {
        let name = if ap { "RDA" } else { "RD" };
        let Some(row) = self.col_checks(b, hc, t, false, name) else {
            return;
        };
        let g = b.group();
        let pc = b.pc as usize;
        let tck = self.cfg.tck_ps as u64;
        let pl = self.mr.pl() as usize;
        let (rl, ui) = (self.mr.rl() as u64, self.cfg.ui_ps());
        let _ = ui;
        let a: CellAddr = (b.pc, b.index() as u16, row, col);
        let lbm = self.lb_dword();
        let (word, sev) = if lbm { (Word::known([0; 4], 0), Severity::Ne) } else { self.read_word(a) };
        let md = self.mr.md();
        let rdbi = self.mr.rdbi();
        let rpar = self.mr.rpar() && !lbm;
        let mut out = [OutUi::default(); 8];
        for (k, o) in out.iter_mut().enumerate() {
            let (dq, dqx) = word.ui(k);
            let (ecc, eccx) = word.meta_ui(k);
            o.dq = dq;
            o.dqx = dqx;
            if md {
                o.ecc = ecc;
                o.eccx = eccx;
            }
            if rdbi {
                let d = &mut self.dp[pc];
                let (mut pv, mut pd) = (d.prev_dq, d.prev_dbi);
                let mut dbi = 0u8;
                let mut dbix = 0u8;
                let mut txq = 0u32;
                for byte in 0..4 {
                    let raw = (dq >> (8 * byte)) as u8;
                    let unk = (dqx >> (8 * byte)) as u8;
                    let prev = (pv >> (8 * byte)) as u8;
                    let (tx, inv) = if unk != 0 {
                        dbix |= 1 << byte;
                        (raw, false)
                    } else {
                        DataPath::dbi_byte(prev, pd >> byte & 1 == 1, raw)
                    };
                    txq |= (tx as u32) << (8 * byte);
                    if inv {
                        dbi |= 1 << byte;
                    }
                    if unk == 0 && inv {
                        o.dq = (o.dq & !(0xff << (8 * byte))) | ((tx as u32) << (8 * byte));
                    }
                }
                pv = txq;
                pd = dbi;
                d.prev_dq = pv;
                d.prev_dbi = pd;
                o.dbi = dbi;
                o.dbix = dbix;
            }
            if rpar {
                let known = o.dqx == 0 && o.eccx == 0 && o.dbix == 0;
                let ones = o.dq.count_ones() + if rdbi { (o.dbi & 0xf).count_ones() } else { 0 } + if md { (o.ecc & 3).count_ones() } else { 0 };
                o.dpar = ones % 2 == 1;
                o.dparx = !known;
            }
        }
        if lbm {
            out = self.lb_read_outs(pc);
        }
        let base = 20usize;
        let burst = Burst {
            write: false,
            bank: b,
            row,
            col,
            t0: t,
            anchor: t + (rl - 2) * tck,
            end: t + (rl - 2) * tck + (base as u64 + if rpar { 4 * pl as u64 } else { 0 }) * self.cfg.ui_ps(),
            base,
            par_shift: if rpar { Some(4 * pl) } else { None },
            dq: [0; 8],
            dqx: [0; 8],
            dbi: [0; 8],
            dbix: [0; 8],
            ecc: [0; 8],
            eccx: [0; 8],
            dpar: [false; 8],
            dparx: [false; 8],
            got: 0,
            pgot: 0,
            reported_hole: false,
            seen: 0,
            off: None,
            checked: 0,
            perr: [false; 2],
            out,
            sev,
            sev_on: self.mr.sevr(),
            md,
            wdbi: false,
            rdbi,
            lb: lbm,
            sevin: [0; 8],
        };
        self.dp[pc].bursts.push(burst);
        let k = &mut self.pcs[pc];
        k.banks[b.index()].rd_hc = Some(hc);
        k.last_rd_group[g] = Some(hc);
        k.last_rd_any = Some((hc, g));
        if ap {
            self.schedule_ap(b, hc, false);
        }
        self.hist.rd = Some(hc);
        self.hist.any_cmd = Some(hc);
    }

    pub(crate) fn exec_wr(&mut self, b: BankAddr, col: u8, ap: bool, hc: u64, t: u64) {
        let name = if ap { "WRA" } else { "WR" };
        let Some(row) = self.col_checks(b, hc, t, true, name) else {
            return;
        };
        let g = b.group();
        let pc = b.pc as usize;
        let tck = self.cfg.tck_ps as u64;
        let pl = self.mr.pl() as usize;
        let wl = self.mr.wl() as u64;
        let wpar = self.mr.wpar();
        let burst = Burst {
            write: true,
            bank: b,
            row,
            col,
            t0: t,
            anchor: t + (wl - 1) * tck,
            end: t + (wl - 1) * tck + (16 + if wpar { 4 * pl as u64 } else { 0 }) * self.cfg.ui_ps(),
            base: 16,
            par_shift: if wpar { Some(4 * pl) } else { None },
            dq: [0; 8],
            dqx: [0; 8],
            dbi: [0; 8],
            dbix: [0; 8],
            ecc: [0; 8],
            eccx: [0; 8],
            dpar: [false; 8],
            dparx: [false; 8],
            got: 0,
            pgot: 0,
            reported_hole: false,
            seen: 0,
            off: None,
            checked: 0,
            perr: [false; 2],
            out: [OutUi::default(); 8],
            sev: Severity::Ne,
            sev_on: false,
            md: self.mr.md(),
            wdbi: self.mr.wdbi(),
            rdbi: false,
            lb: self.lb_dword(),
            sevin: [0; 8],
        };
        self.dp[pc].bursts.push(burst);
        self.dp[pc].dbi_reset();
        let k = &mut self.pcs[pc];
        k.banks[b.index()].wr_hc = Some(hc);
        k.last_wr_group[g] = Some(hc);
        k.last_wr_any = Some((hc, g));
        if ap {
            self.schedule_ap(b, hc, true);
        }
        self.hist.wr = Some((hc, ap));
        self.hist.any_cmd = Some(hc);
    }

    fn uninit_word(&self) -> Word {
        match self.cfg.opts.uninit {
            Uninit::X => Word::all_x(),
            Uninit::Zero => Word::known([0; 4], 0),
            Uninit::Pattern(p) => Word::known([p; 4], p as u16),
        }
    }

    /// The word a read returns and the severity it reports (ECC corrects up to one symbol; §6.9.3).
    fn read_word(&mut self, a: CellAddr) -> (Word, Severity) {
        let stored = self.mem.get(a).copied().unwrap_or_else(|| self.uninit_word());
        let f = self.mem.fault(a);
        let sev = f.classify();
        let w = if sev == Severity::Ue { f.apply(&stored) } else { stored };
        let rep = match sev {
            Severity::Ces => {
                self.ecc.errcnt += 1;
                if self.ecc.errcnt > self.cfg.opts.err_th { Severity::Ces } else { Severity::Ne }
            }
            s => s,
        };
        (w, rep)
    }

    // ------------------------------------------------------------------------------------------------------ ECS
    pub(crate) fn ecs_step(&mut self, pc: u8) {
        let n = self.cfg.opts.ecs_per_ref;
        for _ in 0..n {
            let mut cur = self.ecc.scan[pc as usize];
            let mut found = None;
            for _ in 0..self.mem.len() {
                match self.mem.next_after(cur) {
                    Some(a) if a.0 == pc => {
                        found = Some(a);
                        break;
                    }
                    Some(a) => cur = Some(a),
                    None => break,
                }
            }
            let Some(a) = found else {
                return;
            };
            self.ecc.scan[pc as usize] = Some(a);
            let s = self.mem.fault(a).classify();
            if s == Severity::Ne {
                continue;
            }
            if matches!(s, Severity::Ces | Severity::Cem) {
                self.mem.set_fault(a, Fault::default());
            }
            if s == Severity::Ces {
                self.ecc.errcnt += 1;
            }
            self.ecc.record(a, s);
        }
    }
    pub(crate) fn ecs_step_all(&mut self) {
        self.ecs_step(0);
        self.ecs_step(1);
    }
    pub fn ecs_log(&self) -> crate::ecc::EcsLog {
        self.ecc.log
    }

    // ------------------------------------------------------------------------------------------------------ data pin tracking
    fn in_write_window(&self, d: usize, t: u64) -> bool {
        let ui = self.cfg.ui_ps();
        self.dp[d].bursts.iter().any(|b| b.write && t + 4 * ui >= b.anchor && t <= b.anchor + (b.slots() as u64 + 1) * ui)
    }

    pub(crate) fn track_data_inputs(&mut self, t: u64, p: &PinsIn, q: &PinsIn) {
        let ui = self.cfg.ui_ps();
        let half = self.lit("divw_half_ps", (15 * ui).div_ceil(100));
        let dipw = self.lit("dipw_ps", (55 * ui).div_ceil(100));
        for d in 0..2usize {
            let mut changed: Vec<usize> = Vec::new();
            for i in 0..32 {
                if p.dq.diff(&q.dq, 1 << (32 * d + i)) != 0 {
                    changed.push(i);
                }
            }
            for i in 0..4 {
                if p.dbi.diff(&q.dbi, 1 << (4 * d + i)) != 0 {
                    changed.push(32 + i);
                }
            }
            for i in 0..2 {
                if p.ecc.diff(&q.ecc, 1 << (2 * d + i)) != 0 {
                    changed.push(36 + i);
                }
            }
            if p.dpar.diff(&q.dpar, 1 << d) != 0 {
                changed.push(38);
            }
            if changed.is_empty() {
                continue;
            }
            let inw = self.in_write_window(d, t);
            if inw {
                if let Some(ts) = self.dp[d].last_sample_t
                    && t > ts
                    && t - ts < half
                {
                    self.report(Rule::tDIVW, None, None, format!("DWORD{d} data pin changed {} ps after the WDQS edge, window half {half} ps", t - ts));
                }
                for &i in &changed {
                    if let Some(pv) = self.dp[d].chg_pin[i]
                        && t > pv
                        && t - pv < dipw
                    {
                        self.report(Rule::tDIPW, None, None, format!("DWORD{d} data pin {i} pulse {} ps, tDIPW {dipw} ps", t - pv));
                    }
                }
            }
            for &i in &changed {
                self.dp[d].chg_pin[i] = Some(t);
            }
            self.dp[d].chg_any = Some(t);
        }
    }

    // ------------------------------------------------------------------------------------------------------ strobes
    pub(crate) fn handle_wdqs(&mut self, t: u64, p: &PinsIn, _prev: Option<&PinsIn>) {
        for d in 0..2usize {
            let lv = match (p.wdqs_t.get(d as u32), p.wdqs_c.get(d as u32)) {
                (Some(a), Some(b)) if a != b => a,
                _ => continue,
            };
            let old = self.dp[d].wdqs.unwrap_or(false);
            self.dp[d].wdqs = Some(old);
            if lv != old {
                self.dp[d].wdqs = Some(lv);
                self.wdqs_edge(d, t, lv, p);
            }
        }
    }

    fn wdqs_edge(&mut self, d: usize, t: u64, rising: bool, p: &PinsIn) {
        self.dcm_edge(d, t, rising);
        let ui = self.cfg.ui_ps() as i64;
        let tck = self.cfg.tck_ps as u64;
        // period and duty
        if rising {
            if let Some(lr) = self.dp[d].last_rise_t
                && t - lr < tck
            {
                let period = t - lr;
                let min = self.lit("wdqs_min_ps", self.cfg.rate.twdqs_min_ps as u64);
                if period < min {
                    self.report(Rule::tWDQS, None, None, format!("DWORD{d} WDQS period {period} ps, minimum {min} ps"));
                }
                if let Some(lf) = self.dp[d].last_fall_t
                    && lf > lr
                {
                    let hw = lf - lr;
                    let (lo, hi) = ((self.lit("wqs_lo_pct", 45) * period).div_ceil(100), self.lit("wqs_hi_pct", 55) * period / 100);
                    if hw < lo || hw > hi {
                        self.report(Rule::tWQS_abs, None, None, format!("DWORD{d} WDQS high {hw} ps outside [{lo}, {hi}] ps (0.45..0.55 of {period} ps)"));
                    }
                }
            }
            self.dp[d].last_rise_t = Some(t);
            let dv = &mut self.dp[d];
            dv.wdqs_div = !dv.wdqs_div;
        } else {
            self.dp[d].last_fall_t = Some(t);
        }
        self.dp[d].last_edge_t = Some(t);
        self.dp[d].obs.push(t);
        let keep = t.saturating_sub(64 * ui as u64);
        self.dp[d].obs.retain(|x| *x >= keep);
        // the controller supplies WDQS pulses outside the bursts in the WDQS-to-CK training and while the duty cycle monitor measures (§6.11.2)
        if self.mr.wdqs2ck() || self.mr.dcm() {
            return;
        }
        let tol = self.lit("tdqss_ps", 200u64.min(tck / 5)) as i64;
        // match the edge to the grid of every burst
        let mut matched = false;
        let mut samples: Vec<(usize, usize)> = Vec::new();
        let nb = self.dp[d].bursts.len();
        let mut read_slots: Vec<(usize, usize)> = Vec::new();
        for bi in 0..nb {
            let b = &self.dp[d].bursts[bi];
            let rel = t as i64 - b.anchor as i64;
            let (s, res) = match b.off {
                None if rel.abs() < ui => (0, rel),
                None => {
                    let s = (rel + ui * 1000 + ui / 2).div_euclid(ui) - 1000;
                    (s, rel - s * ui)
                }
                Some(o) => {
                    let s = (rel - o + ui * 1000 + ui / 2).div_euclid(ui) - 1000;
                    (s, rel - s * ui)
                }
            };
            if !b.covers(s) {
                continue;
            }
            matched = true;
            let su = s as usize;
            if res.abs() > tol {
                let w = b.write;
                let _ = w;
                self.report(Rule::tDQSS, None, None, format!("DWORD{d} WDQS edge of slot {su} off the grid by {res} ps, limit +-{tol} ps"));
            }
            let b = &mut self.dp[d].bursts[bi];
            b.off.get_or_insert(res);
            b.seen |= 1u64 << su;
            if su.is_multiple_of(2) != rising {
                self.report(Rule::wdqs_edge, None, None, format!("DWORD{d} WDQS slot {su} polarity wrong (expected {})", if su.is_multiple_of(2) { "rising" } else { "falling" }));
            }
            let b = &self.dp[d].bursts[bi];
            if b.write {
                let d0 = b.data0();
                let in_main = su >= d0 && su < d0 + 8;
                let in_par = b.par_shift.is_some_and(|ps| su >= ps + d0 && su < ps + d0 + 8);
                if in_main || in_par {
                    samples.push((bi, su));
                }
            } else {
                read_slots.push((bi, su));
            }
        }
        if !matched {
            // before / after a grid: preamble or postamble of the wrong length, otherwise stray toggling
            let mut rule = Rule::wdqs_edge;
            let mut why = "WDQS toggles outside any read or write burst".to_string();
            for b in &self.dp[d].bursts {
                let rel = t as i64 - b.anchor as i64;
                let s = (rel + ui * 1000 + ui / 2).div_euclid(ui) - 1000;
                if (-8..0).contains(&s) {
                    rule = if b.write { Rule::tWPRE1 } else { Rule::tWPRE2 };
                    why = format!("WDQS edge {} slots before the burst grid: preamble too long", -s);
                    break;
                }
                if s >= b.slots() as i64 && s < b.slots() as i64 + 8 {
                    rule = if b.write { Rule::tWPST1 } else { Rule::tWPST2 };
                    why = format!("WDQS edge {} slots after the burst grid: postamble too long", s - b.slots() as i64 + 1);
                    break;
                }
            }
            self.report(rule, None, None, format!("DWORD{d}: {why}"));
        }
        for (n, (bi, su)) in samples.into_iter().enumerate() {
            self.sample_write(d, bi, su, t, p, n == 0);
        }
        self.drive_read(d, &read_slots, rising);
    }

    /// Sample write data (or parity) at a WDQS edge.
    fn sample_write(&mut self, d: usize, bi: usize, su: usize, t: u64, p: &PinsIn, first: bool) {
        let half = self.lit("divw_half_ps", (15 * self.cfg.ui_ps()).div_ceil(100));
        if first
            && let Some(c) = self.dp[d].chg_any
            && t >= c
            && t - c < half
        {
            self.report(Rule::tDIVW, None, None, format!("DWORD{d} data pin changed {} ps before the WDQS edge, window half {half} ps", t - c));
        }
        self.dp[d].last_sample_t = Some(t);
        let (d0, ps, wdbi, md) = {
            let b = &self.dp[d].bursts[bi];
            (b.data0(), b.par_shift, b.wdbi, b.md)
        };
        let dqv = (p.dq.val >> (32 * d)) as u32;
        let dqu = (p.dq.unk >> (32 * d)) as u32;
        let dbv = ((p.dbi.val >> (4 * d)) & 0xf) as u8;
        let dbu = ((p.dbi.unk >> (4 * d)) & 0xf) as u8;
        let ev = ((p.ecc.val >> (2 * d)) & 3) as u8;
        let eu = ((p.ecc.unk >> (2 * d)) & 3) as u8;
        let sv = ((p.sev.val >> (2 * d)) & 3) as u8;
        let su_unk = ((p.sev.unk >> (2 * d)) & 3) as u8;
        let pv = (p.dpar.val >> d) & 1 == 1;
        let pu = (p.dpar.unk >> d) & 1 == 1;
        if su >= d0 && su < d0 + 8 {
            let k = su - d0;
            let b = &mut self.dp[d].bursts[bi];
            b.dq[k] = dqv;
            b.dqx[k] = dqu;
            b.dbi[k] = dbv;
            b.dbix[k] = if wdbi { dbu } else { 0 };
            b.ecc[k] = ev;
            b.eccx[k] = if md { eu } else { 0 };
            b.got |= 1 << k;
            b.sevin[k] = sv & !su_unk;
            let lbx = b.lb && (eu != 0 || su_unk != 0);
            if dqu != 0 || (wdbi && dbu != 0) || (md && eu != 0) || lbx {
                self.report(Rule::x_data, None, None, format!("DWORD{d} write UI {k}: DQ/DBI/ECC unknown at the WDQS edge"));
            }
            if self.dp[d].bursts[bi].got == 0xff {
                self.commit_write(d, bi);
            }
        }
        if let Some(pshift) = ps
            && su >= pshift + d0
            && su < pshift + d0 + 8
        {
            self.parity_ui(d, bi, su - pshift - d0, pv, pu);
        }
    }

    fn parity_ui(&mut self, d: usize, bi: usize, k: usize, dpar: bool, dparu: bool) {
        let b = &mut self.dp[d].bursts[bi];
        b.dpar[k] = dpar;
        b.dparx[k] = dparu;
        b.pgot |= 1 << k;
        let ones = b.dq[k].count_ones() + if b.wdbi { (b.dbi[k] & 0xf).count_ones() } else { 0 } + if b.md { (b.ecc[k] & 3).count_ones() } else { 0 } + dpar as u32;
        let bad = (ones % 2 == 1) && !dparu;
        let half = k / 4;
        if bad {
            b.perr[half] = true;
        }
        if k % 4 == 3 && b.perr[half] {
            let nck = (2 * self.cfg.vendor.tpardq_ps).div_ceil(self.cfg.tck_ps as u64);
            let start = self.hc + nck;
            self.derr_win[d].push((start, start + 2));
            self.report(Rule::data_parity_error, Some("WR"), None, format!("DWORD{d} write data parity mismatch in clock half {half} (DERR after tPARDQ)"));
        }
    }

    fn commit_write(&mut self, d: usize, bi: usize) {
        let b = self.dp[d].bursts[bi].clone();
        if b.lb {
            self.lb_commit_write(d, &b);
            self.dp[d].bursts[bi].got = 0xff;
            return;
        }
        let a: CellAddr = (b.bank.pc, b.bank.index() as u16, b.row, b.col);
        let mut w = Word::known([0; 4], 0);
        for k in 0..8 {
            if b.got >> k & 1 == 0 {
                w.set_ui(k, 0, u32::MAX);
                w.set_meta_ui(k, 0, 3);
                continue;
            }
            let mut v = b.dq[k];
            let mut x = b.dqx[k];
            for byte in 0..4 {
                let sh = 8 * byte;
                if b.wdbi {
                    if (b.dbix[k] >> byte) & 1 == 1 {
                        x |= 0xff << sh;
                    } else if (b.dbi[k] >> byte) & 1 == 1 {
                        v ^= 0xff << sh;
                    }
                }
            }
            w.set_ui(k, v & !x, x);
            if b.md {
                w.set_meta_ui(k, b.ecc[k], b.eccx[k]);
            }
        }
        self.mem.put(a, w);
        self.dp[d].bursts[bi].got = 0xff;
    }

    /// Drive RDQS and the read data for an edge that matched read bursts at the given slots.
    fn drive_read(&mut self, d: usize, hits: &[(usize, usize)], rising: bool) {
        let mut data: Option<(usize, usize)> = None; // (burst, UI)
        let mut par: Option<(usize, usize)> = None;
        let mut rdqs = false;
        for &(bi, su) in hits {
            let b = &self.dp[d].bursts[bi];
            if su >= 4 && su < b.base {
                rdqs = true;
            }
            if let Some(ps) = b.par_shift
                && su >= ps + 4
                && su < ps + b.base
            {
                rdqs = true;
            }
            if (8..16).contains(&su) {
                data = Some((bi, su - 8));
            }
            if let Some(ps) = b.par_shift
                && su >= ps + 8
                && su < ps + 16
            {
                par = Some((bi, su - ps - 8));
            }
        }
        if let Some((bi, k)) = data
            && self.dp[d].bursts[bi].lb
        {
            par = Some((bi, k));
        }
        let dp = &mut self.dp[d];
        dp.rdqs = rdqs && rising;
        match data {
            Some((bi, k)) => {
                let b = &dp.bursts[bi];
                let o = b.out[k];
                dp.o_dq = o.dq;
                dp.o_dqx = o.dqx;
                dp.o_dbi = o.dbi;
                dp.o_dbix = o.dbix;
                dp.o_ecc = o.ecc;
                dp.o_eccx = o.eccx;
                dp.o_sev = if b.lb { o.sev } else if b.sev_on && k >= 4 { b.sev.sev_bits() } else { 0 };
                dp.oe_data = true;
            }
            None => dp.oe_data = false,
        }
        match par {
            Some((bi, k)) => {
                let o = dp.bursts[bi].out[k];
                dp.o_dpar = o.dpar;
                dp.o_dparx = o.dparx;
                dp.oe_dpar = true;
            }
            None => dp.oe_dpar = false,
        }
    }

    /// Judge slots whose time has passed: a slot of a burst grid without an edge is a preamble / data / postamble violation; finished
    /// bursts are retired.
    pub(crate) fn expire_slots(&mut self, t: u64) {
        let ui = self.cfg.ui_ps();
        for d in 0..2usize {
            let mut i = 0;
            while i < self.dp[d].bursts.len() {
                let (anchor, n) = {
                    let b = &self.dp[d].bursts[i];
                    (b.anchor, b.slots())
                };
                if !self.mr.wdqs2ck() {
                    for s in 0..n {
                        let b = &self.dp[d].bursts[i];
                        if b.checked >> s & 1 == 1 || !b.covers(s as i64) {
                            continue;
                        }
                        if t < anchor + s as u64 * ui + ui {
                            break;
                        }
                        let (seen, write, region, rep) = (b.seen >> s & 1 == 1, b.write, b.region(s), b.reported_hole);
                        self.dp[d].bursts[i].checked |= 1 << s;
                        if !seen && !rep {
                            self.dp[d].bursts[i].reported_hole = true;
                            let rule = match (region, write) {
                                (0, true) => Rule::tWPRE1,
                                (0, false) => Rule::tWPRE2,
                                (2, true) => Rule::tWPST1,
                                (2, false) => Rule::tWPST2,
                                _ => Rule::wdqs_edge,
                            };
                            self.report(rule, None, None, format!("DWORD{d}: no WDQS edge at slot {s} (expected {} ps after the grid start)", s as u64 * ui));
                        }
                    }
                }
                if t > anchor + (n as u64 + 8) * ui {
                    let b = self.dp[d].bursts.remove(i);
                    if b.write && b.got != 0xff && b.got != 0 {
                        self.dp[d].bursts.insert(i, b);
                        self.commit_write(d, i);
                        self.dp[d].bursts.remove(i);
                    }
                    continue;
                }
                i += 1;
            }
            if self.dp[d].bursts.iter().all(|b| b.write) && (self.dp[d].oe_data || self.dp[d].oe_dpar || self.dp[d].rdqs) {
                let dp = &mut self.dp[d];
                dp.oe_data = false;
                dp.oe_dpar = false;
                dp.rdqs = false;
            }
        }
    }

    /// WDQS-to-CK alignment training (§6.1.1): the phase detector shows the WDQS/2 phase on DERR at the CK rising edge.
    pub(crate) fn derr_training(&mut self, rising: bool) {
        if rising && self.mr.wdqs2ck() {
            for d in self.dp.iter_mut() {
                d.derr_train = d.wdqs_div;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------ outputs
    pub(crate) fn outputs(&mut self) -> PinsOut {
        if self.mode == Mode::Reset {
            return self.idle_outputs();
        }
        let hc = self.hc;
        self.aerr_win.retain(|w| w.1 > hc);
        for w in self.derr_win.iter_mut() {
            w.retain(|x| x.1 > hc);
        }
        let mut o = self.idle_outputs();
        let md = self.mr.md();
        let rdbi = self.mr.rdbi();
        // the DWORD loopback enables the ECC / SEV buffers whatever MR9 says (§6.8.2 f)
        let lbm = self.lb_dword();
        let sevr = self.mr.sevr() || lbm;
        let md = md || lbm;
        let mut aerr = self.aerr_win.iter().any(|w| w.0 <= hc && hc < w.1) && self.mode == Mode::Normal;
        if self.mode != Mode::Normal && !self.lb.aw_en {
            aerr = false;
        }
        o.aerr = Bits::bit(aerr);
        let mut derr = 0u64;
        for d in 0..2usize {
            let dp = &self.dp[d];
            let hot = self.derr_win[d].iter().any(|w| w.0 <= hc && hc < w.1);
            let train = self.mr.wdqs2ck() && dp.derr_train;
            if hot || train {
                derr |= 1 << d;
            }
            o.rdqs_t.val |= (dp.rdqs as u64) << d;
            if dp.oe_data {
                o.dq.val |= (dp.o_dq as u64) << (32 * d);
                o.dq.unk |= (dp.o_dqx as u64) << (32 * d);
                o.dq_oe |= 0xffff_ffffu64 << (32 * d);
                if rdbi {
                    o.dbi.val |= (dp.o_dbi as u64 & 0xf) << (4 * d);
                    o.dbi.unk |= (dp.o_dbix as u64 & 0xf) << (4 * d);
                    o.dbi_oe |= 0xf << (4 * d);
                }
                if md {
                    o.ecc.val |= (dp.o_ecc as u64 & 3) << (2 * d);
                    o.ecc.unk |= (dp.o_eccx as u64 & 3) << (2 * d);
                    o.ecc_oe |= 3 << (2 * d);
                }
                if sevr {
                    o.sev.val |= (dp.o_sev as u64 & 3) << (2 * d);
                    o.sev_oe |= 3 << (2 * d);
                }
            }
            if dp.oe_dpar {
                o.dpar.val |= (dp.o_dpar as u64) << d;
                o.dpar.unk |= (dp.o_dparx as u64) << d;
                o.dpar_oe |= 1 << d;
            }
        }
        o.rdqs_c = Bits::known(!o.rdqs_t.val & 3);
        derr |= self.dcm_derr();
        o.derr = Bits::known(derr);
        o
    }
}
