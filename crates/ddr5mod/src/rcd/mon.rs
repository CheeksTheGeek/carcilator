// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `RcdMon`: an independent monitor of the RCD's outputs against the spec (the `O*` rules).
//!
//! It watches the host pins, the RCD's zero-delay outputs ("core": they change exactly on the launching DCK edge) and the delayed outputs
//! the shell produced (`<= #(dly)`). From the pins alone it rebuilds what the outputs must be (its own control-word mirror, command
//! decoder and slot table) and compares the core outputs after each launching edge has settled; the delayed outputs are compared with
//! the core changes for the tPDM window in picoseconds. A mismatch is attributed to the rule of the feature it concerns (see the
//! attribution comments), so each device defect of `RcdFault` is caught by exactly one rule.

use super::cw::{self, cmd};
use super::generation;
use super::model::{ChIn, RcdCfg, RcdIn, RcdOut};
use super::rules::RcdRule;
use crate::rule::Finding;
use ddr5::Bits;
use ddr5::command::{First, Second, decode_first, enc_nop};
use std::collections::{BTreeMap, VecDeque};

pub type Fnd = Finding<RcdRule>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ctx {
    Normal,
    CwSecond,
    Mr63Second,
    Mr63Log,
    ParFirst,
    ErrBlocked,
    ParSecond,
    /// an input bit of the frame was unknown: the frame value is not judged
    Unk,
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    frame: Option<u16>,
    ctx: Ctx,
    /// index inside the hold (0 first slot, 1 the 2N repeat)
    idx: i64,
    cs: u8,
    cs_ctx: Ctx,
    /// the frame / CS were scheduled with this latency adder
    adder: i64,
}

#[derive(Default)]
struct OCh {
    rw: Vec<u8>,
    pages: BTreeMap<(u8, u8), u8>,
    cap: Option<(u8, Bits, Bits, i64)>,
    pending: Option<(u8, First, i64, bool, bool)>,
    slots: BTreeMap<i64, Slot>,
    err_state: bool,
    par_status: bool,
    multi: bool,
    qrst: bool,
    qcs_rel: bool,
    sr: bool,
    sr_arm: bool,
    cs_run: [Option<i64>; 2],
    sre_t: Option<i64>,
    dcs_s: Vec<bool>,
    dcs_exp: Option<bool>,
    dca_exp: Option<bool>,
    alert_exp_at: Option<i64>,
    alert_t_assert: Option<i64>,
    alert_t_assert_ps: Option<i64>,
    alert_static: bool,
    clear_seen_cyc: Option<i64>,
    after_frame_cyc: i64,
    log: [u8; 5],
    log_next: bool,
    qtm_tog: bool,
    exp_alert_low: bool,
    last_frame_cs: u8,
    prev_active: bool,
}

pub struct RcdMon {
    cfg: RcdCfg,
    ch: [OCh; 2],
    findings: Vec<Fnd>,
    cyc: i64,
    last_t: i64,
    snap_edge: Option<(i64, bool)>,
    last_out: Option<RcdOut>,
    last_dck: Option<bool>,
    in_reset: bool,
    // tPDM tracking: per signal group
    core_prev: Vec<u64>,
    del_prev: Vec<u64>,
    pending: Vec<VecDeque<i64>>,
    n_checks: u64,
    alert_obs_prev: bool,
    alert_obs_t: i64,
    seen_cmds: u64,
    last_obs: Option<(RcdIn, RcdOut, RcdOut)>,
}

fn k(b: Bits) -> u64 {
    u64::from(b.val) | (u64::from(b.unk) << 32)
}

const ONES: u32 = 0x3fff;

/// XOR of DCA[6:0] and DPAR (the DCA training result, Table 19).
fn xr(dca: Bits, dpar: Bits) -> bool {
    ((dca.val & 0x7f).count_ones() % 2 == 1) != (dpar.val & 1 == 1)
}

impl RcdMon {
    pub fn new(cfg: RcdCfg) -> RcdMon {
        let mk = || OCh { rw: vec![0; 128], ..Default::default() };
        let groups = 2 * (2 + 2) + 2 + 1;
        RcdMon {
            cfg,
            ch: [mk(), mk()],
            findings: Vec::new(),
            cyc: 0,
            last_t: -1,
            snap_edge: None,
            last_out: None,
            last_dck: None,
            in_reset: true,
            core_prev: vec![u64::MAX; groups],
            del_prev: vec![u64::MAX; groups],
            pending: vec![VecDeque::new(); groups],
            n_checks: 0,
            alert_obs_prev: false,
            alert_obs_t: 0,
            seen_cmds: 0,
            last_obs: None,
        }
    }
    pub fn take_findings(&mut self) -> Vec<Fnd> {
        std::mem::take(&mut self.findings)
    }
    pub fn findings(&self) -> &[Fnd] {
        &self.findings
    }
    /// Number of slot comparisons done (a run with zero comparisons proves nothing).
    pub fn checks(&self) -> u64 {
        self.n_checks
    }
    pub fn commands(&self) -> u64 {
        self.seen_cmds
    }

    fn v(&mut self, rule: RcdRule, t: i64, msg: String) {
        self.findings.push(Fnd { rule, t_ps: t, msg });
    }

    fn rw(&self, c: usize, rw: u8) -> u8 {
        let c = if cw::is_global(rw) { 0 } else { c };
        if rw >= 0x60 {
            let pg = self.ch[c].rw[0x5f];
            *self.ch[c].pages.get(&(pg, rw)).unwrap_or(&0)
        } else {
            self.ch[c].rw[rw as usize]
        }
    }
    fn ddr(&self) -> bool {
        self.rw(0, 0) & 1 == 1
    }

    /// Settle the previous time step (compare what its edge launched) when `t` is later; `observe` does this itself, a testbench that
    /// applies a sideband write at `t` calls it first so the write cannot reach the comparison of an earlier edge.
    pub fn flush(&mut self, t: i64) {
        if t > self.last_t {
            if let (Some((te, _)), Some(out)) = (self.snap_edge.take(), self.last_out) {
                self.settle(te, &out);
            }
            self.last_t = t;
        }
    }

    /// One evaluation of the testbench: pins, core outputs, delayed outputs.
    pub fn observe(&mut self, t: i64, p: &RcdIn, core: &RcdOut, delayed: &RcdOut) {
        if self.last_obs == Some((*p, *core, *delayed)) {
            return;
        }
        self.last_obs = Some((*p, *core, *delayed));
        // 1. settle: the previous time step is over, compare what its edge launched
        self.flush(t);
        self.track_delay(t, core, delayed);
        self.last_out = Some(*core);
        // 2. reset
        let rst = p.drst_n.level() != Some(true);
        if rst {
            if !self.in_reset {
                self.in_reset = true;
                for c in 0..2 {
                    let rw0 = self.ch[c].rw[0] & 3;
                    self.ch[c] = OCh { rw: vec![0; 128], ..Default::default() };
                    self.ch[c].rw[0] = rw0;
                }
                self.cyc = 0;
            }
            self.check_reset(t, core);
            self.last_dck = p.dck.level();
            return;
        }
        if self.in_reset {
            self.in_reset = false;
            self.last_dck = p.dck.level();
            self.snap_edge = Some((t, false));
            return;
        }
        let lvl = p.dck.level();
        if let (Some(prev), Some(now)) = (self.last_dck, lvl)
            && prev != now
        {
            if now {
                self.cyc += 1;
                for c in 0..2 {
                    self.rise(t, c, &p.ch[c], p.derror_in_n);
                }
                self.snap_edge = Some((t, true));
            } else {
                for c in 0..2 {
                    self.fall(t, c, &p.ch[c]);
                }
                self.snap_edge = Some((t, false));
            }
        }
        if lvl.is_some() {
            self.last_dck = lvl;
        }
    }

    /// A control word written through the sideband bus (the monitor mirrors it like an in-band write).
    pub fn sb_write(&mut self, t: i64, c: usize, rw: u8, data: u8) {
        self.cw_write(t, c, rw & 0x7f, data, 0);
    }

    pub fn finish(&mut self, t: i64) {
        if let Some(out) = self.last_out {
            let _ = out;
        }
        let max = self.cfg.rev.tpdm_ps().1;
        for g in 0..self.pending.len() {
            if let Some(&f) = self.pending[g].front()
                && t - f > max
            {
                self.v(RcdRule::O11, t, format!("group {g}: core change at {f} ps never reached the delayed output"));
                self.pending[g].clear();
            }
        }
    }

    // ------------------------------------------------------------------ tPDM (O11)
    fn track_delay(&mut self, t: i64, core: &RcdOut, del: &RcdOut) {
        let (min, max) = self.cfg.rev.tpdm_ps();
        let mut cv = [0u64; 11];
        let mut dv = [0u64; 11];
        let mut n = 0usize;
        for c in 0..2 {
            for q in 0..2 {
                cv[n] = k(core.ch[c].qca[q]);
                dv[n] = k(del.ch[c].qca[q]);
                n += 1;
            }
            for q in 0..2 {
                cv[n] = k(core.ch[c].qcs[q]);
                dv[n] = k(del.ch[c].qcs[q]);
                n += 1;
            }
        }
        cv[n] = u64::from(core.alert_low);
        dv[n] = u64::from(del.alert_low);
        n += 1;
        cv[n] = u64::from(core.ch[0].qrst_n) | u64::from(core.ch[1].qrst_n) << 1;
        dv[n] = u64::from(del.ch[0].qrst_n) | u64::from(del.ch[1].qrst_n) << 1;
        n += 1;
        for g in 0..n {
            if self.core_prev[g] == u64::MAX {
                self.core_prev[g] = cv[g];
                self.del_prev[g] = dv[g];
                continue;
            }
            if cv[g] != self.core_prev[g] {
                self.core_prev[g] = cv[g];
                self.pending[g].push_back(t);
            }
            if dv[g] != self.del_prev[g] {
                self.del_prev[g] = dv[g];
                match self.pending[g].pop_front() {
                    None => self.v(RcdRule::O11, t, format!("group {g}: delayed output changed with no launching edge")),
                    Some(t0) => {
                        let d = t - t0;
                        if d < min || d > max {
                            self.v(RcdRule::O11, t, format!("group {g}: tPDM {d} ps outside [{min}, {max}]"));
                        }
                    }
                }
            }
            if let Some(&f) = self.pending[g].front()
                && t - f > max
            {
                self.v(RcdRule::O11, t, format!("group {g}: delayed output {} ps late", t - f - max));
                self.pending[g].pop_front();
            }
        }
    }

    // ------------------------------------------------------------------ reset (O14)
    fn check_reset(&mut self, t: i64, core: &RcdOut) {
        for c in 0..2 {
            if core.ch[c].qrst_n || core.ch[c].qcs[0].val != 0 || core.ch[c].qcs[0].unk != 0 {
                self.v(RcdRule::O14, t, format!("channel {c}: QRST_n / QCS not LOW while DRST_n is LOW"));
            }
        }
    }

    // ------------------------------------------------------------------ input sampling
    fn rise(&mut self, t: i64, c: usize, pin: &ChIn, _derr: Bits) {
        let cyc = self.cyc;
        let cs = ((!pin.dcs_n.val) & !pin.dcs_n.unk & 3) as u8;
        let rw02 = self.rw(0, cw::RW02);
        let tm = if c == 0 { rw02 & 3 } else { (rw02 >> 2) & 3 };
        // alert expectations that fire on this edge
        if let Some(at) = self.ch[c].alert_exp_at
            && cyc >= at
        {
            self.ch[c].alert_exp_at = None;
            self.ch[c].alert_t_assert = Some(cyc);
            self.ch[c].alert_t_assert_ps = Some(t);
            self.ch[c].exp_alert_low = true;
        }
        // clock-stop self refresh (same entry / exit definition as the model: DCS_n low for tCSSR after SRE; exit on a DCS_n low after it rose)
        {
            let cssr = (24 * self.cfg.tck_ps).max(15_000);
            let ch = &mut self.ch[c];
            for r in 0..2u32 {
                let low = pin.dcs_n.get(r) == Some(false);
                if low {
                    ch.cs_run[r as usize].get_or_insert(t);
                } else {
                    ch.cs_run[r as usize] = None;
                }
            }
            if !ch.sr {
                for r in 0..2 {
                    if let Some(s) = ch.cs_run[r]
                        && ch.sre_t.is_some_and(|p| s > p)
                        && t - s >= cssr
                    {
                        ch.sr = true;
                        ch.sr_arm = false;
                    }
                }
            } else if ch.cs_run.iter().all(|r| r.is_none()) {
                ch.sr_arm = true;
            }
            if ch.sr {
                if ch.sr_arm && cs != 0 {
                    ch.sr = false;
                    ch.sr_arm = false;
                } else {
                    return;
                }
            }
        }
        if tm == 2 || tm == 3 {
            let bit = pin.dcs_n.get(u32::from(tm == 3)) != Some(false);
            let ch = &mut self.ch[c];
            ch.dcs_s.push(bit);
            if ch.dcs_s.len() == 4 {
                let s = &ch.dcs_s;
                ch.dcs_exp = Some((s[0] || !s[1]) || (s[2] || !s[3]));
                ch.dcs_s.clear();
            }
            return;
        }
        if tm == 1 {
            if cs & 1 == 1 {
                let edge = (rw02 >> 4) & 3;
                let x = xr(pin.dca, pin.dpar);
                if edge == 1 || !self.ddr() {
                    self.ch[c].dca_exp = Some(x);
                } else {
                    self.ch[c].cap = Some((if edge == 2 { 0xff } else { 0xfe }, pin.dca, pin.dpar, cyc));
                }
            }
            return;
        }
        if self.rw(0, cw::RW03) & 1 == 1 {
            return;
        }
        let ddr = self.ddr();
        let sel = (self.rw(0, cw::RW00) >> 3) & 1;
        let pass = self.rw(0, cw::RW00) & 4 != 0;
        if !ddr {
            // pair with the previous rise sample
            if let Some((cs0, u0, p0, cyc0)) = self.ch[c].cap
                && cyc0 < cyc
                && cs0 < 0xfe
            {
                self.ch[c].cap = None;
                self.frame(t, c, [(u0, p0), (pin.dca, pin.dpar)], cs0, cyc0, false);
            }
        }
        let _ = sel;
        let second = self.ch[c].pending.is_some() && cyc > self.ch[c].after_frame_cyc;
        if cs != 0 || second || pass {
            self.ch[c].cap = Some((cs, pin.dca, pin.dpar, cyc));
        }
    }

    fn fall(&mut self, t: i64, c: usize, pin: &ChIn) {
        if !self.ddr() {
            return;
        }
        if let Some((cs0, u0, p0, cyc0)) = self.ch[c].cap.take() {
            if cs0 >= 0xfe {
                let x1 = xr(pin.dca, pin.dpar);
                let x0 = xr(u0, p0);
                self.ch[c].dca_exp = Some(if cs0 == 0xff { x1 } else { x0 ^ x1 });
                return;
            }
            self.frame(t, c, [(u0, p0), (pin.dca, pin.dpar)], cs0, cyc0, true);
        }
    }

    // ------------------------------------------------------------------ expected output
    fn frame(&mut self, t: i64, c: usize, u: [(Bits, Bits); 2], cs0: u8, start: i64, ddr: bool) {
        let bits = (u[0].0.val & 0x7f) | ((u[1].0.val & 0x7f) << 7);
        // even parity over DCA[6:0] and DPAR; an unknown bit means no verdict (no error)
        let ptr_par = |x: (Bits, Bits)| x.0.unk & 0x7f != 0 || x.1.unk & 1 != 0 || (x.0.val & 0x7f).count_ones() % 2 == u32::from(x.1.val & 1 == 1);
        let perr_raw = !(ptr_par(u[0]) && ptr_par(u[1]));
        let any_unk = u.iter().any(|x| x.0.unk & 0x7f != 0);
        let launch = if ddr { start } else { start + 1 };
        let adder = i64::from(self.rw(0, cw::RW11) & 7).min(4);
        let slot = launch + adder;
        let hold = if ddr { 1 } else { 2 };
        let cs_slot = if ddr || self.rw(0, cw::RW00) & 2 != 0 { slot } else { slot + 1 };
        self.ch[c].after_frame_cyc = launch;
        let sel = (self.rw(0, cw::RW00) >> 3) & 1;
        let pass = self.rw(0, cw::RW00) & 4 != 0;
        let train = self.rw(0, cw::RW03) & 1 == 1;
        let fwd_on = self.rw(c, cw::RW01) & 2 != 0;
        let par_on = self.rw(c, cw::RW01) & 1 != 0 && !self.ch[c].err_state;
        let perr = par_on && perr_raw;
        let err_blocked = self.ch[c].err_state;
        let mut cs_eff = cs0;
        let mut frame_fwd = fwd_on && !train;
        if pass {
            for h in 0..hold {
                self.put(c, slot + h, Slot { frame: Some(bits as u16), ctx: Ctx::Normal, idx: h, cs: 0, cs_ctx: Ctx::Normal, adder });
            }
            let qcs = cs0 & (1 << sel);
            if qcs != 0 {
                self.put_cs(c, cs_slot, qcs, Ctx::Normal);
            }
            let np = cs0 & !(1 << sel);
            if np == 0 && self.ch[c].pending.is_none() {
                return;
            }
            cs_eff = np;
            frame_fwd = false;
        }
        let pend = self.ch[c].pending.take();
        match pend {
            None => {
                self.seen_cmds += 1;
                let kind = decode_first(bits as u16);
                if kind == First::Sre {
                    self.ch[c].sre_t = Some(t);
                }
                let cs_fwd = frame_fwd && !err_blocked && !perr;
                if perr {
                    self.on_parity(t, c, u, cs0, start, ddr);
                }
                if frame_fwd {
                    let ctx = if any_unk { Ctx::Unk } else if perr { Ctx::ParFirst } else { Ctx::Normal };
                    for h in 0..hold {
                        self.put(c, slot + h, Slot { frame: Some(bits as u16), ctx, idx: h, cs: 0, cs_ctx: ctx, adder });
                    }
                    if cs_eff != 0 {
                        let want = if cs_fwd { cs_eff } else { 0 };
                        let cctx = if perr { Ctx::ParFirst } else if err_blocked { Ctx::ErrBlocked } else { Ctx::Normal };
                        self.put_cs(c, cs_slot, want, cctx);
                    }
                }
                if self.ch[c].log_next {
                    self.log_next(c, u, cs0);
                }
                if kind.two_cycle() {
                    self.ch[c].pending = Some((if cs_fwd { cs_eff } else { 0 }, kind, start, perr, cs_fwd));
                }
            }
            Some((first_cs, kind, pstart, perr1, _fwd1)) => {
                let mut qcs2 = if perr { first_cs } else if err_blocked { 0 } else { cs_eff };
                if !frame_fwd {
                    qcs2 = 0;
                }
                if perr {
                    self.on_parity(t, c, u, first_cs.max(cs0), start, ddr);
                }
                let sec = Second { raw: bits as u16 };
                let mut ctx = if any_unk { Ctx::Unk } else if perr { Ctx::ParSecond } else { Ctx::Normal };
                let mut out_bits = bits as u16;
                if let First::Mrw { ma } = kind {
                    if sec.cw() && ma & 0x80 == 0 {
                        ctx = Ctx::CwSecond;
                        if !perr && !perr1 {
                            self.cw_write(t, c, ma & 0x7f, sec.mrw_op(), pstart);
                        }
                    } else if !sec.cw() && ma == 0x3f && !pass {
                        let ptr = self.rw(c, cw::RW5E) & 0x7f;
                        let d = if (0x20..=0x24).contains(&ptr) { self.ch[c].log[usize::from(ptr - 0x20)] } else if ptr == 0x28 { self.ch[0].rw[0x28] } else { self.rw(c, ptr) };
                        out_bits = (out_bits & !0xff) | u16::from(d);
                        ctx = if (0x20..=0x24).contains(&ptr) { Ctx::Mr63Log } else { Ctx::Mr63Second };
                    }
                }
                if self.ch[c].log_next {
                    self.log_next(c, u, cs0);
                }
                if frame_fwd {
                    for h in 0..hold {
                        self.put(c, slot + h, Slot { frame: Some(out_bits), ctx, idx: h, cs: 0, cs_ctx: ctx, adder });
                    }
                    self.put_cs(c, cs_slot, qcs2, if perr { Ctx::ParSecond } else { Ctx::Normal });
                }
            }
        }
    }

    fn put(&mut self, c: usize, slot: i64, s: Slot) {
        let old = self.ch[c].slots.get(&slot).copied();
        let mut n = s;
        if let Some(o) = old {
            n.cs = o.cs;
            n.cs_ctx = o.cs_ctx;
        }
        self.ch[c].slots.insert(slot, n);
    }

    fn put_cs(&mut self, c: usize, slot: i64, mask: u8, ctx: Ctx) {
        let e = self.ch[c].slots.entry(slot).or_insert(Slot { frame: None, ctx: Ctx::Normal, idx: 0, cs: 0, cs_ctx: ctx, adder: 0 });
        e.cs |= mask;
        e.cs_ctx = ctx;
        e.adder = i64::from(self.ch[c].rw[0x11] & 7).min(4);
    }

    fn on_parity(&mut self, _t: i64, c: usize, u: [(Bits, Bits); 2], cs: u8, start: i64, ddr: bool) {
        let ch = &mut self.ch[c];
        let was = ch.par_status;
        if was {
            ch.multi = true;
        }
        ch.par_status = true;
        ch.err_state = true;
        let base = if ddr { start } else { start + 1 };
        if ch.alert_exp_at.is_none() && !ch.exp_alert_low {
            ch.alert_exp_at = Some(base + 3);
        }
        if !was {
            let b = |x: Bits, p: Bits| ((x.val & 0x7f) << 1 | (p.val & 1)) as u8;
            ch.log[1] = b(u[0].0, u[0].1);
            ch.log[0] = b(u[1].0, u[1].1);
            ch.log_next = true;
            let (c1, c0) = (u8::from(cs & 2 == 0), u8::from(cs & 1 == 0));
            ch.log[4] = (ch.log[4] & !0x18) | (c1 << 4) | (c0 << 3);
        }
        ch.log[4] = (ch.log[4] & 0x1f) | (u8::from(ch.multi) << 7) | (1 << 6);
    }

    fn log_next(&mut self, c: usize, u: [(Bits, Bits); 2], cs: u8) {
        let ch = &mut self.ch[c];
        ch.log_next = false;
        let b = |x: Bits, p: Bits| ((x.val & 0x7f) << 1 | (p.val & 1)) as u8;
        ch.log[3] = b(u[0].0, u[0].1);
        ch.log[2] = b(u[1].0, u[1].1);
        let (c1, c0) = (u8::from(cs & 2 == 0), u8::from(cs & 1 == 0));
        ch.log[4] = (ch.log[4] & !0x06) | (c1 << 2) | (c0 << 1);
    }

    fn cw_write(&mut self, _t: i64, c: usize, rw: u8, data: u8, _start: i64) {
        if cw::is_read_only(rw) || (cw::is_global(rw) && c == 1) {
            return;
        }
        let g = if cw::is_global(rw) { 0 } else { c };
        if rw == cw::RW04 {
            let ch = &mut self.ch;
            match data {
                cmd::A_DRAM_RESET_CLR => ch[0].qrst = true,
                cmd::B_DRAM_RESET_CLR => ch[1].qrst = true,
                cmd::A_DRAM_RESET => {
                    ch[0].qrst = false;
                    ch[0].qcs_rel = false;
                }
                cmd::B_DRAM_RESET => {
                    ch[1].qrst = false;
                    ch[1].qcs_rel = false;
                }
                cmd::A_QCS_HIGH => ch[0].qcs_rel = true,
                cmd::B_QCS_HIGH => ch[1].qcs_rel = true,
                cmd::A_CLR_PARITY | cmd::B_CLR_PARITY => {
                    let i = usize::from(data == cmd::B_CLR_PARITY);
                    ch[i].par_status = false;
                    ch[i].multi = false;
                    ch[i].err_state = false;
                    ch[i].log[4] &= 0x1f;
                    ch[i].clear_seen_cyc = Some(self.cyc);
                    ch[i].alert_static = false;
                }
                _ => {}
            }
            return;
        }
        if rw == cw::RW29 {
            self.ch[0].rw[0x28] &= !(data & 3);
            return;
        }
        if rw >= 0x60 {
            let pg = self.ch[c].rw[0x5f];
            self.ch[c].pages.insert((pg, rw), data);
        } else {
            self.ch[g].rw[rw as usize] = data;
        }
        if rw == cw::RW02 || rw == cw::RW03 {
            for ch in &mut self.ch {
                ch.dcs_s.clear();
                ch.dcs_exp = None;
                ch.dca_exp = None;
            }
        }
    }

    // ------------------------------------------------------------------ comparison after an edge settled
    fn settle(&mut self, te: i64, out: &RcdOut) {
        let ddr = self.ddr();
        let rising = self.snap_edge_is_rise(te);
        let slot_edge = if ddr { !rising } else { rising };
        let cyc = self.cyc;
        let rw01 = self.rw(0, cw::RW01);
        // alert, on rising edges
        if rising {
            self.check_alert(te, out);
        }
        for c in 0..2 {
            let o = out.ch[c];
            if slot_edge {
                self.check_slot(te, c, cyc, &o);
            }
            // training feedback
            let rw02 = self.rw(0, cw::RW02);
            let tm = if c == 0 { rw02 & 3 } else { (rw02 >> 2) & 3 };
            let fb_low_obs = if rw01 & 0x20 != 0 { !o.qlb } else { out.alert_low };
            if rising || tm == 1 {
                if let Some(e) = self.ch[c].dcs_exp
                    && (tm == 2 || tm == 3)
                    && fb_low_obs == e
                {
                    self.v(RcdRule::O16, te, format!("channel {c}: DCS training output {} expected {}", u8::from(!fb_low_obs), u8::from(e)));
                    self.ch[c].dcs_exp = None;
                }
                if let Some(e) = self.ch[c].dca_exp
                    && tm == 1
                    && fb_low_obs == e
                {
                    self.v(RcdRule::O17, te, format!("channel {c}: DCA training output {} expected {}", u8::from(!fb_low_obs), u8::from(e)));
                    self.ch[c].dca_exp = None;
                }
            }
        }
    }

    fn snap_edge_is_rise(&self, _te: i64) -> bool {
        self.last_dck == Some(true)
    }

    /// ALERT_n (O8 timing, O9 width / static hold), judged on rising edges after they settled.
    fn check_alert(&mut self, te: i64, out: &RcdOut) {
        let obs = out.alert_low;
        let cyc = self.cyc;
        let tck = self.cfg.tck_ps;
        let rw01 = self.rw(0, cw::RW01);
        let training = self.rw(0, cw::RW02) & 0x0f != 0;
        let pulsed = rw01 & 0x40 != 0;
        if training {
            self.alert_obs_prev = obs;
            return;
        }
        let exp = self.ch[0].exp_alert_low || self.ch[1].exp_alert_low;
        let just = self.ch.iter().any(|c| c.alert_t_assert == Some(cyc));
        if exp && just && !obs && !self.alert_obs_prev {
            self.v(RcdRule::O8, te, "ALERT_n not asserted three clocks after the erroneous command".to_string());
        }
        if obs && !self.alert_obs_prev {
            self.alert_obs_t = te;
            let pending = self.ch.iter().any(|c| c.alert_exp_at.is_some());
            if !exp && !pending {
                self.v(RcdRule::O8, te, "ALERT_n asserted with no parity error to explain it".to_string());
            }
        }
        if !obs && self.alert_obs_prev {
            let w = te - self.alert_obs_t;
            let (mn, mx) = generation::alert_pulse_nck(self.cfg.rate());
            if pulsed {
                if w < mn * tck || w > mx * tck {
                    self.v(RcdRule::O9, te, format!("ALERT_n pulse {w} ps outside [{} ps, {} ps]", mn * tck, mx * tck));
                }
                let reen = rw01 & 0xC0 == 0xC0;
                for c in &mut self.ch {
                    if c.exp_alert_low && reen {
                        c.err_state = false;
                    }
                    c.exp_alert_low = false;
                }
            } else if self.ch.iter().any(|c| c.exp_alert_low && c.par_status) {
                self.v(RcdRule::O9, te, "static ALERT_n released before Clear CA Parity Error".to_string());
                for c in &mut self.ch {
                    c.exp_alert_low = false;
                }
            }
        }
        if obs && pulsed {
            let (_, mx) = generation::alert_pulse_nck(self.cfg.rate());
            if te - self.alert_obs_t > mx * tck {
                self.v(RcdRule::O9, te, "ALERT_n pulse longer than the maximum".to_string());
                self.alert_obs_t = i64::MAX / 2;
            }
        }
        if !pulsed {
            for c in &mut self.ch {
                if c.exp_alert_low && !c.par_status {
                    // cleared: ALERT_n must be released within 8 nCK of the clear (defined here)
                    if let Some(k) = c.clear_seen_cyc
                        && cyc - k >= 8
                    {
                        if obs {
                            self.findings.push(Fnd { rule: RcdRule::O9, t_ps: te, msg: "static ALERT_n still asserted after Clear CA Parity Error".to_string() });
                        }
                        c.exp_alert_low = false;
                        c.clear_seen_cyc = None;
                    }
                }
            }
        }
        self.alert_obs_prev = obs;
    }

    fn check_slot(&mut self, te: i64, c: usize, cyc: i64, o: &super::model::ChOut) {
        self.n_checks += 1;
        let inv = self.rw(0, cw::RW00) & 0x20 == 0;
        let exp = self.ch[c].slots.get(&cyc).copied();
        let sr = false;
        let _ = sr;
        if self.ch[c].sr {
            if o.qcs[0].val != 0 || o.qcs[0].unk != 0 || !o.hiz {
                self.v(RcdRule::O19, te, format!("channel {c}: clock-stop self refresh: QCS {:#x} hiz {}", o.qcs[0].val, o.hiz));
            }
            return;
        }
        // QCS training: pattern
        if self.rw(0, cw::RW03) & 1 == 1 {
            let ch = &mut self.ch[c];
            ch.qtm_tog = !ch.qtm_tog;
            let sel = (self.rw(0, cw::RW03) >> 1) & 1;
            let exp_cs: u32 = if self.ch[c].qtm_tog { 3 } else { 3 & !(1 << sel) };
            if o.qcs[0].val != exp_cs || o.qcs[0].unk != 0 || o.qca[0].val != u32::from(enc_nop()) {
                self.v(RcdRule::O18, te, format!("channel {c}: QCS training QCS={:#x} QCA={:#x}", o.qcs[0].val, o.qca[0].val));
            }
            return;
        }
        // reset-released state: QCS held LOW until released
        if !self.ch[c].qcs_rel {
            if o.qcs[0].val != 0 || o.qcs[0].unk != 0 {
                self.v(RcdRule::O14, te, format!("channel {c}: QCS not held LOW before CMD 14 / 15"));
            }
            if o.qrst_n != self.ch[c].qrst {
                self.v(RcdRule::O14, te, format!("channel {c}: QRST_n {} expected {}", o.qrst_n, self.ch[c].qrst));
            }
            return;
        }
        if o.qrst_n != self.ch[c].qrst {
            self.v(RcdRule::O14, te, format!("channel {c}: QRST_n {} expected {}", o.qrst_n, self.ch[c].qrst));
        }
        let a = o.qca[0];
        let b = o.qca[1];
        let a_idle = a.unk == 0 && a.val == ONES;
        // O4: B copy is the inverse of A while a frame is driven
        let skip_b = exp.is_none_or(|s| s.frame.is_none() || s.ctx == Ctx::Unk);
        let want_b = if a_idle || !inv || skip_b { b } else { Bits { val: !a.val & ONES, unk: a.unk } };
        if b != want_b {
            self.v(RcdRule::O4, te, format!("channel {c}: QCA B copy {:#06x} / {:#06x}, A copy {:#06x}", b.val, b.unk, a.val));
        }
        let cs_obs = (!o.qcs[0].val & 3) as u8;
        let adder = i64::from(self.rw(0, cw::RW11) & 7).min(4);
        let (ef, ects, ecs, ecctx, eidx) = match exp {
            Some(s) => (s.frame, s.ctx, s.cs, s.cs_ctx, s.idx),
            None => (None, Ctx::Normal, 0, Ctx::Normal, 0),
        };
        // frame
        match (ef, a_idle) {
            (Some(_), _) if ects == Ctx::Unk => {}
            // an all-ones frame (a NOP with every CA bit high) is indistinguishable from the idle level on QCA: the QCS tells them apart
            (Some(f), true) if u32::from(f) == ONES => {}
            (Some(f), true) => {
                let rule = if eidx == 1 && self.ch[c].prev_active {
                    RcdRule::O2 // the frame was driven in the first slot and not held in the second
                } else if ects == Ctx::CwSecond {
                    RcdRule::O12
                } else if adder > 0 {
                    RcdRule::O10
                } else if self.rw(0, cw::RW00) & 4 != 0 {
                    RcdRule::O15
                } else {
                    RcdRule::O5
                };
                self.v(rule, te, format!("channel {c}: slot {cyc} expected frame {f:#06x}, QCA idle"));
            }
            (None, false) => {
                let rule = if adder > 0 { RcdRule::O10 } else if self.rw(0, cw::RW00) & 4 != 0 { RcdRule::O15 } else { RcdRule::O3 };
                self.v(rule, te, format!("channel {c}: slot {cyc} expected idle, QCA {:#06x}", a.val));
            }
            (Some(f), false) => {
                if a.unk != 0 || a.val != u32::from(f) {
                    let rule = match ects {
                        _ if adder > 0 => RcdRule::O10,
                        Ctx::Mr63Second => RcdRule::O13,
                        Ctx::Mr63Log => RcdRule::O20,
                        _ if self.rw(0, cw::RW00) & 4 != 0 => RcdRule::O15,
                        _ if self.ddr() => RcdRule::O1,
                        _ => RcdRule::O2,
                    };
                    self.v(rule, te, format!("channel {c}: slot {cyc} frame {:#06x} expected {f:#06x}", a.val));
                }
            }
            (None, true) => {}
        }
        // QCS
        if cs_obs != ecs {
            let pass = self.rw(0, cw::RW00) & 4 != 0;
            let rule = if pass {
                RcdRule::O15
            } else if adder > 0 {
                RcdRule::O10
            } else if ecs != 0 && ecctx == Ctx::ParSecond {
                RcdRule::O7
            } else if ecs == 0 && ecctx == Ctx::ParFirst {
                RcdRule::O6
            } else if ecs == 0 && ecctx == Ctx::ErrBlocked {
                RcdRule::O21
            } else {
                RcdRule::O5
            };
            self.v(rule, te, format!("channel {c}: slot {cyc} QCS {cs_obs:#x} expected {ecs:#x}"));
        }
        self.ch[c].last_frame_cs = cs_obs;
        self.ch[c].prev_active = !a_idle;
        self.ch[c].slots.retain(|&s, _| s >= cyc - 2);
    }
}
