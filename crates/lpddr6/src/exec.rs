// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command execution: bank state machine, column commands and their data bursts, refresh, mode registers, power states, training and
//! PRAC / RFM. Every limit is checked through [`Device::need`] / [`Device::need_t`] so each one is a named rule.
//!
//! Time base: `cy(t)` is the absolute CK cycle index of a picosecond time; the cycle of a command is the one of its second rising
//! edge R2 (JESD209-6 7.4.2.2), so a latency of n nCK is `c2 + n`.

use crate::command::{Cmd, Frame};
use crate::config::{self, Latency};
use crate::device::{Device, RdBurst, WrBurst, WrKind};
use crate::link_ecc;
use crate::memory::{Addr, Col};
use crate::mr;
use crate::packet;
use crate::pins::Bits;
use crate::rules::Rule;

/// The mode-dependent nCK values of one sub-channel.
#[derive(Clone, Copy, Debug)]
pub struct Tm {
    pub lat: Latency,
    pub trcdr: i64,
    pub trcdw: i64,
    pub tras: i64,
    pub trpab: i64,
    pub trppb: i64,
    pub trrd: i64,
    pub tfaw: i64,
    pub twtr_s: i64,
    pub twtr_l: i64,
    pub band: usize,
}

const HALF: i64 = i64::MIN / 2;

impl Tm {
    /// Resolve the nCK limits of a configuration (Tables 49-72, 414-423); `None` when the band is TBD for this variant.
    pub fn resolve(cfg: &crate::config::Config, v: config::Variant, band: usize) -> Option<Tm> {
        let lat = config::latency(v, band)?;
        let ac = config::core_ac(v);
        let n = |ns: f64| cfg.ns_to_nck(ns);
        let trrd = n(3.75).max(4);
        Some(Tm {
            lat,
            trcdw: n(ac[0]).max(2),
            trcdr: n(ac[1]).max(2),
            tras: n(20.0).max(4),
            trpab: lat.nacu + n(ac[3]).max(4),
            trppb: lat.nacu + n(ac[4]).max(4),
            trrd,
            tfaw: 4 * trrd,
            twtr_s: n(ac[7]).max(6),
            twtr_l: n(ac[8]).max(6),
            band,
        })
    }
}

impl Device {
    pub(crate) fn cy(&self, t: u64) -> i64 {
        let k = self.cfg.tck_ps as u64;
        ((t + k / 2) / k) as i64
    }

    /// nCK values for logical sub-channel `lg`; `None` (and a `mr_tbd_band` violation) when the band is TBD.
    pub fn tm(&mut self, lg: usize) -> Option<Tm> {
        let band = self.lg[lg].mr.mr1_band();
        let v = self.variant(lg);
        let r = Tm::resolve(&self.cfg, v, band);
        if r.is_none() {
            self.flag(Rule::mr_tbd_band, format!("MR1 band {band} is not specified (TBD) for this configuration"));
        }
        r
    }

    /// `need` on the command lattice (both references are R2 cycles).
    fn chk(&mut self, rule: Rule, since: i64, limit: i64, now: i64, what: &str) {
        self.need(rule, since, limit, now, true, what);
    }
    /// Limit relative to a picosecond reference (clock may have been stopped): elapsed whole nCK >= limit.
    fn chk_t(&mut self, rule: Rule, since_t: u64, limit: i64, now_t: u64, parity: Option<i64>, what: &str) {
        #[cfg(feature = "mutation")]
        let limit = crate::mutation::rule_limit(rule.name(), limit, parity);
        #[cfg(not(feature = "mutation"))]
        let _ = parity;
        let need_ps = limit.max(0) as u64 * self.cfg.tck_ps as u64;
        let el = now_t.saturating_sub(since_t);
        if el < need_ps {
            self.flag(rule, format!("{what}: {el} ps after the reference, limit {limit} nCK ({need_ps} ps)"));
        }
    }

    fn lg_of(&self, p: usize, cmd: &Cmd) -> usize {
        if !self.eff_mode(p) {
            return p;
        }
        use Cmd::*;
        (match *cmd {
            Pre { sc, .. } | Ref { sc, .. } | Act1 { sc, .. } | Wr { sc, .. } | Rd { sc, .. } | Mrr { sc, .. } => sc,
            _ => 0,
        } & 1) as usize
    }

    pub(crate) fn exec_parity_error(&mut self, p: usize, _frame: &Frame) {
        self.detected_parity += 1;
        let v = self.lg[p].mr.raw(97, 0) | 0x20;
        self.lg[p].mr.set_raw(97, 0, v);
        self.flag(Rule::ca_parity_error, format!("CA parity error on sub-channel {p}: command ignored, logged in MR97 OP[5]"));
    }

    // ---------------------------------------------------------------------------------------------------- dispatch
    pub(crate) fn exec_command(&mut self, p: usize, cmd: Cmd, frame: &Frame, r1_t: u64, r1_edge: i64, r2_t: u64, r2_edge: i64) {
        let _ = frame;
        let lg = self.lg_of(p, &cmd);
        let c2 = self.cy(r2_t);
        let _ = r2_edge;
        if cmd == Cmd::Des {
            return;
        }
        if cmd != Cmd::Nop {
            let (before, until) = (self.viol.len(), self.fe[p].cksnc_until);
            self.need(Rule::tCKSNC, 0, until, r1_edge, true, "command after the sync NOP (only DES is allowed)");
            if self.viol.len() > before {
                return;
            }
        }
        if self.lg[lg].first_cmd_t.is_none() {
            self.lg[lg].first_cmd_t = Some(r1_t);
        }
        self.t_trace(format!("sc{lg}: {cmd:?} c2={c2}"));
        // ---- states that restrict everything
        if self.pre_state_checks(lg, &cmd, c2, r1_t) {
            return;
        }
        // ---- ACT-1 .. ACT-2 pairing
        if let Some((_, _, _)) = self.lg[lg].act1 {
            if !matches!(cmd, Cmd::Act2 { .. } | Cmd::Cas { .. } | Cmd::Wr { .. } | Cmd::Rd { .. } | Cmd::Pre { .. } | Cmd::Ref { .. } | Cmd::Nop) {
                self.flag(Rule::act_pair, format!("{cmd:?} between ACT-1 and ACT-2"));
            }
        }
        // ---- training modes
        if (self.lg[lg].cbt || self.lg[lg].cst) && !matches!(cmd, Cmd::Nop | Cmd::Mrw1 { .. } | Cmd::Mrw2 { .. }) {
            self.flag(Rule::train_mode, format!("{cmd:?} in CBT/CS training mode (only NOP and the exit MRW)"));
            return;
        }
        if self.lg[lg].in_fifo_seq && !matches!(cmd, Cmd::Nop | Cmd::Ref { .. } | Cmd::Mrw1 { .. } | Cmd::Mrw2 { .. } | Cmd::Rff { .. } | Cmd::Wff { .. }) {
            self.flag(Rule::wfifo_cmd, format!("{cmd:?} between WFF and RFF (only DES, NOP, REF and MRW)"));
        }
        // ---- MRW-1 must be followed by MRW-2
        if let Some((ma, bc, c)) = self.lg[lg].mrw1 {
            if let Cmd::Mrw2 { op } = cmd {
                self.lg[lg].mrw1 = None;
                self.do_mrw(lg, ma, bc, op, c2);
                return;
            }
            self.lg[lg].mrw1 = None;
            self.flag(Rule::cmd_illegal, format!("{cmd:?} after MRW-1 (c={c}): MRW-2 must follow"));
        } else if matches!(cmd, Cmd::Mrw2 { .. }) {
            self.flag(Rule::cmd_illegal, "MRW-2 without MRW-1".into());
            return;
        }
        let tm = match self.tm(lg) {
            Some(t) => t,
            None => return,
        };
        self.lg[lg].prev_cmd_c = self.lg[lg].last_cmd_c;
        self.lg[lg].last_cmd_c = c2;
        if !matches!(cmd, Cmd::Nop) {
            self.lvl_write_gap(p, tm.lat.wl, c2);
        }
        match cmd {
            Cmd::Des | Cmd::Nop => {}
            Cmd::Rfu => self.flag(Rule::cmd_rfu, "RFU command encoding".into()),
            Cmd::PdxNt => {}
            Cmd::Pde => self.do_pde(p, lg, &tm, c2, r2_t),
            Cmd::Sre { pd } => self.do_sre(p, lg, pd, c2, r2_t),
            Cmd::Srx => self.do_srx(p, lg, c2, r2_t),
            Cmd::Pre { ab, bank, .. } => self.do_pre(lg, &tm, ab, bank, c2),
            Cmd::Ref { ab, rfm, bank, other, .. } => self.do_ref(lg, &tm, ab, rfm, bank, other, c2, r2_t),
            Cmd::Act1 { row_hi, bank, .. } => self.do_act1(lg, bank, row_hi, c2),
            Cmd::Act2 { row_lo } => self.do_act2(lg, &tm, row_lo, c2, r2_t),
            Cmd::Wr { long, ws, ap, col, bank, target, .. } => self.do_wr(p, lg, &tm, long, ws, ap, col, bank, target, c2, r2_t),
            Cmd::Rd { long, ws, ap, col, bank, .. } => self.do_rd(p, lg, &tm, long, ws, ap, col, bank, c2, r2_t),
            Cmd::Cas { ws, ws_off } => self.do_cas(p, lg, &tm, ws, ws_off, c2, r2_t),
            Cmd::Mrr { ws, ma, .. } => self.do_mrr(p, lg, &tm, ws, ma, c2, r2_t),
            Cmd::Mpc { op } => self.do_mpc(p, lg, &tm, op, c2, r2_t),
            Cmd::Mrw1 { ma, bc } => {
                self.init5(lg, r2_t);
                let g = self.lg[lg].mrw_done_c;
                let was_mrw = self.lg[lg].mrw_was_mrw;
                if was_mrw {
                    let t = self.cfg.max_ns_nck(14.0, 4);
                    self.chk(Rule::tMRD, g, t, c2, "MRW to MRW");
                }
                self.lg[lg].mrw1 = Some((ma, bc, c2));
            }
            Cmd::Mrw2 { .. } => {}
            Cmd::Wff { ws, target } => self.do_wff(p, lg, &tm, ws, target, c2, r2_t),
            Cmd::Rff { ws } => self.do_rff(p, lg, &tm, ws, c2, r2_t),
            Cmd::Rdc { ws } => self.do_rdc(p, lg, &tm, ws, c2, r2_t),
        }
        if !matches!(cmd, Cmd::Mrw1 { .. } | Cmd::Mrw2 { .. }) {
            self.lg[lg].mrw_was_mrw = false;
        }
    }

    /// Restrictions that come from the device state (self refresh, post-SRX, MRW/MRR/ZQ/FSP/VRCG busy, RFM, PRAC); true = command dropped.
    fn pre_state_checks(&mut self, lg: usize, cmd: &Cmd, c2: i64, r1_t: u64) -> bool {
        if *cmd == Cmd::Nop {
            return false;
        }
        let is_mr_class = matches!(cmd, Cmd::Mrr { .. } | Cmd::Mrw1 { .. } | Cmd::Wff { .. } | Cmd::Rff { .. } | Cmd::Rdc { .. } | Cmd::Mpc { .. });
        // self refresh
        if self.lg[lg].sr {
            let ok = matches!(cmd, Cmd::Pde | Cmd::Mrr { .. } | Cmd::Cas { .. } | Cmd::Srx | Cmd::Mpc { .. } | Cmd::Rff { .. } | Cmd::Wff { .. } | Cmd::Rdc { .. } | Cmd::Mrw1 { .. } | Cmd::Mrw2 { .. });
            if !ok {
                self.flag(Rule::sr_cmd, format!("{cmd:?} in self refresh"));
                return true;
            }
        }
        // after SRX
        let srx_t = self.lg[lg].srx_t;
        if srx_t != 0 && !matches!(cmd, Cmd::Srx) {
            if let Some(trfc) = self.cfg.trfc_ab_ns() {
                let txsr = self.cfg.ns_to_nck(trfc as f64) + self.cfg.max_ns_nck(7.5, 4);
                let (srx_c, tmr) = (self.lg[lg].srx_c, 2);
                if is_mr_class {
                    self.chk(Rule::tSRX_MR, srx_c, tmr, c2, "SRX to MRR/MRW/FIFO/RDC/MPC");
                } else if matches!(cmd, Cmd::Mrw2 { .. }) {
                    self.chk(Rule::tSRX_MR, srx_c, txsr, c2, "SRX to MRW-2");
                } else {
                    self.chk(Rule::tXSR, srx_c, txsr, c2, "SRX to a valid command");
                }
            }
        }
        // after PDX: tXP / tXPNT
        let pdx = self.lg[lg].pdx_t;
        if pdx != 0 && !self.lg[lg].pdx_checked {
            self.lg[lg].pdx_checked = true;
            if let Some(pc) = self.lg[lg].pdxnt_c.take() {
                let tx = self.cfg.max_ns_nck(10.0, 4);
                self.chk(Rule::tXPNT, pc, tx, c2, "PDX-NT (R2 edge) to the first command");
            } else {
                let tx = self.cfg.max_ns_nck(7.0, 4);
                self.chk_t(Rule::tXP, pdx, tx, r1_t, Some(0), "PDX to the first command");
            }
        }
        let (zq, vr, fsp, mrw, mrr, rfm) = (self.lg[lg].zqlat_until, self.lg[lg].vrcg_until, self.lg[lg].fsp_busy_until, self.lg[lg].mrw_done_c, self.lg[lg].mrr_c, self.lg[lg].rfm_until);
        if !matches!(cmd, Cmd::Pde) {
            self.chk(Rule::tZQLAT, 0, zq, c2, "command after the ZQ latch");
        }
        if !matches!(cmd, Cmd::Mrw1 { .. } | Cmd::Mrw2 { .. }) {
            self.chk(Rule::tVRCG, 0, vr, c2, "command after a VRCG change");
        }
        self.chk(Rule::tFC, 0, fsp, c2, "command after an FSP switch");
        if !matches!(cmd, Cmd::Pde | Cmd::Sre { .. }) {
            self.chk(Rule::tRFMab, 0, rfm, c2, "command after an RFMab");
        }
        if !matches!(cmd, Cmd::Mrw2 { .. } | Cmd::Pde) && self.lg[lg].mrw_was_mrw {
            let t = self.cfg.max_ns_nck(10.0, 4);
            if !matches!(cmd, Cmd::Mrw1 { .. }) {
                self.chk(Rule::tMRW, mrw, t, c2, "MRW to the next command");
            }
        }
        if !matches!(cmd, Cmd::Mrw2 { .. } | Cmd::Pde) {
            let t = 12;
            self.chk(Rule::tMRR, mrr, t, c2, "MRR to the next command");
        }
        // PRAC: counter initialisation and alert back-off
        if self.lg[lg].mr.raw(85, 0) & 4 != 0 && !matches!(cmd, Cmd::Ref { .. } | Cmd::Mrr { .. } | Cmd::Mrw1 { .. } | Cmd::Mrw2 { .. } | Cmd::Nop) {
            self.flag(Rule::aci_cmd, format!("{cmd:?} during PRAC counter initialisation"));
            return true;
        }
        if self.lg[lg].abo.pending {
            let now_t = self.now;
            let ab = self.lg[lg].abo;
            if matches!(cmd, Cmd::Act1 { .. } | Cmd::Act2 { .. }) && now_t as i64 > self.lit("tABO_ACT", ab.act_deadline_t as i64, 1000) && !ab.recovery {
                self.flag(Rule::tABO_ACT, format!("{cmd:?} after the tABO_ACT window of the alert back-off"));
            }
        }
        if self.lg[lg].abo.recovery && !matches!(cmd, Cmd::Ref { .. } | Cmd::Pde | Cmd::PdxNt | Cmd::Sre { .. } | Cmd::Pre { ab: true, .. } | Cmd::Mrr { .. }) {
            self.flag(Rule::abo_cmd, format!("{cmd:?} during the alert back-off recovery"));
        }
        false
    }

    // ---------------------------------------------------------------------------------------------------- power states
    fn all_idle(&self, lg: usize) -> bool {
        self.lg[lg].banks.iter().all(|b| !b.open)
    }

    fn do_pde(&mut self, p: usize, lg: usize, tm: &Tm, c2: i64, r2_t: u64) {
        let _ = (p, r2_t);
        let l = &self.lg[lg];
        let (last_rd, last_wr, last_pre, last_mrw, zq, last_cmd) = (l.last_rd, l.last_wr, l.last_pre_any, l.mrw_done_c, l.zq_latch_c, l.last_cmd_c);
        let _ = last_cmd;
        let (_, _, _, bmax) = config::bl_n(tm.band, false);
        let wckpst = self.cfg.ns_to_nck((self.lg[lg].mr.wckpst_x2() as f64) * self.cfg.tck_ps as f64 / 4000.0);
        let wck2dqo = self.cfg.ps_to_nck(if self.lg[lg].mr.wck_hf() { 1600 } else { 1900 });
        let wck2dqi = self.cfg.ps_to_nck(if self.lg[lg].mr.wck_hf() { 600 } else { 900 });
        if let Some(r) = last_rd {
            let (_, _, _, bmx) = config::bl_n(tm.band, r.long);
            let lim = tm.lat.rl + wck2dqo + bmx + wckpst;
            self.chk(Rule::PDE_read, r.c2, lim, c2, "READ/MRR/RFF/RDC to PDE");
        }
        if let Some(w) = last_wr {
            let (_, _, _, bmx) = config::bl_n(tm.band, w.long);
            let lim = tm.lat.wl + wck2dqi + bmx + tm.lat.nwtp + tm.lat.nacu;
            self.chk(Rule::PDE_write, w.c2, lim, c2, "WRITE to PDE");
        }
        let _ = bmax;
        {
            // 7.7.1: a PDE while the oscillator runs, or sooner than tOSCPD after its MPC, loses the count (and stops the oscillator)
            self.osc_tick(lg, c2);
            let since = c2 - self.lg[lg].osc_mpc_c;
            #[allow(unused_mut)]
            let mut tosc = self.cfg.max_ns_nck(40.0, 8);
            #[cfg(feature = "mutation")]
            if self.lg[lg].osc_mpc_c > i64::MIN / 4 {
                // the limit is only compared after an oscillator MPC: a PDE without one cannot change a verdict
                tosc = crate::mutation::rule_limit(Rule::osc_lost.name(), tosc, Some(since & 1));
            }
            for i in 0..2 {
                if self.lg[lg].osc_run[i].is_some() || (since < tosc && self.lg[lg].osc_mpc_c > i64::MIN / 4 && self.lg[lg].osc_c[i] > 0) {
                    self.lg[lg].osc_lost[i] = true;
                    self.lg[lg].osc_run[i] = None;
                }
            }
        }
        let tcmd = self.cfg.max_ns_nck(1.75, 4);
        self.chk(Rule::PDE_pre, last_pre, tcmd + tm.lat.nacu, c2, "PRE to PDE (nACU + tCMDPD)");
        let prev_cmd = self.lg[lg].prev_cmd_c;
        self.chk(Rule::tCMDPD, prev_cmd, tcmd, c2, "valid command to PDE");
        let t = self.cfg.max_ns_nck(14.0, 6);
        self.chk(Rule::tMRWPD, last_mrw, t, c2, "MRW to PDE");
        self.chk(Rule::tZQPD, zq, 4, c2, "ZQ latch to PDE");
        let lc = self.lg[lg].last_cmd_c;
        let _ = lc;
        self.lg[lg].pd = true;
        self.lg[lg].pde_c = c2;
        self.lg[lg].pde_t = r2_t;
        let pin = self.pin_of(lg);
        self.fe[pin].synced = false;
        self.lg[lg].wck_sync = false;
        self.lg[lg].wck_expiry = HALF;
    }

    fn do_sre(&mut self, p: usize, lg: usize, pd: bool, c2: i64, r2_t: u64) {
        let _ = p;
        if self.lg[lg].sr {
            self.flag(Rule::state, "SRE while already in self refresh".into());
            return;
        }
        if !self.all_idle(lg) {
            self.flag(Rule::state, "SRE with an open bank".into());
        }
        if self.lg[lg].srx_pending_ref {
            self.flag(Rule::srx_extra_ref, "SRE before the REFab (or 8 REFdb) that must follow SRX".into());
        }
        self.lg[lg].sr = true;
        self.lg[lg].sr_c = c2;
        self.lg[lg].sre_t = r2_t;
        let _ = pd;
        if pd {
            self.lg[lg].pd = true;
            self.lg[lg].pde_c = c2;
            self.lg[lg].pde_t = r2_t;
        }
        self.lg[lg].wck_sync = false;
    }

    fn do_srx(&mut self, p: usize, lg: usize, c2: i64, r2_t: u64) {
        let _ = p;
        if !self.lg[lg].sr {
            self.flag(Rule::state, "SRX outside self refresh".into());
            return;
        }
        let (since, t) = (self.lg[lg].sr_c, self.cfg.max_ns_nck(15.0, 4));
        self.chk(Rule::tSR, since, t, c2, "SRE to SRX");
        // tCKSSR (Table 303): after a clock stop in self refresh the clock must run 2 tCK + tXP before the SRX (measured at its R2 edge, defined here)
        if self.cfg.opt.clock_stop && self.fe[p].ck_start_t > self.lg[lg].sre_t {
            let tck = self.cfg.tck_ps as i64;
            let need = self.lit("tCKSSR", 2 * tck + self.cfg.max_ns_nck(7.0, 4) * tck, 2 * tck) as u64;
            let got = r2_t.saturating_sub(self.fe[p].ck_start_t);
            if got < need {
                self.flag(Rule::tCKSSR, format!("SRX {got} ps after the clock restart, tCKSSR = {need} ps"));
            }
        }
        self.lg[lg].sr = false;
        self.lg[lg].srx_c = c2;
        self.lg[lg].srx_t = r2_t;
        let opt = self.lg[lg].mr.raw(25, 0) & 0x80 != 0;
        let _ = opt;
        self.lg[lg].srx_pending_ref = true;
        self.lg[lg].refreshed = 0;
        self.lg[lg].ref_full_t = r2_t;
        for b in self.lg[lg].banks.iter_mut() {
            b.ap_at = None;
        }
    }

    // ---------------------------------------------------------------------------------------------------- bank commands
    fn do_act1(&mut self, lg: usize, bank: u8, row_hi: u8, c2: i64) {
        if self.lg[lg].act1.is_some() {
            self.flag(Rule::act_pair, "ACT-1 while a previous ACT-1 waits for its ACT-2".into());
        }
        if self.lg[lg].banks[bank as usize].open {
            self.flag(Rule::state, format!("ACT to bank {bank} which is already active"));
        }
        self.lg[lg].act1 = Some((bank, row_hi, c2));
    }

    fn do_act2(&mut self, lg: usize, tm: &Tm, row_lo: u16, c2: i64, r2_t: u64) {
        let Some((bank, row_hi, _)) = self.lg[lg].act1.take() else {
            self.flag(Rule::act_pair, "ACT-2 without ACT-1".into());
            return;
        };
        let row = (row_hi as u32) << 11 | row_lo as u32;
        if row >= self.cfg.rows() {
            self.flag(Rule::cmd_illegal, format!("row {row} is beyond the {} rows of the bank", self.cfg.rows()));
        }
        let b = self.lg[lg].banks[bank as usize];
        self.chk(b.ready_rule, 0, b.ready, c2, "ACT after the previous operation of the bank");
        let l = &self.lg[lg];
        let (last_act, hist) = (l.last_act_c, l.act_hist.clone());
        self.chk(Rule::tRRD, last_act, tm.trrd, c2, "ACT to ACT");
        if hist.len() >= 4 {
            let first = hist[hist.len() - 4];
            self.chk(Rule::tFAW, first, tm.tfaw, c2, "fifth ACT in the tFAW window");
        }
        if b.act_c > HALF {
            let rp = if b.ready_rule == Rule::tRPab { tm.trpab } else { tm.trppb };
            self.chk(Rule::tRC, b.act_c, tm.tras + rp, c2, "ACT to ACT of the same bank");
        }
        let l = &mut self.lg[lg];
        let bk = &mut l.banks[bank as usize];
        bk.open = true;
        bk.row = row;
        bk.act_c = c2;
        bk.pre_ok = c2 + tm.tras;
        bk.pre_rule = Rule::tRAS;
        bk.ap_at = None;
        l.last_act_c = c2;
        l.act_hist.push(c2);
        if l.act_hist.len() > 8 {
            l.act_hist.remove(0);
        }
        // refresh of another pair: tdbR2act
        let dbc = l.refdb_c;
        let _ = r2_t;
        let t = self.cfg.ns_to_nck(7.5);
        self.chk(Rule::tdbR2act, dbc, t, c2, "REFdb to ACT of another bank pair");
        self.prac_act(lg, bank, row, r2_t);
    }

    fn do_pre(&mut self, lg: usize, tm: &Tm, ab: bool, bank: u8, c2: i64) {
        let (last_pre, _) = (self.lg[lg].last_pre_any, 0);
        self.chk(Rule::tPPD, last_pre, 4, c2, "PRE to PRE");
        self.lg[lg].last_pre_any = c2;
        let targets: Vec<usize> = if ab { (0..16).collect() } else { vec![bank as usize] };
        for i in targets {
            let b = self.lg[lg].banks[i];
            if !b.open {
                continue;
            }
            self.chk(Rule::tRAS, b.act_c, tm.tras, c2, "ACT to PRE");
            self.chk(b.pre_rule, 0, b.pre_ok, c2, "column command to PRE");
            let tmax = self.tras_max(lg, tm);
            if c2 - b.act_c > self.lit("tRAS_max", tmax, 1) {
                self.flag(Rule::tRAS_max, format!("bank {i} open {} nCK, maximum {tmax} nCK", c2 - b.act_c));
            }
            let bk = &mut self.lg[lg].banks[i];
            bk.open = false;
            bk.ready = c2 + if ab { tm.trpab } else { tm.trppb };
            bk.ready_rule = if ab { Rule::tRPab } else { Rule::tRPpb };
            bk.last_pre_c = c2;
        }
    }

    /// tRAS maximum in nCK: Min(9 x tREFI x multiplier, 70.2 us) - tACU (Tables 414/419-423).
    fn tras_max(&self, lg: usize, tm: &Tm) -> i64 {
        let mult = self.refresh_mult(lg);
        let a = (9.0 * 3906.0 * mult) as i64 * 1000 / 1000; // ns x 1000? kept in ps below
        let _ = a;
        let ps = ((9.0 * 3_906_000.0 * mult) as i64).min(70_200_000);
        self.cfg.ps_to_nck(ps) - tm.lat.nacu
    }
    /// tREFIe / tREFI for the refresh multiplier RM of MR4 OP[4:0] (Table 78): tREFIe = tREFI / RM (RM 8x .. 0.125x; "defined here" reading of Table 301).
    pub(crate) fn refresh_mult(&self, lg: usize) -> f64 {
        const RM: [f64; 16] = [1.0, 8.0, 6.0, 4.0, 3.3, 2.5, 2.0, 1.7, 1.3, 1.0, 0.7, 0.5, 0.25, 0.25, 0.125, 0.125];
        let c = (self.lg[lg].mr.raw(4, 0) & 0x1f) as usize;
        1.0 / RM[c.min(15)]
    }

    // ---------------------------------------------------------------------------------------------------- refresh
    fn do_ref(&mut self, lg: usize, tm: &Tm, ab: bool, rfm: bool, bank: u8, other: u8, c2: i64, r2_t: u64) {
        let _ = tm;
        if self.lg[lg].act1.is_some() {
            self.flag(Rule::act_pair, "REF to the same bank between ACT-1 and ACT-2".into());
        }
        let trfc_ab = self.cfg.trfc_ab_ns();
        let trfc_db = self.cfg.trfc_db_ns();
        let l = &self.lg[lg];
        let (refab_c, refdb_c) = (l.refab_c, l.refdb_c);
        if rfm {
            // RFMab / RFMpb: duration (4+1) x tRRF
            let dur = self.cfg.ns_to_nck(if ab { 5.0 * 80.0 } else { 5.0 * 70.0 });
            if ab {
                if !self.all_idle(lg) {
                    self.flag(Rule::ref_bank_busy, "RFMab with an open bank".into());
                }
                self.lg[lg].rfm_until = c2 + dur;
                for b in self.lg[lg].banks.iter_mut() {
                    b.ready = b.ready.max(c2 + dur);
                    b.ready_rule = Rule::tRFMab;
                }
            } else {
                for i in [bank as usize, other as usize] {
                    if self.lg[lg].banks[i].open {
                        self.flag(Rule::ref_bank_busy, format!("RFMpb to active bank {i}"));
                    }
                    let b = &mut self.lg[lg].banks[i];
                    b.ready = b.ready.max(c2 + dur);
                    b.ready_rule = Rule::tRFMpb;
                }
            }
            self.prac_rfm(lg, r2_t);
            return;
        }
        if ab {
            if !self.all_idle(lg) {
                self.flag(Rule::ref_bank_busy, "REFab with an open bank".into());
            }
            for i in 0..16 {
                let b = self.lg[lg].banks[i];
                self.chk(b.ready_rule, 0, b.ready, c2, "REFab after the previous operation of a bank");
            }
            if let Some(n) = trfc_ab {
                let t = self.cfg.ns_to_nck(n as f64);
                for b in self.lg[lg].banks.iter_mut() {
                    b.ready = c2 + t;
                    b.ready_rule = Rule::tRFCab;
                }
            }
            let _ = refab_c;
            self.lg[lg].refab_c = c2;
            self.lg[lg].refreshed = 0xffff;
            self.lg[lg].srx_pending_ref = false;
            self.note_refresh(lg, r2_t, 8, true);
            return;
        }
        // REFdb of banks (bank, other)
        let (b0, b1) = (bank as usize, other as usize);
        for i in [b0, b1] {
            if self.lg[lg].banks[i].open {
                self.flag(Rule::ref_bank_busy, format!("REFdb to active bank {i}"));
            }
            let b = self.lg[lg].banks[i];
            self.chk(b.ready_rule, 0, b.ready, c2, "REFdb after the previous operation of the bank");
        }
        let all = self.lg[lg].refreshed == 0xffff;
        if all {
            self.lg[lg].refreshed = 0;
        }
        let m = (1u16 << b0) | (1u16 << b1);
        if self.lg[lg].refreshed & m != 0 {
            self.flag(Rule::ref_order, format!("REFdb repeats bank pair ({b0},{b1}) before all 16 banks are refreshed"));
        }
        let prev_pair = self.lg[lg].refdb_pair;
        if prev_pair != (255, 255) {
            let same = (prev_pair.0 & 3) == (bank & 3);
            let n = self.cfg.ns_to_nck(if same { 47.0 } else { 90.0 });
            self.chk(if same { Rule::tdbR2dbR_S } else { Rule::tdbR2dbR_L }, refdb_c, n, c2, "REFdb to REFdb");
        }
        let _ = refab_c;
        if let Some(n) = trfc_db {
            let t = self.cfg.ns_to_nck(n as f64);
            for i in [b0, b1] {
                let b = &mut self.lg[lg].banks[i];
                b.ready = c2 + t;
                b.ready_rule = Rule::tRFCdb;
            }
        }
        self.lg[lg].refreshed |= m;
        self.lg[lg].refdb_c = c2;
        self.lg[lg].refdb_pair = (bank, other);
        let complete = self.lg[lg].refreshed == 0xffff;
        if complete {
            self.lg[lg].srx_pending_ref = false;
        }
        self.note_refresh(lg, r2_t, 1, complete);
    }

    /// Refresh bookkeeping (tREFI postpone / burst limits). `weight` counts in 1/8 of a REFab.
    fn note_refresh(&mut self, lg: usize, t: u64, weight: u32, full: bool) {
        let tref = (3_906_000.0 * self.refresh_mult(lg)) as u64;
        let l = &mut self.lg[lg];
        l.ref_log.push((t, weight));
        l.ref_log.retain(|(x, _)| t - x <= 2 * tref);
        let sum: u32 = l.ref_log.iter().map(|x| x.1).sum();
        let last_full = l.ref_full_t;
        if full {
            l.ref_full_t = t;
        }
        if sum as i64 > self.lit("tREFI_burst", 16 * 8, 1) {
            self.flag(Rule::tREFI_burst, format!("{} REFab-equivalents within 2 x tREFIe, at most 16", sum / 8));
        }
        if last_full != 0 && full && (t - last_full) as i64 > self.lit("tREFI_postpone", 9 * tref as i64, 1_000_000) {
            self.flag(Rule::tREFI_postpone, format!("{} ps between full refresh passes, at most 9 x tREFIe = {} ps", t - last_full, 9 * tref));
        }
    }

    // ---------------------------------------------------------------------------------------------------- WCK sync
    /// Common WS handling of a command that moves data: returns false when the command must be dropped.
    fn ws_check(&mut self, p: usize, lg: usize, ws: bool, c2: i64, name: &str) {
        let _ = p;
        let aon = self.lg[lg].mr.wck_always_on();
        let synced = self.lg[lg].wck_sync && (aon || c2 <= self.lg[lg].wck_expiry);
        if ws && synced {
            self.flag(Rule::ws_dup, format!("{name} with WS=1 while WCK2CK is synced"));
        } else if !ws && !synced {
            self.flag(Rule::ws_missing, format!("{name} without WS=1 and without WCK2CK sync"));
        }
        self.lg[lg].wck_sync = true;
    }
    fn ws_extend(&mut self, lg: usize, end_c: i64) {
        let pst = self.cfg.ps_to_nck((self.lg[lg].mr.wckpst_x2() as i64) * self.cfg.tck_ps as i64 / 4);
        let e = end_c + pst;
        if e > self.lg[lg].wck_expiry {
            self.lg[lg].wck_expiry = e;
        }
    }

    fn do_cas(&mut self, p: usize, lg: usize, tm: &Tm, ws: bool, ws_off: bool, c2: i64, r2_t: u64) {
        let _ = (p, tm);
        if ws && ws_off {
            self.flag(Rule::cas_cmd, "CAS with WS=1 and WS_OFF=1".into());
            return;
        }
        if ws {
            let since = self.lg[lg].cas_off_c;
            self.chk(Rule::tCASOFF2WS, since, 4, c2, "CAS(WS_OFF) to CAS(WS)");
            if self.lg[lg].wck_sync && (self.lg[lg].mr.wck_always_on() || c2 <= self.lg[lg].wck_expiry) {
                self.flag(Rule::ws_dup, "CAS WS=1 while WCK2CK is synced".into());
            }
            self.lg[lg].wck_sync = true;
            self.lg[lg].cas_ws_c = c2;
            self.lg[lg].wck_expiry = i64::MAX / 2;
        }
        if ws_off {
            // tWCKSTOP (Table 262): WCK stays valid (toggling) until Max(2 nCK, 6 ns) after the CAS(WS_OFF)
            let tck = self.cfg.tck_ps as u64;
            self.lg[lg].wckstop_end = r2_t + self.lit("tWCKSTOP", 6_000.max(2 * tck) as i64, tck as i64) as u64;
            self.lg[lg].wckstop_flagged = false;
            self.lg[lg].wck_sync = false;
            self.lg[lg].cas_off_c = c2;
            self.lg[lg].wck_expiry = HALF;
        }
    }

    // ---------------------------------------------------------------------------------------------------- column commands
    fn bank_ready_for_col(&mut self, lg: usize, tm: &Tm, bank: u8, write: bool, c2: i64, name: &str) -> Option<u32> {
        let b = self.lg[lg].banks[bank as usize];
        if !b.open {
            self.flag(Rule::state, format!("{name} to bank {bank} which is not active"));
            return None;
        }
        let (rule, lim) = if write { (Rule::tRCDw, tm.trcdw) } else { (Rule::tRCDr, tm.trcdr) };
        self.chk(rule, b.act_c, lim, c2, name);
        Some(b.row)
    }

    #[allow(clippy::too_many_arguments)]
    fn col_spacing(&mut self, lg: usize, tm: &Tm, write: bool, long: bool, bank: u8, c2: i64, name: &str) {
        let l = &self.lg[lg];
        let (lr, lw) = (l.last_rd, l.last_wr);
        let (bn_s, bn_d, bmin, bmax) = config::bl_n(tm.band, long);
        let _ = (bn_s, bn_d, bmin, bmax);
        // same-direction spacing: BL/n of the previous command (tCCD)
        let prev = if write { lw } else { lr };
        if let Some(e) = prev {
            let (same, diff, _, _) = config::bl_n(tm.band, e.long);
            let n = if e.bank >> 2 == bank >> 2 { same } else { diff };
            self.chk(Rule::tCCD, e.c2, n, c2, name);
        }
        if write {
            if let Some(r) = lr {
                // RD to WR
                let wck2dqo = self.cfg.ps_to_nck(if self.lg[lg].mr.wck_hf() { 1600 } else { 1900 });
                let (_, _, _, rmax) = config::bl_n(tm.band, r.long);
                let _ = rmax;
                let (s, _, _, _) = config::bl_n(tm.band, r.long);
                let lim = tm.lat.rl + s + wck2dqo - tm.lat.wl;
                self.chk(Rule::tRTW, r.c2, lim, c2, "READ to WRITE");
            }
        } else if let Some(w) = lw {
            let (_, _, wmin, wmax) = config::bl_n(tm.band, w.long);
            if w.bank >> 2 == bank >> 2 {
                self.chk(Rule::tWTR_L, w.c2, tm.lat.wl + wmax + tm.twtr_l, c2, "WRITE to READ (same bank group)");
            } else {
                self.chk(Rule::tWTR_S, w.c2, tm.lat.wl + wmin + tm.twtr_s, c2, "WRITE to READ (different bank group)");
            }
        }
        // training FIFO / RDC spacing
        let (rtrrd, wrw) = (self.lg[lg].rtrrd_ref, self.lg[lg].wff_c);
        let _ = (rtrrd, wrw);
    }

    #[allow(clippy::too_many_arguments)]
    fn do_rd(&mut self, p: usize, lg: usize, tm: &Tm, long: bool, ws: bool, ap: bool, col: u8, bank: u8, c2: i64, r2_t: u64) {
        self.ws_check(p, lg, ws, c2, "RD");
        let Some(row) = self.bank_ready_for_col(lg, tm, bank, false, c2, "ACT to READ") else { return };
        self.col_spacing(lg, tm, false, long, bank, c2, "READ to READ");
        // RDC / RFF to RD
        let (rdc, rff) = (self.lg[lg].rtrrd_ref, self.lg[lg].rff_c);
        let _ = (rdc, rff);
        let (bs, bd, _, bmax) = config::bl_n(tm.band, long);
        let _ = (bs, bd);
        let nrtp = if long { tm.lat.nrtp48 } else { tm.lat.nrtp24 };
        let b = &mut self.lg[lg].banks[bank as usize];
        if c2 + nrtp > b.pre_ok || b.pre_rule == Rule::tRAS && c2 + nrtp > b.pre_ok {
            b.pre_ok = c2 + nrtp;
            b.pre_rule = Rule::nRTP;
        }
        let ev = crate::device::ColEv { c2, bank, long, write: false, meta: self.lg[lg].mr.system_meta() };
        self.lg[lg].last_rd = Some(ev);
        self.lg[lg].last_col = Some(ev);
        // data
        let wck2dqo = self.cfg.opt.wck2dqo_ps as u64;
        let t_first = r2_t + tm.lat.rl as u64 * self.cfg.tck_ps as u64 + wck2dqo;
        let ncol = if long { 2 } else { 1 };
        let mut beats = Vec::new();
        for k in 0..ncol {
            let a = self.addr(lg, bank, row, (col & !(long as u8)) + k);
            beats.extend(self.read_packet(lg, a));
        }
        self.start_read(p, t_first, beats, c2);
        let n_cyc = bmax;
        self.ws_extend(lg, c2 + tm.lat.rl + n_cyc);
        if ap {
            self.auto_precharge(lg, tm, bank, c2, nrtp, false);
        }
        self.rd_track(lg, c2);
    }

    fn rd_track(&mut self, lg: usize, c2: i64) {
        // RD / RFF / RDC to RDC / WFF reference (tRTRRD)
        self.lg[lg].rtrrd_ref = c2;
    }

    fn auto_precharge(&mut self, lg: usize, tm: &Tm, bank: u8, c2: i64, nrtp: i64, write: bool) {
        let b = &mut self.lg[lg].banks[bank as usize];
        let (start, rule) = if write { (c2 + nrtp, Rule::WRA_ACT) } else { (c2 + nrtp, Rule::RDA_ACT) };
        let by_tras = b.act_c + tm.tras;
        let close = start.max(by_tras);
        b.open = false;
        b.ready = close + tm.trppb;
        b.ready_rule = rule;
        let _ = tm;
    }

    #[allow(clippy::too_many_arguments)]
    fn do_wr(&mut self, p: usize, lg: usize, tm: &Tm, long: bool, ws: bool, ap: bool, col: u8, bank: u8, target: bool, c2: i64, r2_t: u64) {
        self.ws_check(p, lg, ws, c2, "WR");
        let Some(row) = self.bank_ready_for_col(lg, tm, bank, true, c2, "ACT to WRITE") else { return };
        self.col_spacing(lg, tm, true, long, bank, c2, "WRITE to WRITE");
        let (_, _, _, bmax) = config::bl_n(tm.band, long);
        let wrpre = c2 + tm.lat.wl + bmax + tm.lat.nwtp;
        let b = &mut self.lg[lg].banks[bank as usize];
        if wrpre > b.pre_ok {
            b.pre_ok = wrpre;
            b.pre_rule = Rule::nWTP;
        }
        let ev = crate::device::ColEv { c2, bank, long, write: true, meta: self.lg[lg].mr.system_meta() };
        self.lg[lg].last_wr = Some(ev);
        self.lg[lg].last_col = Some(ev);
        let _ = target;
        let n = if long { 48 } else { 24 };
        let t_first = r2_t + tm.lat.wl as u64 * self.cfg.tck_ps as u64;
        self.wr.push(WrBurst {
            pin: p,
            lg,
            t_first,
            beats: vec![0; n],
            unk: vec![0; n],
            next: 0,
            n,
            kind: WrKind::Array { bank, row, col: col & !(long as u8), long, ap, c2, meta_cmd: ev.meta },
            nbl: if long { 2 } else { 1 },
        });
        self.ws_extend(lg, c2 + tm.lat.wl + bmax);
        if ap {
            // WRA to ACT: WL + BL/n_max + nWTP + tRPpb
            let b = &mut self.lg[lg].banks[bank as usize];
            let close = wrpre.max(b.act_c + tm.tras);
            b.open = false;
            b.ready = close + tm.trppb;
            b.ready_rule = Rule::WRA_ACT;
        }
    }

    // ---------------------------------------------------------------------------------------------------- data packets
    fn read_packet(&mut self, lg: usize, a: Addr) -> Vec<Bits> {
        let col = self.mem.read(a);
        self.packet_beats(lg, &col)
    }

    /// The 24 output beats of one stored column under the active DBI / link / meta modes.
    pub(crate) fn packet_beats(&mut self, lg: usize, col: &Col) -> Vec<Bits> {
        let mr = &self.lg[lg].mr;
        let (rdbi, rlink, meta_on) = (mr.read_dbi(), mr.read_link(), mr.system_meta());
        let mut side = packet::Side::default();
        let mut side_unk = packet::Side::default();
        if meta_on {
            side.meta = Some(col.meta);
            side_unk.meta = Some(col.meta_unk);
        }
        let mut wire = col.data;
        let any_unk = col.unk.iter().any(|b| *b != 0);
        if rdbi && !rlink {
            let (w, i) = packet::read_dbi(&col.data);
            wire = w;
            side.tail = Some(i);
            let mut iu = 0u16;
            for k in 0..16 {
                if col.unk[2 * k] != 0 || col.unk[2 * k + 1] != 0 {
                    iu |= 1 << k;
                }
            }
            side_unk.tail = Some(iu);
        } else if rlink {
            let cb = link_ecc::check_bits(&col.data, col.meta);
            side.tail = Some(cb);
            side_unk.tail = Some(if any_unk || col.meta_unk != 0 { 0xffff } else { 0 });
        }
        let v = packet::pack(&wire, side);
        let u = packet::pack(&col.unk, side_unk);
        (0..24).map(|b| Bits { val: v[b] as u32 & !(u[b] as u32), unk: u[b] as u32 }).collect()
    }

    fn start_read(&mut self, p: usize, t_first: u64, beats: Vec<Bits>, c2: i64) {
        let _ = c2;
        let pre = self.lg[self.lg_idx_of_pin(p)].mr.rdqs_pre_static_wck() as u64 + 2;
        self.rd.push(RdBurst { pin: p, t_first, beats, next: 0, pre_ui: pre, rdqs: true, rdqs_c: true, rdqs_t_en: true });
    }
    fn lg_idx_of_pin(&self, p: usize) -> usize {
        p
    }

    pub(crate) fn finish_write(&mut self, w: WrBurst, missed: bool) {
        if missed {
            self.flag(Rule::wck_toggle, "WCK did not toggle for every beat of a write burst".into());
        }
        match w.kind {
            WrKind::Fifo => {
                if missed {
                    return;
                }
                let mut f = [0u16; 24];
                f.copy_from_slice(&w.beats[..24]);
                let l = &mut self.lg[w.lg];
                if l.fifo.len() < 8 {
                    l.fifo.push(f);
                } else {
                    let i = l.fifo_wp % 8;
                    l.fifo[i] = f;
                }
                l.fifo_wp += 1;
            }
            WrKind::Array { bank, row, col, long, .. } => {
                let ncol = if long { 2 } else { 1 };
                for k in 0..ncol {
                    let a = self.addr(w.lg, bank, row, col + k as u8);
                    if missed || (0..24).any(|b| w.unk[k * 24 + b] != 0) {
                        if !missed {
                            self.flag(Rule::x_data, "write data bits unknown at the WCK sampling edge".into());
                        }
                        self.mem.poison(a);
                        continue;
                    }
                    let mut beats = [0u16; 24];
                    beats.copy_from_slice(&w.beats[k * 24..k * 24 + 24]);
                    self.store_packet(w.lg, a, &beats);
                }
            }
        }
    }

    fn store_packet(&mut self, lg: usize, a: Addr, beats: &packet::Beats) {
        let (wire, meta_w, tail) = packet::unpack(beats);
        let mr = &self.lg[lg].mr;
        let (wdbi, ecc, edc, meta_on) = (mr.write_dbi(), mr.write_link_ecc(), mr.write_link_edc(), mr.system_meta());
        let (m93, m94) = (mr.raw(93, 0), mr.raw(94, 0));
        let mut data = wire;
        let mut meta = if meta_on { meta_w } else { 0 };
        if wdbi && !(ecc || edc) {
            if packet::wire_ones_violation(&wire) {
                self.flag(Rule::wr_dbi_ones, "more than eight ones in a two-byte group with write DBI on".into());
            }
            data = packet::write_dbi_decode(&wire, tail, m93, m94);
        } else if ecc || edc {
            let (_, fix) = link_ecc::decode(&data, meta, tail);
            use link_ecc::Fix;
            match fix {
                Fix::Clean => {}
                Fix::Check(_) if ecc => {
                    self.detected_link += 1;
                    let v = self.lg[lg].mr.raw(97, 0) | 4;
                    self.lg[lg].mr.set_raw(97, 0, v);
                }
                Fix::Data(_) | Fix::Meta(_) if ecc => {
                    link_ecc::correct(&mut data, &mut meta, fix);
                    self.detected_link += 1;
                    let v = self.lg[lg].mr.raw(97, 0) | 4;
                    self.lg[lg].mr.set_raw(97, 0, v);
                }
                _ => {
                    self.detected_link += 1;
                    let v = self.lg[lg].mr.raw(97, 0) | 2;
                    self.lg[lg].mr.set_raw(97, 0, v);
                    self.mem.poison(a);
                    return;
                }
            }
        }
        self.mem.write(a, Col { data, unk: [0; 32], meta, meta_unk: 0 });
    }

    pub(crate) fn expire_bursts(&mut self) {
        let t = self.now;
        let ui = self.ui();
        let mut gone = Vec::new();
        for (i, w) in self.wr.iter().enumerate() {
            if t > w.t_first + (w.n as u64 + 2) * ui + self.cfg.tck_ps as u64 {
                gone.push(i);
            }
        }
        for i in gone.into_iter().rev() {
            let w = self.wr.remove(i);
            self.finish_write(w, true);
        }
        let p = (0..2).collect::<Vec<_>>();
        for pin in p {
            self.advance_reads(pin, false);
        }
    }

    // ---------------------------------------------------------------------------------------------------- mode registers
    fn init5(&mut self, lg: usize, r2_t: u64) {
        if !self.lg[lg].first_mr_done {
            if let Some(f) = self.lg[lg].first_cmd_t {
                let n = self.cfg.ns_to_nck(2000.0);
                self.chk_t(Rule::tINIT5, f, n, r2_t, Some(1), "first MRW/MRR after the first command");
            }
            self.lg[lg].first_mr_done = true;
        }
    }

    fn do_mrr(&mut self, p: usize, lg: usize, tm: &Tm, ws: bool, ma: u8, c2: i64, r2_t: u64) {
        self.init5(lg, r2_t);
        self.osc_tick(lg, c2);
        if (matches!(ma, 35 | 36) && self.lg[lg].osc_lost[0]) || (matches!(ma, 38 | 39) && self.lg[lg].osc_lost[1]) {
            self.flag(Rule::osc_lost, format!("MRR of MR{ma}: the oscillator count was lost by a power-down entry"));
        }
        self.ws_check(p, lg, ws, c2, "MRR");
        let val = if mr::readable(ma & 127) && ma < 128 { self.lg[lg].mr.op(ma) } else { 0 };
        if ma >= 128 || !mr::readable(ma) {
            self.flag(Rule::mr_reserved, format!("MRR of MR{ma}: register is write-only or reserved"));
        }
        self.lg[lg].mrr_c = c2;
        let t_first = r2_t + tm.lat.rl as u64 * self.cfg.tck_ps as u64 + self.cfg.opt.wck2dqo_ps as u64;
        let mut beats = Vec::new();
        for ui in 0..24 {
            let mut v = 0u32;
            if ui < 12 {
                v = val as u32;
            }
            beats.push(Bits::known(v));
        }
        self.start_read(p, t_first, beats, c2);
        let (_, _, _, bmax) = config::bl_n(tm.band, false);
        self.ws_extend(lg, c2 + tm.lat.rl + bmax);
        self.lg[lg].rtrrd_ref = c2;
        // MRR is a read for the purposes of WR / PDE spacing
        let ev = crate::device::ColEv { c2, bank: 0, long: false, write: false, meta: false };
        self.lg[lg].last_rd = Some(ev);
    }

    fn do_mrw(&mut self, lg: usize, ma: u8, bc: bool, op: u8, c2: i64) {
        self.lg[lg].mrw_done_c = c2;
        self.lg[lg].mrw_was_mrw = true;
        let targets: Vec<usize> = if bc { vec![0, 1] } else { vec![lg] };
        if ma >= 128 || !mr::writable(ma) {
            self.flag(Rule::mr_reserved, format!("MRW to MR{ma}: read-only or reserved register"));
            return;
        }
        for t in targets {
            self.write_mr(t, ma, op, c2);
        }
    }

    fn write_mr(&mut self, lg: usize, ma: u8, op: u8, c2: i64) {
        let sp = self.lg[lg].mr.fsp_wr();
        // VREF step time (JESD209-6 Tables 338-340, "VREF Step Time Long / Short", Min 250 / 200 ns + 0.5 tCK; Long for a change of two or more codes, Short for a single one):
        // a write of VREF(CA) / VREF(DQ) / VREF(CS) must follow the previous write of the same register by that time (defined here as the reading of the step time for MRW updates)
        if matches!(ma, 12 | 14 | 15) {
            let i = [12, 14, 15].iter().position(|&x| x == ma).unwrap();
            let (rule, old) = ([Rule::tVREFCA, Rule::tVREFDQ, Rule::tVREFCS][i], self.lg[lg].mr.raw(ma, sp) & 0x7f);
            if let Some((since, long)) = self.lg[lg].vref_last[i] {
                let tck = self.cfg.tck_ps as i64;
                let need = self.cfg.ps_to_nck(if long { 250_000 } else { 200_000 } + tck / 2);
                self.chk(rule, since, need, c2, "VREF write to the next write of the same VREF register");
            }
            let new = op & 0x7f;
            self.lg[lg].vref_last[i] = Some((c2, (old as i32 - new as i32).abs() >= 2));
        }
        let old13 = self.lg[lg].mr.raw(13, 0);
        match ma {
            13 => {
                self.lg[lg].mr.set_raw(13, 0, op);
                let (o_op, n_op) = ((old13 >> 6) & 3, (op >> 6) & 3);
                if o_op != n_op {
                    let short = self.lg[lg].mr.raw(1, o_op as usize) & 0x1f == self.lg[lg].mr.raw(1, n_op as usize) & 0x1f;
                    let ns = if short { 200.0 } else { 250.0 };
                    let t = self.cfg.ns_to_nck(ns);
                    self.lg[lg].fsp_busy_until = c2 + t;
                    let pin = self.pin_of(lg);
                    self.fe[pin].synced = false;
                    self.lg[lg].wck_sync = false;
                }
                if (old13 ^ op) & 8 != 0 {
                    let ns = if op & 8 != 0 { 150.0 } else { 100.0 };
                    self.lg[lg].vrcg_until = c2 + self.cfg.ns_to_nck(ns);
                }
            }
            1 => {
                let band = (op & 0x1f) as usize;
                self.lg[lg].mr.set_raw(1, sp, op);
                if band < 17 {
                    let bnd = crate::generated::BANDS[band];
                    if !bnd.specified {
                        self.flag(Rule::mr_tbd_band, format!("MR1 band {band} is not specified (TBD)"));
                    } else if config::band_of_tck(self.cfg.tck_ps) != Some(band) && self.lg[lg].mr.fsp_op() == sp {
                        self.flag(Rule::mr_band, format!("MR1 band {band} does not contain the running CK ({} ps)", self.cfg.tck_ps));
                    }
                } else {
                    self.flag(Rule::mr_reserved, format!("MR1 band {band} is reserved"));
                }
            }
            16 => {
                let old16 = self.lg[lg].mr.raw(16, 0);
                self.lg[lg].mr.set_raw(16, 0, op);
                self.train_mr16(lg, op, old16);
                let en = (op >> 4) & 3;
                let cst = op & 0x40 != 0;
                self.lg[lg].cbt = en != 0 && !cst;
                self.lg[lg].cst = en != 0 && cst;
            }
            4 | 85 | 97 => {}
            _ => self.lg[lg].mr.set_raw(ma, sp, op),
        }
        if matches!(ma, 3 | 23) {
            let m = &self.lg[lg].mr;
            if (m.read_dbi() && m.read_link()) || (m.write_dbi() && (m.write_link_ecc() || m.write_link_edc())) {
                self.flag(Rule::mr_combination, "DBI combined with link ECC/EDC (prohibited)".into());
            }
        }
        if ma == 85 {
            let v = self.lg[lg].mr.raw(85, 0);
            // counter initialisation request (OP[2]): flags are device-owned
            self.lg[lg].mr.set_raw(85, 0, (v & 0xfa) | (op & 5));
            if op & 4 != 0 {
                self.lg[lg].prac.clear();
            }
        }
        if ma == 86 {
            let v = self.lg[lg].mr.raw(86, 0);
            self.lg[lg].mr.set_raw(86, 0, (v & 0x10) | (op & 0x6f));
        }
        if ma == 97 {
            let v = self.lg[lg].mr.raw(97, 0) & !op;
            self.lg[lg].mr.set_raw(97, 0, v);
        }
        if ma == 4 {
            // read only: handled above
        }
    }

    // ---------------------------------------------------------------------------------------------------- MPC / training
    /// The interval timer (MR37 / MR40) stops a running oscillator by itself: the count is the number of clocks (16 x n for OP[5:0], 2048 / 4096 / 8192 for OP[7:6] = 01 / 10 / 11).
    pub(crate) fn osc_tick(&mut self, lg: usize, c2: i64) {
        for i in 0..2 {
            let Some(start) = self.lg[lg].osc_run[i] else { continue };
            let (mr_t, mr_hi) = if i == 0 { (37u8, 35u8) } else { (40, 38) };
            let sp = self.lg[lg].mr.fsp_op();
            let t = self.lg[lg].mr.raw(mr_t, sp);
            let n: i64 = match t >> 6 {
                0 => (t & 0x3f) as i64 * 16,
                1 => 2048,
                2 => 4096,
                _ => 8192,
            };
            if n > 0 && c2 - start >= n {
                self.lg[lg].osc_run[i] = None;
                let n = n.clamp(0, 65535) as u16;
                self.lg[lg].mr.set_raw(mr_hi, 0, n as u8);
                self.lg[lg].mr.set_raw(mr_hi + 1, 0, (n >> 8) as u8);
            }
        }
    }

    fn do_mpc(&mut self, p: usize, lg: usize, tm: &Tm, op: u8, c2: i64, r2_t: u64) {
        let _ = tm;
        match op {
            0x90 => {
                let busy = !self.wr.is_empty() || !self.rd.is_empty() || self.lg[lg].last_col.is_some_and(|e| c2 - e.c2 < 40);
                if busy {
                    self.flag(Rule::mpc_cksync, "MPC CK sync off while read/write data is in flight".into());
                }
                self.fe[p].synced = false;
                self.lg[lg].wck_sync = false;
                self.lg[lg].cksoff_c = c2;
            }
            0x86 => {
                self.lg[lg].zq_latch_c = c2;
                self.lg[lg].zqlat_until = c2 + self.cfg.max_ns_nck(30.0, 4);
            }
            0x81..=0x84 => {
                let i = ((op - 0x81) / 2) as usize;
                self.osc_tick(lg, c2);
                self.lg[lg].osc_mpc_c = c2;
                let (mr_t, mr_hi) = if i == 0 { (37u8, 35u8) } else { (40, 38) };
                let nm = if i == 0 { "WCK2DQI" } else { "WCK2DQO" };
                if (op - 0x81).is_multiple_of(2) {
                    if self.lg[lg].osc_run.iter().any(|r| r.is_some()) {
                        self.flag(Rule::osc_state, format!("MPC start {nm} while an oscillator runs (WCK2DQI and WCK2DQO cannot run simultaneously)"));
                    }
                    self.lg[lg].osc_run[i] = Some(c2);
                    self.lg[lg].osc_c[i] = c2;
                    self.lg[lg].osc_lost[i] = false;
                } else {
                    let sp = self.lg[lg].mr.fsp_op();
                    let timer = self.lg[lg].mr.raw(mr_t, sp);
                    if self.lg[lg].osc_run[i].is_none() {
                        self.flag(Rule::osc_state, format!("MPC stop {nm} without a running oscillator"));
                    } else if timer != 0 {
                        self.flag(Rule::osc_state, format!("MPC stop {nm} with a non-zero interval timer MR{mr_t} = {timer:#04x}"));
                    }
                    let n = (c2 - self.lg[lg].osc_c[i]).clamp(0, 65535) as u16;
                    self.lg[lg].osc_run[i] = None;
                    self.lg[lg].mr.set_raw(mr_hi, 0, n as u8);
                    self.lg[lg].mr.set_raw(mr_hi + 1, 0, (n >> 8) as u8);
                }
            }
            _ => self.flag(Rule::cmd_illegal, format!("MPC with reserved OP[7:0] = {op:#04x}")),
        }
        let _ = r2_t;
    }

    pub(crate) fn dyn_nt_odt(&self, lg: usize) -> bool {
        let sp = self.lg[lg].mr.fsp_op();
        (self.lg[lg].mr.raw(20, sp) >> 3) & 7 != 0
    }

    fn do_wff(&mut self, p: usize, lg: usize, tm: &Tm, ws: bool, target: bool, c2: i64, r2_t: u64) {
        self.ws_check(p, lg, ws, c2, "WFF");
        let _ = target;
        let l = &self.lg[lg];
        let (rt, _) = (l.rtrrd_ref, 0);
        let (_, _, _, bmax) = config::bl_n(tm.band, false);
        let t = tm.lat.rl + bmax + self.cfg.max_ns_nck(7.5, 6);
        self.chk(Rule::tRTRRD, rt, t, c2, "RD/RFF/RDC to WFF");
        self.lg[lg].wff_c = c2;
        if self.tr[p].lvl {
            // WCK2CK leveling: no data burst, only the internal WLV pulse and the first WCK toggle
            self.train_wff(p, tm.lat.wl, r2_t, c2);
            return;
        }
        self.lg[lg].in_fifo_seq = true;
        let t_first = r2_t + tm.lat.wl as u64 * self.cfg.tck_ps as u64;
        self.wr.push(WrBurst { pin: p, lg, t_first, beats: vec![0; 24], unk: vec![0; 24], next: 0, n: 24, kind: WrKind::Fifo, nbl: 1 });
        self.ws_extend(lg, c2 + tm.lat.wl + bmax);
    }

    fn do_rff(&mut self, p: usize, lg: usize, tm: &Tm, ws: bool, c2: i64, r2_t: u64) {
        self.ws_check(p, lg, ws, c2, "RFF");
        let (_, _, _, bmax) = config::bl_n(tm.band, false);
        let wff = self.lg[lg].wff_c;
        let t = tm.lat.wl + bmax + self.cfg.max_ns_nck(7.5, 6);
        self.chk(Rule::tWRWTR, wff, t, c2, "WFF to RFF");
        self.lg[lg].in_fifo_seq = false;
        let l = &mut self.lg[lg];
        let n = l.fifo.len().max(1);
        let beats: Vec<Bits> = if l.fifo.is_empty() { vec![Bits::x(12); 24] } else { l.fifo[l.fifo_rp % n].iter().map(|b| Bits::known(*b as u32)).collect() };
        l.fifo_rp += 1;
        l.rff_c = c2;
        l.rtrrd_ref = c2;
        let t_first = r2_t + tm.lat.rl as u64 * self.cfg.tck_ps as u64;
        self.start_read(p, t_first, beats, c2);
        self.ws_extend(lg, c2 + tm.lat.rl + bmax);
    }

    fn do_rdc(&mut self, p: usize, lg: usize, tm: &Tm, ws: bool, c2: i64, r2_t: u64) {
        self.ws_check(p, lg, ws, c2, "RDC");
        let (_, _, _, bmax) = config::bl_n(tm.band, false);
        let rt = self.lg[lg].rtrrd_ref;
        let t = tm.lat.rl + bmax + self.cfg.max_ns_nck(7.5, 6);
        self.chk(Rule::tRTRRD, rt, t, c2, "RD/RFF/RDC to RDC");
        self.lg[lg].rtrrd_ref = c2;
        let mr = &self.lg[lg].mr;
        let pat = [mr.raw(32, 0), mr.raw(33, 0), mr.raw(34, 0)];
        let mask = (mr.raw(30, 0) as u16 & 0xf) << 8 | mr.raw(31, 0) as u16;
        let fix0 = mr.raw(16, 0) & 8 != 0;
        let beats: Vec<Bits> = (0..24)
            .map(|b| {
                let bit = (pat[b / 8] >> (b % 8)) & 1;
                let mut v = 0u32;
                for dq in 0..12 {
                    let m = (mask >> dq) & 1;
                    let o = if fix0 { bit & (1 - m as u8) } else { bit ^ m as u8 };
                    v |= (o as u32) << dq;
                }
                Bits::known(v)
            })
            .collect();
        let t_first = r2_t + tm.lat.rl as u64 * self.cfg.tck_ps as u64;
        self.start_read(p, t_first, beats, c2);
        self.ws_extend(lg, c2 + tm.lat.rl + bmax);
    }

    // ---------------------------------------------------------------------------------------------------- PRAC / RFM
    fn prac_act(&mut self, lg: usize, bank: u8, row: u32, t: u64) {
        let thr = self.cfg.opt.prac_threshold;
        let l = &mut self.lg[lg];
        let n = l.prac.entry((bank, row)).or_insert(0);
        *n += 1;
        l.abo.acts_since += 1;
        if *n >= thr && !l.abo.pending && !l.abo.recovery {
            l.abo.pending = true;
            l.abo.active = true;
            l.abo.rfm_seen = 0;
            l.abo.alert_until_t = t + self.cfg.opt.abo_pw_ns as u64 * 1000;
            l.abo.act_deadline_t = t + 180_000;
            let v = l.mr.raw(85, 0) | 0x20;
            l.mr.set_raw(85, 0, v);
            let v = l.mr.raw(97, 0) | 1;
            l.mr.set_raw(97, 0, v);
        }
    }

    fn prac_rfm(&mut self, lg: usize, t: u64) {
        let need = match self.lg[lg].mr.raw(86, 0) & 3 {
            0 => 1,
            1 => 2,
            _ => 4,
        };
        let l = &mut self.lg[lg];
        if !l.abo.pending && !l.abo.recovery {
            return;
        }
        l.abo.pending = false;
        l.abo.recovery = true;
        l.abo.rfm_seen += 1;
        if l.abo.rfm_seen >= need {
            l.abo.rfm_seen = 0;
            l.abo.recovery = false;
            l.abo.active = false;
            l.prac.clear();
            let v = l.mr.raw(85, 0) & !0x20;
            l.mr.set_raw(85, 0, v);
            let _ = t;
        }
    }
}
