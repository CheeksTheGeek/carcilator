// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `eval` and the clock machinery: CK edge detection, command / address sampling on both edges, setup / hold / pulse-width checks, the cycle
//! dispatcher (CKE transitions, parity, X checks, command decode) and the output assembly.

use crate::command::{self, ColCmd, RowCmd};
use crate::config::{Mode, Variant};
use crate::device::{Channel, Life, Pwr};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

impl Channel {
    /// Width of the row bus R and of the column bus C (the highest pin is R6 / C8 only on configurations with RA14 or SID1; HBM1 R[5:0], C[7:0]).
    pub(crate) fn bus_widths(&self) -> (u32, u32) {
        if self.cfg.variant == Variant::Hbm1 || !self.cfg.org.has_r6() { (6, 8) } else { (7, 9) }
    }

    pub(crate) fn bl(&self) -> u32 {
        if self.cfg.mode == Mode::PseudoChannel { 4 } else { self.mr.bl() }
    }

    pub(crate) fn rl(&self) -> u32 {
        self.mr.rl(self.cfg.variant).unwrap_or(2)
    }

    pub(crate) fn wl(&self) -> u32 {
        self.mr.wl(self.cfg.variant)
    }

    pub(crate) fn bg_of(&self, bank: u32) -> u32 {
        bank / self.cfg.org.banks_per_group()
    }

    pub(crate) fn same_bg(&self, a: u32, b: u32) -> bool {
        self.mr.bank_groups() && self.bg_of(a) == self.bg_of(b)
    }

    /// Report `rule` when fewer than `need` clocks passed since cycle `since` (the current cycle is `self.cyc`). Returns true on a violation.
    pub(crate) fn gap(&mut self, rule: Rule, since: u64, need: i64, what: &str) -> bool {
        let need = self.need(rule, need);
        let got = self.cyc as i64 - since as i64;
        if got < need {
            self.viol(rule, format!("{what}: {got} nCK since cycle {since}, need {need}"));
            true
        } else {
            false
        }
    }

    /// Like `gap` for a limit in picoseconds.
    pub(crate) fn gap_ps(&mut self, rule: Rule, since_ps: i64, need_ps: i64, what: &str) -> bool {
        let need = self.need(rule, need_ps);
        let got = self.now as i64 - since_ps;
        if got < need {
            self.viol(rule, format!("{what}: {got} ps, need {need} ps"));
            true
        } else {
            false
        }
    }

    // ================================================================== eval
    /// Evaluate the channel at `t_ps` with the pins `p` (called on every input change) and return the outputs.
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        self.now = t_ps;
        self.watch_reset(p);
        self.watch_cke_change(p);
        self.watch_pin_changes(p);
        self.watch_wsp(p);
        self.watch_wdqs(p);
        self.watch_clock(p);
        self.prev = Some(*p);
        let o = self.assemble_outputs();
        if let Some(mut x) = self.bscan_outputs() {
            x.wso = o.wso;
            return x;
        }
        if self.tr.chan_id {
            return PinsOut { wso: o.wso, ..self.chan_id_outputs() };
        }
        o
    }

    fn cmd_checks_active(&self) -> bool {
        self.life == Life::Run && (self.pwr == Pwr::Active || self.cyc <= self.pd_entry_cyc + self.need(Rule::tCPDED, self.c.tcpded).max(0) as u64)
    }

    fn watch_pin_changes(&mut self, p: &PinsIn) {
        let now = self.now as i64;
        let prev = match self.prev {
            Some(q) => q,
            None => {
                return;
            }
        };
        let active = self.cmd_checks_active();
        let tih = self.need(Rule::tIH, self.c.tih);
        let tipw = self.need(Rule::tIPW, self.c.tipw);
        // R[6:0], C[8:0]
        let (nr, nc) = self.bus_widths();
        let mut changes: Vec<(usize, bool)> = Vec::new();
        for i in 0..nr {
            if p.r.diff(&prev.r, 1 << i) != 0 {
                changes.push((i as usize, false));
            }
        }
        for i in 0..nc {
            if p.c.diff(&prev.c, 1 << i) != 0 {
                changes.push((7 + i as usize, false));
            }
        }
        for (idx, _) in changes {
            let since_edge = now - self.last_ck_edge_t;
            if active && since_edge < tih && since_edge >= 0 {
                let pin = if idx < 7 { format!("R{idx}") } else { format!("C{}", idx - 7) };
                self.viol(Rule::tIH, format!("{pin} changed {since_edge} ps after a CK edge (tIH {tih} ps)"));
            }
            let w = now - self.chg_cmd[idx];
            if active && w > 0 && w < tipw && self.chg_cmd[idx] > i64::MIN / 4 {
                let pin = if idx < 7 { format!("R{idx}") } else { format!("C{}", idx - 7) };
                self.viol(Rule::tIPW, format!("{pin} pulse {w} ps (tIPW {tipw} ps)"));
            }
            self.chg_cmd[idx] = now;
        }
        if p.cke.diff(&prev.cke, 1) != 0 {
            let since = now - self.last_ck_rise_t;
            if self.life == Life::Run && since < tih && since >= 0 {
                self.viol(Rule::tIH, format!("CKE changed {since} ps after a CK rising edge (tIH {tih} ps)"));
            }
            self.chg_cmd[16] = now;
        }
        // data pins: hold against the last captured WDQS edge of the DWORD, pulse width, change times
        let tdh = self.need(Rule::tDH, self.c.tdh);
        let tdpw = self.need(Rule::tDPW, self.c.tdpw);
        let write_window = !self.wr.is_empty();
        for g in 0..16usize {
            let d = g / 4;
            let lane_mask = 0xffu128 << (8 * g);
            let mut ch = p.dq.diff(&prev.dq, lane_mask);
            let dm_ch = p.dm.diff(&prev.dm, 1 << g) != 0;
            let dbi_ch = p.dbi.diff(&prev.dbi, 1 << g) != 0;
            if ch == 0 && !dm_ch && !dbi_ch {
                continue;
            }
            let mut idxs: Vec<usize> = Vec::new();
            while ch != 0 {
                let b = ch.trailing_zeros() as usize;
                idxs.push(b);
                ch &= ch - 1;
            }
            if dm_ch {
                idxs.push(128 + g);
            }
            if dbi_ch {
                idxs.push(144 + g);
            }
            for i in idxs {
                if write_window {
                    let since = now - self.last_dqs_for_hold[d];
                    if since >= 0 && since < tdh {
                        self.viol(Rule::tDH, format!("data pin {i} changed {since} ps after a captured WDQS edge of DWORD {d} (tDH {tdh} ps)"));
                    }
                    let w = now - self.chg_data[i];
                    if self.chg_data[i] > i64::MIN / 4 && w > 0 && w < tdpw && !self.wr.is_empty() {
                        self.viol(Rule::tDPW, format!("data pin {i} pulse {w} ps (tDPW {tdpw} ps)"));
                    }
                }
                self.chg_data[i] = now;
            }
        }
        for d in 0..4usize {
            if p.par.diff(&prev.par, 1 << d) != 0 {
                let since = now - self.last_dqs_for_hold[d];
                if !self.wr.is_empty() && since >= 0 && since < tdh {
                    self.viol(Rule::tDH, format!("PAR{d} changed {since} ps after a captured WDQS edge (tDH {tdh} ps)"));
                }
                self.chg_data[160 + d] = now;
            }
        }
    }

    // ================================================================== clock
    fn watch_clock(&mut self, p: &PinsIn) {
        let t = p.ck_t.level();
        let c = p.ck_c.level();
        let level = match (t, c) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        let Some(l) = level else { return };
        match self.ck_level {
            None => {
                self.ck_level = Some(l);
            }
            Some(old) if old != l => {
                self.ck_level = Some(l);
                if l {
                    self.rising(p);
                } else {
                    self.falling(p);
                }
            }
            _ => {}
        }
    }

    fn rising(&mut self, p: &PinsIn) {
        let now = self.now;
        self.rises += 1;
        self.cyc = self.rises - 1;
        self.h = 2 * self.cyc;
        let prev = self.t_rise_prev;
        self.t_rise_prev = Some(now);
        self.t_rise = now;
        // clock period / pulse width checks
        if let Some(pt) = prev {
            self.period = now - pt;
            let in_run = self.life == Life::Run && self.pwr == Pwr::Active && self.cke_prev;
            let (tmin, tmax) = (self.need(Rule::tCK, self.c.tck_min), self.need(Rule::tCK, self.c.tck_max));
            if in_run {
                if (self.period as i64) < tmin {
                    self.viol(Rule::tCK, format!("clock period {} ps < tCK(min) {tmin} ps", self.period));
                } else if self.period as i64 > tmax {
                    self.viol(Rule::tCK, format!("clock period {} ps > tCK(max) {tmax} ps", self.period));
                }
                // low pulse (previous falling edge to this rising edge) against tCL (a fraction of the clock's own period)
                let low = now as i64 - self.t_fall as i64;
                let per = self.period as i64;
                let lo = self.need(Rule::tCL, crate::timing::frac_min(470_000, per));
                let hi = self.need(Rule::tCL, crate::timing::frac_max(530_000, per));
                if low < lo || low > hi {
                    self.viol(Rule::tCL, format!("CK low pulse {low} ps outside {lo}..{hi} ps"));
                }
                let high = self.t_fall as i64 - pt as i64;
                let hlo = self.need(Rule::tCH, crate::timing::frac_min(470_000, per));
                let hhi = self.need(Rule::tCH, crate::timing::frac_max(530_000, per));
                if high < hlo || high > hhi {
                    self.viol(Rule::tCH, format!("CK high pulse {high} ps outside {hlo}..{hhi} ps"));
                }
            }
            let ok = self.period as i64 >= self.c.tck_min && self.period as i64 <= self.c.tck_max;
            self.good_edges = if ok { self.good_edges + 1 } else { 1 };
            if self.pwr != Pwr::Active && !ok && !self.pd_clock_gap_seen {
                self.pd_clock_gap_seen = true;
                self.pd_edges_at_gap = self.pd_clock_edges;
            }
        } else {
            self.good_edges = 1;
        }
        self.last_ck_rise_t = now as i64;
        self.last_ck_edge_t = now as i64;
        // tDSS: a WDQS falling edge must be at least tDSS before this CK rising edge
        let tdss = self.need(Rule::tDSS, self.c.tdss);
        for d in 0..4usize {
            let since = now as i64 - self.last_wdqs_fall_t[d];
            if self.last_wdqs_fall_t[d] > i64::MIN / 4 && since >= 0 && since < tdss && self.wdqs_dword_active(d) {
                self.viol(Rule::tDSS, format!("WDQS{d} fell {since} ps before the CK rising edge (tDSS {tdss} ps)"));
                self.last_wdqs_fall_t[d] = i64::MIN / 2;
            }
        }
        if self.life == Life::Reset {
            self.have_rise = false;
            self.update_levels();
            return;
        }
        // CKE sample (rising edge only)
        self.cke_cur = match p.cke.level() {
            Some(l) => l,
            None => {
                if self.life == Life::Run {
                    self.viol(Rule::x_pin, "CKE unknown at a rising edge");
                }
                self.cke_cur
            }
        };
        let (nr, nc) = self.bus_widths();
        let r = self.remap.row_in(&p.r, &p.rr, self.cfg.org.has_r6());
        let c = self.remap.col_in(&p.c, &p.rc, self.cfg.org.has_r6());
        self.rise_r = r.masked((1 << nr) - 1);
        self.rise_c = c.masked((1 << nc) - 1);
        self.have_rise = true;
        // setup of the rising sample (R, C and CKE)
        self.check_setup(true);
        self.update_levels();
        self.advance_outputs_edge();
        self.clock_pd_tracking();
    }

    fn falling(&mut self, p: &PinsIn) {
        let now = self.now;
        self.t_fall = now;
        self.last_ck_edge_t = now as i64;
        self.h = 2 * self.cyc + 1;
        if self.life == Life::Reset || !self.have_rise {
            self.update_levels();
            return;
        }
        let (nr, nc) = self.bus_widths();
        let r = self.remap.row_in(&p.r, &p.rr, self.cfg.org.has_r6());
        let c = self.remap.col_in(&p.c, &p.rc, self.cfg.org.has_r6());
        let (fr, fc) = (r.masked((1 << nr) - 1), c.masked((1 << nc) - 1));
        self.check_setup(false);
        self.finish_cycle(fr, fc);
        self.have_rise = false;
        self.advance_outputs_edge();
    }

    /// tIS: R / C pins (and CKE on the rising edge) must have been stable for tIS before the sampling edge.
    fn check_setup(&mut self, rising: bool) {
        if !(self.cmd_checks_active() || rising && self.life != Life::Reset) {
            return;
        }
        let tis = self.need(Rule::tIS, self.c.tis);
        let now = self.now as i64;
        let (nr, nc) = self.bus_widths();
        let pwr_cmd = self.cmd_checks_active();
        let mut bad: Option<String> = None;
        if pwr_cmd {
            for i in 0..nr as usize {
                if now - self.chg_cmd[i] < tis {
                    bad = Some(format!("R{i} changed {} ps before the CK edge (tIS {tis} ps)", now - self.chg_cmd[i]));
                }
            }
            for i in 0..nc as usize {
                if now - self.chg_cmd[7 + i] < tis {
                    bad = Some(format!("C{i} changed {} ps before the CK edge (tIS {tis} ps)", now - self.chg_cmd[7 + i]));
                }
            }
        }
        if rising && self.life == Life::Run && now - self.chg_cmd[16] < tis {
            bad = Some(format!("CKE changed {} ps before the CK rising edge (tIS {tis} ps)", now - self.chg_cmd[16]));
        }
        if let Some(b) = bad {
            self.viol(Rule::tIS, b);
        }
    }

    // ================================================================== the command cycle
    fn finish_cycle(&mut self, fr: Bits, fc: Bits) {
        let n = self.cyc;
        let (rr, rc) = (self.rise_r, self.rise_c);
        let (cke_prev, cke) = (self.cke_prev, self.cke_cur);
        self.cur_taint = false;
        let (nr, nc) = self.bus_widths();
        // the AWORD MISR modes: command decode and CKE are off, every cycle is data (§6.9.2 d, f)
        if self.lb.aw_en && (self.pwr != Pwr::Active || self.life == Life::Init) {
            self.lb_aword_cycle(&rr, &fr, &rc, &fc, cke);
            self.cke_prev = cke;
            return;
        }
        if self.life == Life::Init && !cke && !cke_prev {
            self.cke_prev = cke;
            return;
        }
        // power-down / self refresh
        if self.pwr != Pwr::Active {
            if cke {
                self.exit_power(&rr, &rc, &fr, &fc);
                self.cke_prev = cke;
                return;
            }
            if n <= self.pd_entry_cyc + self.need(Rule::tCPDED, self.c.tcpded).max(0) as u64 {
                self.tcpded_window(&rr, &rc, &fr, &fc);
            } else if self.lb_dword() {
                self.lb_pd_cmds(&rr, &fr, &rc, &fc);
            }
            self.cke_prev = cke;
            return;
        }
        // unknown command pins
        let rm = (1u128 << nr) - 1;
        let cm = (1u128 << nc) - 1;
        let mut unk = false;
        if !self.rise_r_known(&rr, rm) || !fr.is_known(rm) {
            self.viol(Rule::x_pin, format!("unknown on the row bus (rise {:#x}/{:#x}, fall {:#x}/{:#x})", rr.val, rr.unk, fr.val, fr.unk));
            unk = true;
        }
        if !self.rise_r_known(&rc, cm) || !fc.is_known(cm) {
            self.viol(Rule::x_pin, format!("unknown on the column bus (rise {:#x}/{:#x}, fall {:#x}/{:#x})", rc.val, rc.unk, fc.val, fc.unk));
            unk = true;
        }
        let (rr, fr) = (rr.masked(rm), fr.masked(rm));
        let (rc, fc) = (rc.masked(cm), fc.masked(cm));
        let _ = unk;
        // command / address parity (all cycles, including RNOP / CNOP and the second ACT cycle)
        self.check_parity_inner(&rr, &fr, &rc, &fc, nr, nc);
        let cke_fall = cke_prev && !cke;
        let mut row = RowCmd::Rnop;
        let mut act2 = None;
        if let Some(a) = self.act_pend.take() {
            act2 = Some(a);
        } else {
            row = command::decode_row(&self.cfg, &rr, &fr, cke_prev, cke);
        }
        let col = command::decode_col(&self.cfg, &rc, &fc);
        if cke_fall {
            // CKE HIGH -> LOW: power-down entry (RNOP + CNOP) or self refresh entry (REF + CNOP)
            if act2.is_some() {
                self.viol(Rule::cke_cnop, "CKE went LOW in the second cycle of an ACTIVATE");
            }
            if !matches!(row, RowCmd::Pde | RowCmd::Sre) && act2.is_none() {
                self.viol(Rule::cke_cnop, format!("CKE went LOW with {row:?} on the row bus (needs RNOP or REF)"));
            }
            if col != ColCmd::Cnop {
                self.viol(Rule::cke_cnop, format!("CKE went LOW with {col:?} on the column bus (needs CNOP)"));
            }
        }
        // first command gate after power-up / exit: only RNOP / CNOP
        if let Some(a) = act2 {
            self.exec_act2(a, &rr, &fr);
            if !matches!(col, ColCmd::Cnop) {
                self.exec_col(col, &rc, &fc);
            }
        } else {
            self.exec_cycle_cmds(row, col, &rr, &fr, &rc, &fc);
        }
        if cke_fall {
            match row {
                RowCmd::Sre => self.enter_self_refresh(),
                _ => self.enter_power_down(),
            }
        }
        self.cke_prev = cke;
        self.end_of_cycle_housekeeping();
    }

    fn rise_r_known(&self, b: &Bits, m: u128) -> bool {
        b.is_known(m)
    }

    pub(crate) fn check_parity_inner(&mut self, rr: &Bits, fr: &Bits, rc: &Bits, fc: &Bits, nr: u32, nc: u32) {
        if !self.mr.ca_parity() || self.cyc < self.par_start_cyc {
            return;
        }
        let bad_r = !command::parity_ok(rr, fr, nr);
        let bad_c = !command::parity_ok(rc, fc, nc);
        if bad_r || bad_c {
            self.det_ca += 1;
            let at = self.cyc + self.c.tparac as u64;
            self.aerr.insert(at);
            self.tr(|| format!("CA parity error row {bad_r} col {bad_c}: AERR at cycle {at}"));
            self.viol(Rule::ca_parity_error, format!("row bus {bad_r} column bus {bad_c}"));
        }
    }

    fn exec_cycle_cmds(&mut self, row: RowCmd, col: ColCmd, rr: &Bits, fr: &Bits, rc: &Bits, fc: &Bits) {
        // MRS needs RNOP on the row bus; REF / SRE / PDE need CNOP on the column bus
        match (&row, &col) {
            (RowCmd::Rnop, ColCmd::Mrs { .. }) => {}
            (_, ColCmd::Mrs { .. }) => self.viol(Rule::bus_pairing, format!("MRS with {row:?} on the row bus (needs RNOP)")),
            (RowCmd::Ref { .. }, c) if *c != ColCmd::Cnop => {
                self.viol(Rule::bus_pairing, format!("{row:?} with {c:?} on the column bus (needs CNOP)"))
            }
            _ => {}
        }
        self.exec_row(row, rr, fr);
        self.exec_col(col, rc, fc);
    }

    /// Outputs that depend on the cycle: AERR / DERR (a one-clock pulse tPARAC / tPARDQ after the cycle).
    fn update_levels(&mut self) {
        let cyc = self.cyc;
        self.aerr_level = self.aerr.contains(&cyc);
        let mut d = 0u8;
        for i in 0..4 {
            if self.derr[i].contains(&cyc) {
                d |= 1 << i;
            }
        }
        self.derr_level = d;
        // forget old entries
        let keep = cyc.saturating_sub(2);
        self.aerr = self.aerr.split_off(&keep);
        for i in 0..4 {
            self.derr[i] = self.derr[i].split_off(&keep);
        }
    }

    fn clock_pd_tracking(&mut self) {
        if self.pwr != Pwr::Active {
            self.pd_clock_edges += 1;
        }
    }

    pub(crate) fn wdqs_dword_active(&self, d: usize) -> bool {
        self.wr.iter().any(|b| self.cfg.dwords_of(b.pc).contains(&d))
    }

    /// Set the output state of the channel at the current half-cycle edge (read data, strobes).
    pub(crate) fn advance_outputs_edge(&mut self) {
        self.step_read_outputs();
    }

    /// Build the PinsOut of this instant.
    pub(crate) fn assemble_outputs(&mut self) -> PinsOut {
        let mut o = self.read_pins_out();
        o.derr = Bits::known(self.derr_level as u128);
        o.aerr = Bits::bit(self.aerr_level);
        o.temp = Bits::known(crate::timing::temp_code(self.temp_c) as u128);
        let ct = self.cattrip_sticky || self.mr.cattrip_force(self.cfg.variant);
        o.cattrip = Bits::bit(ct);
        o.wso = self.wsp.wso();
        self.out_cache = o;
        o
    }
}
