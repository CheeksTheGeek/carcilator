// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR4X-NVM device (docs/design/lpddr4x-nvm.md): the event-driven pin interface, reset and initialization, the clock and CKE
//! checks, command sampling, and the glue to the SPI port. Command execution is in `exec.rs`, read data / output generation in `out.rs`.

use crate::command::{self, Cycle, Fields};
use crate::config::{CheckMode, Config};
use crate::memory::{Beat, Geometry};
use crate::mr::{self, ModeRegisters};
use crate::nvm::Nvm;
use crate::pins::{Bits, OdtState, PinsIn, PinsOut};
use crate::report::Sink;
use crate::rules::{Rule, Violation};
use crate::spec::{CmdRow, Proto};
use crate::spi::Spi;
use crate::timing::{Ctx, Limit, Timings};

/// A point in time: picoseconds and the CK rising-edge index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub t: u64,
    pub c: u64,
}

/// Command classes for the "only DES until" windows.
pub(crate) const C_ACT: u32 = 1;
pub(crate) const C_RD: u32 = 2;
pub(crate) const C_MRR: u32 = 4;
pub(crate) const C_MRW: u32 = 8;
pub(crate) const C_MPC: u32 = 16;
pub(crate) const C_DQCAL: u32 = 32;
pub(crate) const C_ALL: u32 = 63;

/// A "no command of these classes until `limit` has elapsed since `since`" window.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    pub rule: Rule,
    pub since: Mark,
    pub limit: Limit,
    pub mask: u32,
    pub what: &'static str,
}

/// First cycle of a two-cycle command seen, second cycle due on the next edge.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pend {
    pub row: &'static CmdRow,
    pub c1: Cycle,
    pub t1: u64,
    pub k1: u64,
    /// The completed first command this one finishes (ACT-2, CAS-2, MRW-2, NVR-2).
    pub prior: Option<Done>,
}

/// A completed two-cycle command whose positional second command is due immediately.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Done {
    pub row: &'static CmdRow,
    pub f: Fields,
    pub t1: u64,
    pub k1: u64,
    /// MPC: the operand (RD DQ CAL) decided at completion.
    pub dqcal: bool,
}

/// An activated row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowSt {
    pub row: u32,
    pub act: Mark,
}

/// A read-type burst (array read, MRR or RD DQ calibration) on the DQ bus.
#[derive(Clone, Debug)]
pub(crate) struct Burst {
    pub first_half: u64,
    pub beats: Vec<Beat>,
    pub toggle: bool,
    pub post_halves: u64,
    pub ecco_on: bool,
    /// MRR / calibration: ECCO is driven with the data pattern only when enabled; array reads likewise.
    pub ecco_known_zero: bool,
}

/// Command bus training state (§4.14).
#[derive(Clone, Debug, Default)]
pub(crate) struct Cbt {
    pub active: bool,
    pub fall: Option<Mark>,
    /// Temporary VREFCA (range, code) set by DQ[6:0] at DQS edges, and when it was last updated.
    pub vref: Option<(u8, u8)>,
    pub vref_set: Option<Mark>,
    pub vref_class: mr::VrefClass,
    pub ca: Option<u8>,
    pub last_capture: Option<Mark>,
    pub dq_edge_t: Option<u64>,
    pub dq_last_change: u64,
    pub dqs_since: u64,
}

/// The device.
pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) tim: Timings,
    pub(crate) mr: ModeRegisters,
    pub(crate) nvm: Nvm,
    pub(crate) spi: Spi,
    pub(crate) sink: Sink,
    pub(crate) geo_cache: Option<(u32, Geometry)>,
    prev: Option<PinsIn>,
    pub(crate) t: u64,
    pub(crate) cycle: u64,
    // ---- resets and initialization
    pub(crate) powered: bool,
    devrst: Option<bool>,
    devrst_fall: u64,
    devrst_rise: Option<u64>,
    lp4rst: Option<bool>,
    lp4rst_fall: u64,
    lp4rst_rise: Option<u64>,
    pub(crate) lp4_up: bool,
    first_cke: bool,
    spr_until: u64,
    x_seen: [bool; 4],
    // ---- clock
    ck: Option<bool>,
    pub(crate) t_rise: Option<u64>,
    t_fall: Option<u64>,
    pub(crate) tck_cur: i64,
    cand: (i64, u32),
    pub(crate) stable_rises: u32,
    stable_since: Option<Mark>,
    ck_x_reported: bool,
    ck_restart: Option<Mark>,
    // ---- CKE and CS pin history
    pub(crate) cke: bool,
    cke_known: bool,
    t_cke_rise: Option<u64>,
    t_cke_fall: Option<u64>,
    rises_since_cke_rise: u64,
    rises_since_cke_fall: u64,
    cke_rise_pending: Option<u64>,
    cs: bool,
    cs_rise_t: Option<u64>,
    pub(crate) cs_rise_sampled: bool,
    cs_rise_edges: u64,
    cs_fall_t: Option<u64>,
    // ---- commands
    pub(crate) pend: Option<Pend>,
    pub(crate) expect: Option<Done>,
    pub(crate) windows: Vec<Window>,
    pub(crate) last_cmd_end: Option<Mark>,
    pub(crate) last_act1: [Option<Mark>; 8],
    pub(crate) last_act_any: Option<Mark>,
    pub(crate) last_nvr1: [Option<Mark>; 8],
    pub(crate) last_nvr_any: Option<Mark>,
    pub(crate) last_rd1: Option<Mark>,
    pub(crate) last_mpc_rd: Option<Mark>,
    pub(crate) last_mrr1: Option<Mark>,
    pub(crate) last_mrw1: Option<Mark>,
    pub(crate) last_rd_end: Option<Mark>,
    pub(crate) last_rd_post15: bool,
    pub(crate) last_zq_start: Option<Mark>,
    pub(crate) zq_started: bool,
    pub(crate) zq_busy_until: Option<u64>,
    pub(crate) pre: Option<(u32, u32, Mark)>,
    pub(crate) rows: [Option<RowSt>; 8],
    pub(crate) vref_wait: Option<(Mark, crate::mr::VrefClass)>,
    pub(crate) fsp_mark: Option<Mark>,
    pub(crate) zq_des: Option<(Mark, u32)>,
    pub(crate) bursts: Vec<Burst>,
    pub(crate) rpt_since: Option<u64>,
    pub(crate) cbt: Cbt,
    pub(crate) mrw1_ctx: Option<Fields>,
    pub(crate) temp_noted: bool,
    pub(crate) odt: OdtState,
    pub(crate) trace: bool,
    fatal: Option<Violation>,
    pub(crate) lp4_events: u64,
    pub(crate) last_bl: i64,
    pub(crate) rpt_until: Option<u64>,
    pub(crate) pending_init5: Option<Limit>,
    pub(crate) cbt_exit_class: Option<(Rule, &'static str)>,
    pub(crate) cbt_exited_at: Option<u64>,
    pub(crate) dqs0_idle_since: Option<u64>,
    period_near: bool,
}

fn lim(rule: Rule, l: Limit) -> Limit {
    crate::lim(rule, l)
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tim = Timings::resolve(&cfg);
        let mut sink = Sink::default();
        sink.trace_on = cfg.opt.trace;
        let tck = cfg.tck_ps as i64;
        Device {
            mr: ModeRegisters::new(&cfg),
            nvm: Nvm::new(&cfg),
            spi: Spi::new(&cfg),
            tim,
            sink,
            geo_cache: None,
            prev: None,
            t: 0,
            cycle: 0,
            powered: false,
            devrst: None,
            devrst_fall: 0,
            devrst_rise: None,
            lp4rst: None,
            lp4rst_fall: 0,
            lp4rst_rise: None,
            lp4_up: false,
            first_cke: true,
            spr_until: 0,
            x_seen: [false; 4],
            ck: None,
            t_rise: None,
            t_fall: None,
            tck_cur: tck,
            cand: (0, 0),
            stable_rises: 0,
            stable_since: None,
            ck_x_reported: false,
            ck_restart: None,
            cke: false,
            cke_known: false,
            t_cke_rise: None,
            t_cke_fall: Some(0),
            rises_since_cke_rise: 0,
            rises_since_cke_fall: 0,
            cke_rise_pending: None,
            cs: false,
            cs_rise_t: None,
            cs_rise_sampled: true,
            cs_rise_edges: 0,
            cs_fall_t: None,
            pend: None,
            expect: None,
            windows: Vec::new(),
            last_cmd_end: None,
            last_act1: [None; 8],
            last_act_any: None,
            last_nvr1: [None; 8],
            last_nvr_any: None,
            last_rd1: None,
            last_mpc_rd: None,
            last_mrr1: None,
            last_mrw1: None,
            last_rd_end: None,
            last_rd_post15: false,
            last_zq_start: None,
            zq_started: false,
            zq_busy_until: None,
            pre: None,
            rows: [None; 8],
            vref_wait: None,
            fsp_mark: None,
            zq_des: None,
            bursts: Vec::new(),
            rpt_since: None,
            cbt: Cbt::default(),
            mrw1_ctx: None,
            temp_noted: false,
            odt: OdtState::default(),
            trace: false,
            fatal: None,
            lp4_events: 0,
            last_bl: 16,
            rpt_until: None,
            pending_init5: None,
            cbt_exit_class: None,
            cbt_exited_at: None,
            dqs0_idle_since: None,
            period_near: true,
            cfg,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        &self.tim
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn array(&self) -> &crate::memory::Array {
        &self.nvm.array
    }
    pub fn array_mut(&mut self) -> &mut crate::memory::Array {
        &mut self.nvm.array
    }
    pub fn nvm(&self) -> &Nvm {
        &self.nvm
    }
    /// Case temperature of the part (degrees C) reported by the next temperature sensing operation.
    pub fn set_temperature_c(&mut self, c: i32) {
        self.nvm.temp_c = c;
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.sink.v)
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sink.trace)
    }
    pub fn enable_trace(&mut self) {
        self.sink.trace_on = true;
    }
    /// In strict mode: the first violation reported.
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn violation_total(&self) -> u64 {
        self.sink.total
    }
    pub fn cycle(&self) -> u64 {
        self.cycle
    }
    pub fn tck_ps(&self) -> i64 {
        self.tck_cur
    }
    pub fn lp4_ready(&self) -> bool {
        self.lp4_up && self.cke
    }

    // ---------------------------------------------------------------------------------------------------------------- helpers
    pub(crate) fn mark(&self) -> Mark {
        Mark { t: self.t, c: self.cycle }
    }

    pub(crate) fn report(&mut self, rule: Rule, cmd: Option<&'static str>, bank: Option<u32>, detail: String) {
        self.sink.report(rule, cmd, bank, detail);
        if self.cfg.opt.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = self.sink.v.last().cloned();
        }
    }

    pub(crate) fn ctx(&self, bl: i64) -> Ctx {
        Ctx { rl: self.mr.rl() as i64, bl, tck_ps: self.tck_cur, rpst15: self.mr.rpst15() }
    }

    /// Check that `limit` of `rule` has elapsed since `since` (ps measured to `t`, clocks to the edge index `k`).
    pub(crate) fn need(&mut self, rule: Rule, since: Option<Mark>, limit: Limit, t: u64, k: u64, cmd: Option<&'static str>, bank: Option<u32>, what: &str) {
        let Some(s) = since else { return };
        let l = lim(rule, limit);
        let (ep, ek) = (t as i64 - s.t as i64, k as i64 - s.c as i64);
        if !l.met(ep, ek) {
            self.report(rule, cmd, bank, format!("{what}: {ep} ps / {ek} nCK < {} ps / {} nCK", l.ps, l.nck));
        }
    }

    pub(crate) fn geometry(&mut self, bl: u32) -> Geometry {
        if let Some((b, g)) = self.geo_cache
            && b == bl
        {
            return g;
        }
        let g = Geometry::new(&self.cfg, bl);
        self.geo_cache = Some((bl, g));
        g
    }

    pub(crate) fn set_tck(&mut self, tck: i64) {
        self.tck_cur = tck;
        self.cfg.tck_ps = tck as u32;
        self.tim = Timings::resolve(&self.cfg);
    }

    /// Replace a window of the same rule.
    pub(crate) fn add_window(&mut self, w: Window) {
        self.windows.retain(|x| x.rule != w.rule);
        self.windows.push(w);
    }

    /// Check the windows against a command of `class` whose first edge is (`t1`, `k1`).
    pub(crate) fn check_windows(&mut self, class: u32, name: &'static str, t1: u64, k1: u64) {
        let ws = std::mem::take(&mut self.windows);
        let mut keep = Vec::with_capacity(ws.len());
        for w in ws {
            let l = lim(w.rule, w.limit);
            let met = l.met(t1 as i64 - w.since.t as i64, k1 as i64 - w.since.c as i64);
            if w.mask & class != 0 && !met {
                let (ep, ek) = (t1 as i64 - w.since.t as i64, k1 as i64 - w.since.c as i64);
                self.report(w.rule, Some(name), None, format!("{}: {name} {ep} ps / {ek} nCK after it, < {} ps / {} nCK", w.what, l.ps, l.nck));
            } else if !met {
                keep.push(w);
            }
        }
        self.windows = keep;
    }

    // ---------------------------------------------------------------------------------------------------------------- eval
    /// Evaluate the pins at time `t` (ps, non-decreasing). Returns the outputs (valid until the next call).
    pub fn eval(&mut self, t: u64, p: &PinsIn) -> PinsOut {
        self.t = t;
        self.sink.t = t;
        self.sink.cycle = self.cycle;
        if self.nvm.tick(t) {
            self.mr.temp_code = mr::temp_code(self.nvm.temp_c);
        }
        self.eval_resets(t, p);
        // SPI port
        {
            let (spi, nvm, tim, sink) = (&mut self.spi, &mut self.nvm, &self.tim, &mut self.sink);
            spi.eval(t, p, nvm, tim, sink);
        }
        self.track_cs(t, p);
        if self.lp4_up {
            self.eval_lp4(t, p);
        } else {
            self.track_clock_only(t, p);
        }
        self.mirror_fatal();
        self.prev = Some(*p);
        self.outputs(t)
    }

    fn mirror_fatal(&mut self) {
        if self.cfg.opt.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = self.sink.v.first().cloned();
        }
    }

    fn lvl(&mut self, which: usize, b: Bits, name: &str) -> Option<bool> {
        match b.level() {
            Some(v) => {
                self.x_seen[which] = true;
                Some(v)
            }
            None => {
                if self.x_seen[which] {
                    self.x_seen[which] = false;
                    let rule = if which < 2 { Rule::X_reset } else { Rule::X_cke };
                    self.sink.report(rule, None, None, format!("{name} is unknown"));
                }
                None
            }
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- resets
    fn eval_resets(&mut self, t: u64, p: &PinsIn) {
        let dev = self.lvl(0, p.devrst_n, "DEVRST_n");
        let lp4 = self.lvl(1, p.lp4rst_n, "LP4RST_n");
        if let Some(d) = dev {
            match (self.devrst, d) {
                (Some(true), false) => self.devrst_asserted(t),
                (None, false) => {
                    self.devrst_fall = 0;
                    self.devrst_asserted(t);
                }
                (Some(false), true) | (None, true) => self.devrst_released(t),
                _ => {}
            }
            self.devrst = Some(d);
        }
        if let Some(l) = lp4 {
            match (self.lp4rst, l) {
                (Some(true), false) => self.lp4rst_asserted(t),
                (None, false) => {
                    self.lp4rst_fall = 0;
                    self.lp4_up = false;
                }
                (Some(false), true) | (None, true) => self.lp4rst_released(t),
                _ => {}
            }
            self.lp4rst = Some(l);
        }
        self.lp4_up = self.devrst == Some(true) && self.lp4rst == Some(true) && self.lp4rst_rise.is_some() && t >= self.lp4rst_rise.unwrap_or(0);
    }

    fn devrst_asserted(&mut self, t: u64) {
        self.devrst_fall = t;
        self.devrst_rise = None;
        self.mr.reset_all();
        self.nvm.reset();
        self.spi.reset();
        self.reset_lp4_state();
        self.lp4_up = false;
        self.first_cke = true;
        self.sink.trace(|| "DEVRST_n low: device reset".into());
    }

    fn devrst_released(&mut self, t: u64) {
        let low = t.saturating_sub(self.devrst_fall) as i64;
        let (rule, name) = if self.powered { (Rule::tPW_RST, "tPW_RST") } else { (Rule::tINIT1, "tINIT1") };
        let l = lim(rule, self.tim.min(name));
        if low < l.ps {
            self.report(rule, None, None, format!("DEVRST_n low for {low} ps < {name} {} ps", l.ps));
        }
        // CKE low before DEVRST_n high
        let l = lim(Rule::tCKE_DEVRST, self.tim.min("tCKE_DEVRST"));
        if self.cke || self.t_cke_fall.is_some_and(|f| ((t - f) as i64) < l.ps) {
            self.report(Rule::tCKE_DEVRST, None, None, format!("CKE was not low for tCKE_DEVRST {} ps before DEVRST_n high", l.ps));
        }
        self.devrst_rise = Some(t);
        if self.powered {
            let spr = lim(Rule::tSPR, Limit::new(self.cfg.msv.tspr_us as i64 * 1_000_000, 0));
            self.spi.set_available(t + spr.ps as u64, Rule::tSPR);
            self.spr_until = t + spr.ps as u64;
        } else {
            let l3 = lim(Rule::tINIT3, self.tim.min("tINIT3"));
            self.spi.set_available(t + l3.ps as u64, Rule::tINIT3);
            self.spr_until = 0;
        }
        self.powered = true;
    }

    fn lp4rst_asserted(&mut self, t: u64) {
        self.lp4rst_fall = t;
        self.lp4rst_rise = None;
        self.mr.reset_lp4rst();
        self.reset_lp4_state();
        self.lp4_up = false;
        self.first_cke = true;
        self.sink.trace(|| "LP4RST_n low: LPDDR4X interface reset".into());
    }

    fn lp4rst_released(&mut self, t: u64) {
        let low = t.saturating_sub(self.lp4rst_fall) as i64;
        let l = lim(Rule::tLP4RP, self.tim.min("tLP4RP"));
        if low < l.ps {
            self.report(Rule::tLP4RP, None, None, format!("LP4RST_n low for {low} ps < tLP4RP {} ps", l.ps));
        }
        let l = lim(Rule::tINIT2, self.tim.min("tINIT2"));
        if self.cke || self.t_cke_fall.is_some_and(|f| ((t - f) as i64) < l.ps) {
            self.report(Rule::tINIT2, None, None, format!("CKE was not low for tINIT2 {} ps before LP4RST_n high", l.ps));
        }
        // power-up: the LP4RST_n process starts tINIT3 after DEVRST_n high and lasts tLP4RP
        if let Some(dr) = self.devrst_rise
            && self.lp4rst_fall == 0
        {
            let need = lim(Rule::tINIT3, self.tim.min("tINIT3")).ps + self.tim.min("tLP4RP").ps;
            if ((t - dr) as i64) < need {
                self.report(Rule::tINIT3, None, None, format!("LP4RST_n high {} ps after DEVRST_n high < tINIT3 + tLP4RP = {need} ps", t - dr));
            }
        }
        self.lp4rst_rise = Some(t);
        self.first_cke = true;
    }

    /// Everything of the LPDDR4X interface that a reset clears.
    fn reset_lp4_state(&mut self) {
        self.pend = None;
        self.expect = None;
        self.windows.clear();
        self.rows = [None; 8];
        self.pre = None;
        self.bursts.clear();
        self.rpt_since = None;
        self.cbt = Cbt::default();
        self.mr.cbt_swap = false;
        self.zq_started = false;
        self.zq_busy_until = None;
        self.zq_des = None;
        self.vref_wait = None;
        self.fsp_mark = None;
        self.last_cmd_end = None;
        self.last_act1 = [None; 8];
        self.last_act_any = None;
        self.last_nvr1 = [None; 8];
        self.last_nvr_any = None;
        self.last_rd1 = None;
        self.last_mpc_rd = None;
        self.last_mrr1 = None;
        self.last_mrw1 = None;
        self.last_rd_end = None;
        self.odt = OdtState::default();
    }

    // ---------------------------------------------------------------------------------------------------------------- CS pin
    fn track_cs(&mut self, t: u64, p: &PinsIn) {
        let cs = match p.cs.level() {
            Some(v) => v,
            None => return,
        };
        if cs && !self.cs {
            self.cs_rise_t = Some(t);
            self.cs_rise_edges = self.rises_since_cke_rise;
            self.cs_rise_sampled = false;
            // CS rising inside tCKELCS after CKE low
            if !self.cke && self.cke_known && self.lp4_up {
                let l = lim(Rule::tCKELCS, self.tim.min("tCKELCS"));
                if let Some(f) = self.t_cke_fall
                    && !l.met((t - f) as i64, self.rises_since_cke_fall as i64)
                {
                    self.report(Rule::tCKELCS, None, None, format!("CS rose {} ps / {} nCK after CKE low < tCKELCS {} ps / {} nCK", t - f, self.rises_since_cke_fall, l.ps, l.nck));
                }
            }
        } else if !cs && self.cs {
            self.cs_fall_t = Some(t);
            // an unsampled CS pulse inside tCKEHCS after CKE high
            if !self.cs_rise_sampled
                && self.cke
                && let (Some(r), Some(cr)) = (self.cs_rise_t, self.t_cke_rise)
                && r >= cr
            {
                let l = lim(Rule::tCKEHCS, self.tim.min("tCKEHCS"));
                if !l.met((r - cr) as i64, self.cs_rise_edges as i64) {
                    self.report(Rule::tCKEHCS, None, None, format!("CS pulse {} ps / {} nCK after CKE high < tCKEHCS {} ps / {} nCK", r - cr, self.cs_rise_edges, l.ps, l.nck));
                }
            }
        }
        self.cs = cs;
    }

    // ---------------------------------------------------------------------------------------------------------------- LPDDR4X side
    fn track_clock_only(&mut self, t: u64, p: &PinsIn) {
        // before the interface is up: the clock edges are counted (a clock running during the reset) and CKE history is kept
        if let Some(c) = p.cke.level() {
            if c && !self.cke {
                self.t_cke_rise = Some(t);
                self.rises_since_cke_rise = 0;
            } else if !c && self.cke {
                self.t_cke_fall = Some(t);
                self.rises_since_cke_fall = 0;
            }
            self.cke = c;
            self.cke_known = true;
        }
        self.clock(t, p, false);
    }

    fn eval_lp4(&mut self, t: u64, p: &PinsIn) {
        // CKE first (an asynchronous input), then the clock, then the CBT strobes
        let cke = self.lvl(2, p.cke, "CKE");
        if let Some(c) = cke {
            if c && !self.cke {
                self.on_cke_rise(t, p);
            } else if !c && self.cke {
                self.on_cke_fall(t, p);
            }
            self.cke = c;
            self.cke_known = true;
        }
        self.clock(t, p, true);
        self.cbt_pins(t, p);
    }

    /// Track the clock pins; on a rising crossing run the per-edge work.
    fn clock(&mut self, t: u64, p: &PinsIn, up: bool) {
        let (a, b) = (p.ck_t.level(), p.ck_c.level());
        let lvl = match (a, b) {
            (Some(x), Some(y)) if x != y => Some(x),
            (Some(_), Some(_)) => return, // both equal: a transient between two evaluations of the same instant
            _ => {
                if up && self.cke && self.ck.is_some() && !self.ck_x_reported {
                    self.ck_x_reported = true;
                    self.report(Rule::X_clock, None, None, "CK_t / CK_c unknown".into());
                }
                return;
            }
        };
        self.ck_x_reported = false;
        match (self.ck, lvl) {
            (Some(false), Some(true)) | (None, Some(true)) => self.on_rise(t, p, up),
            (Some(true), Some(false)) => self.on_fall(t),
            _ => {}
        }
        self.ck = lvl;
    }

    fn on_fall(&mut self, t: u64) {
        self.t_fall = Some(t);
        // tCH(abs): high pulse
        if let Some(r) = self.t_rise
            && self.lp4_up
            && self.period_near
        {
            let high = (t - r) as i64;
            self.pulse_check(high, true);
        }
    }

    fn pulse_check(&mut self, w: i64, high: bool) {
        let (rule, name) = if high { (Rule::tCH_abs, "tCH(abs)") } else { (Rule::tCL_abs, "tCL(abs)") };
        if w > 2 * self.tck_cur {
            return; // a stopped clock
        }
        let (lo, hi) = match (self.tim.param(name).and_then(|p| p.min), self.tim.param(name).and_then(|p| p.max)) {
            (Some(crate::timing::Resolved::Frac(a)), Some(crate::timing::Resolved::Frac(b))) => (a, b),
            _ => return,
        };
        let l = lim(rule, Limit::new(lo * self.tck_cur / 1000, 0));
        let h = lim(rule, Limit::new(hi * self.tck_cur / 1000, 0));
        if w < l.ps || w > h.ps {
            self.report(rule, None, None, format!("CK {} pulse {w} ps outside {}..{} ps (0.43 .. 0.57 tCK)", if high { "high" } else { "low" }, l.ps, h.ps));
        }
    }

    fn on_rise(&mut self, t: u64, p: &PinsIn, up: bool) {
        self.cycle += 1;
        self.sink.cycle = self.cycle;
        let prev_rise = self.t_rise;
        self.t_rise = Some(t);
        self.rises_since_cke_rise += 1;
        self.rises_since_cke_fall += 1;
        if self.cke && let Some(pend) = self.cke_rise_pending.take() {
            self.cke_rise_edge(pend);
        }
        if let Some(pr) = prev_rise {
            let period = (t - pr) as i64;
            let near = (period - self.tck_cur).abs() * 8 <= self.tck_cur;
            self.period_near = near;
            if up && near && let Some(f) = self.t_fall {
                let low = t as i64 - f as i64;
                self.pulse_check(low, false);
            }
            if period <= 3 * self.tck_cur / 2 || self.stable_rises > 0 {
                // tCK(abs) >= tCK(avg)min of the grade
                if up && period < 2 * self.tck_cur {
                    let l = lim(Rule::tCK_abs, Limit::new(self.tim.min("tCK(avg)").ps, 0));
                    if period < l.ps {
                        self.report(Rule::tCK_abs, None, None, format!("CK period {period} ps < tCK(avg)min {} ps", l.ps));
                    }
                }
            }
            self.clock_stability(t, pr, period, up);
        }
        if !up {
            return;
        }
        if self.cke {
            self.sample_command(t, p);
        } else {
            self.sample_cbt(t, p);
        }
    }

    /// Stable / change / stop detection (rules tCKELCK, tCKFSPE, tCKPSTCS, CK(change)).
    fn clock_stability(&mut self, t: u64, prev_rise: u64, period: i64, up: bool) {
        let cur = self.tck_cur;
        let near = |a: i64, b: i64| (a - b).abs() * 8 <= b;
        if near(period, cur) {
            self.stable_rises += 1;
            self.cand = (0, 0);
            if self.stable_since.is_none() {
                self.stable_since = Some(Mark { t: prev_rise, c: self.cycle - 1 });
            }
            return;
        }
        // the clock stopped or changed frequency: the last edge of the previous regime was at `prev_rise`
        if up {
            self.clock_event(t, prev_rise);
        }
        self.stable_rises = 0;
        self.stable_since = None;
        if period <= 3 * cur {
            // a new period: adopt it after four equal ones
            if near(period, self.cand.0) && self.cand.0 != 0 {
                self.cand.1 += 1;
            } else {
                self.cand = (period, 1);
            }
        } else {
            self.cand = (0, 0);
        }
        if self.cand.1 >= 3 && self.cand.0 >= self.tim.min("tCK(avg)").ps {
            let np = self.cand.0;
            self.set_tck(np);
            self.stable_rises = self.cand.1;
            self.stable_since = Some(Mark { t: prev_rise, c: self.cycle - 1 });
            self.cand = (0, 0);
        }
    }

    fn clock_event(&mut self, t: u64, last_good: u64) {
        // tCKELCK: the clock must run max(5 ns, 5 nCK) after CKE low
        if !self.cke
            && let Some(f) = self.t_cke_fall
            && last_good >= f
        {
            let l = lim(Rule::tCKELCK, self.tim.min("tCKELCK"));
            if !l.met(last_good as i64 - f as i64, self.rises_since_cke_fall as i64 - 1) {
                self.report(Rule::tCKELCK, None, None, format!("clock stopped or changed {} ps / {} nCK after CKE low < tCKELCK {} ps / {} nCK", last_good - f, self.rises_since_cke_fall, l.ps, l.nck));
            }
        }
        // tCKFSPE after the MR13 write that changes FSP-OP
        if let Some(m) = self.fsp_mark {
            let l = lim(Rule::tCKFSPE, self.tim.min("tCKFSPE"));
            let (ep, ek) = (last_good as i64 - m.t as i64, self.cycle as i64 - 1 - m.c as i64);
            if ep >= 0 && !l.met(ep, ek) {
                self.report(Rule::tCKFSPE, None, None, format!("clock changed {ep} ps / {ek} nCK after the FSP change < tCKFSPE {} ps / {} nCK", l.ps, l.nck));
            }
            self.fsp_mark = None;
        }
        // tCKPSTCS after a CA capture in command bus training
        if let Some(c) = self.cbt.last_capture
            && last_good >= c.t
        {
            let l = lim(Rule::tCKPSTCS, self.tim.min("tCKPSTCS"));
            let (ep, ek) = (last_good as i64 - c.t as i64, self.cycle as i64 - 1 - c.c as i64);
            if !l.met(ep, ek) {
                self.report(Rule::tCKPSTCS, None, None, format!("clock changed {ep} ps / {ek} nCK after CS high in CBT < tCKPSTCS {} ps / {} nCK", l.ps, l.nck));
            }
            self.cbt.last_capture = None;
        }
        // §4.25 with CKE high
        if self.cke && !self.cbt.active {
            if self.busy_for_clock_change(t) {
                self.report(Rule::CK_change, None, None, "clock stopped or changed while a command, read burst or timing window was active".into());
            }
            let l = lim(Rule::CK_change, self.tim.eval(crate::spec::Formula::TwoTckPlusTxp, &self.ctx(16)));
            self.add_window(Window { rule: Rule::CK_change, since: Mark { t, c: self.cycle }, limit: l, mask: C_ALL, what: "ready only 2 tCK + tXP after the clock restart" });
        }
    }

    fn busy_for_clock_change(&mut self, _t: u64) -> bool {
        self.pend.is_some() || self.expect.is_some() || !self.bursts.is_empty() && self.bursts.iter().any(|b| b.first_half + b.beats.len() as u64 + 2 > 2 * self.cycle)
    }

    // ---------------------------------------------------------------------------------------------------------------- CKE
    fn on_cke_rise(&mut self, t: u64, _p: &PinsIn) {
        if self.cke_known {
            let l = lim(Rule::tCKE, self.tim.min("tCKE"));
            if let Some(f) = self.t_cke_fall {
                let (ep, ek) = (t as i64 - f as i64, self.rises_since_cke_fall as i64);
                if !l.met(ep, ek) {
                    self.report(Rule::tCKE, None, None, format!("CKE low for {ep} ps / {ek} nCK < tCKE {} ps / {} nCK", l.ps, l.nck));
                }
            }
        }
        // valid clock before CKE high (tCKCKEH), also tINIT4 on the first activation
        let l = lim(Rule::tCKCKEH, self.tim.min("tCKCKEH"));
        let ok_clock = self.t_rise.is_some_and(|r| ((t - r) as i64) <= 2 * self.tck_cur) && self.stable_since.is_some_and(|s| l.met(t as i64 - s.t as i64, self.cycle as i64 - s.c as i64));
        if !ok_clock {
            self.report(Rule::tCKCKEH, None, None, format!("CK not valid for tCKCKEH {} ps / {} nCK before CKE high", l.ps, l.nck));
        }
        // CS must be low
        if self.cs {
            self.report(Rule::INIT_cs, None, None, "CS high when CKE rises".into());
        }
        let lcs = lim(Rule::tCSCKEH, self.tim.min("tCSCKEH"));
        let recent = self.cs_rise_t.is_some_and(|r| ((t - r) as i64) < lcs.ps);
        if !self.cs_rise_sampled && (self.cs || recent) {
            self.report(Rule::tCSCKEH, None, None, format!("CS not stable low for tCSCKEH {} ps before CKE high", lcs.ps));
        }
        if self.first_cke {
            self.first_cke = false;
            let need = lim(Rule::tINIT4, Limit::new(0, self.tinit4_count()));
            let stable = self.stable_since.map(|s| self.cycle as i64 - s.c as i64).unwrap_or(0);
            if stable < need.nck {
                self.report(Rule::tINIT4, None, None, format!("clock stable for {stable} edges < tINIT4 {} tCK", need.nck));
            }
            if let Some(lr) = self.lp4rst_rise {
                let l = lim(Rule::tLP4RH, self.tim.min("tLP4RH"));
                if ((t - lr) as i64) < l.ps {
                    self.report(Rule::tLP4RH, None, None, format!("CKE high {} ps after LP4RST_n high < tLP4RH {} ps", t - lr, l.ps));
                }
            }
            if self.spr_until > t {
                self.report(Rule::tSPR, None, None, format!("CKE high before tSPR after DEVRST_n high ({} ps left)", self.spr_until - t));
            }
            // first MRW / MRR only after tINIT5
            let l = lim(Rule::tINIT5, self.tim.min("tINIT5"));
            self.pending_init5 = Some(l);
        }
        self.t_cke_rise = Some(t);
        self.rises_since_cke_rise = 0;
        self.cke_rise_pending = Some(t);
        // exit command bus training: the alternate set point is released
        if self.cbt.active {
            self.cbt_exit(t);
        }
    }

    /// Windows that start at the first CK edge with CKE high.
    fn cke_rise_edge(&mut self, t_cke: u64) {
        let m = Mark { t: t_cke, c: self.cycle };
        let txp = lim(Rule::tXP, self.tim.min("tXP"));
        self.add_window(Window { rule: Rule::tXP, since: m, limit: txp, mask: C_ALL, what: "exit power-down" });
        let l = self.tim.eval(crate::spec::Formula::TxpPlusTmrri, &self.ctx(16));
        self.add_window(Window { rule: Rule::tMRRI, since: m, limit: l, mask: C_MRR | C_DQCAL, what: "MRR / RD DQ CAL after power-down exit" });
        if let Some(l) = self.pending_init5.take() {
            self.add_window(Window { rule: Rule::tINIT5, since: m, limit: l, mask: C_MRR | C_MRW, what: "first MRR / MRW after CKE high" });
        }
        if let Some((rule, name)) = self.cbt_exit_class.take() {
            let l = lim(rule, self.tim.min(name));
            self.add_window(Window { rule, since: m, limit: l, mask: C_ALL, what: "exit command bus training" });
        }
    }

    fn on_cke_fall(&mut self, t: u64, _p: &PinsIn) {
        if self.cke_known {
            // tCKE
            let l = lim(Rule::tCKE, self.tim.min("tCKE"));
            if let Some(r) = self.t_cke_rise {
                let (ep, ek) = (t as i64 - r as i64, self.rises_since_cke_rise as i64);
                if !l.met(ep, ek) {
                    self.report(Rule::tCKE, None, None, format!("CKE high for {ep} ps / {ek} nCK < tCKE {} ps / {} nCK", l.ps, l.nck));
                }
            }
            self.cke_fall_checks(t);
        }
        self.t_cke_fall = Some(t);
        self.rises_since_cke_fall = 0;
        if self.mr.cbt() {
            self.cbt_enter(t);
        }
    }

    fn cke_fall_checks(&mut self, t: u64) {
        let k = self.cycle;
        if self.pend.is_some() {
            self.report(Rule::PD_op, None, None, "CKE low between the two cycles of a command".into());
        }
        if self.expect.is_some() {
            self.report(Rule::PD_op, None, None, "CKE low where the second command of a pair is due".into());
        }
        let lc = self.tim.min("tCMDCKE");
        self.need(Rule::tCMDCKE, self.last_cmd_end, lc, t, k, None, None, "last command edge to CKE low");
        if let Some(m) = self.last_rd_end {
            let f = if self.last_rd_post15 { crate::spec::Formula::RdToCkel2 } else { crate::spec::Formula::RdToCkel1 };
            let l = self.tim.eval(f, &self.ctx(self.last_bl));
            self.need(Rule::RD_to_CKEL, Some(m), l, t, k, None, None, "read / MRR to CKE low");
        }
        let lm = self.tim.min("tMRWCKEL");
        self.need(Rule::tMRWCKEL, self.last_mrw1, lm, t, k, None, None, "MRW to CKE low");
        if let Some((m, class)) = self.vref_wait {
            let (rule, name) = match class {
                mr::VrefClass::Long => (Rule::VREF_time_Long, "VREF_time-Long"),
                mr::VrefClass::Middle => (Rule::VREF_time_Middle, "VREF_time_Middle"),
                _ => (Rule::VREF_time_Short, "VREF_time-Short"),
            };
            let l = self.tim.max(name);
            self.need(rule, Some(m), l, t, k, None, None, "VREFCA setting to CKE low");
        }
        // VRCG enable / disable windows still open
        let open: Vec<Window> = self.windows.iter().copied().filter(|w| matches!(w.rule, Rule::tVRCG_ENABLE | Rule::tVRCG_DISABLE)).collect();
        for w in open {
            let l = lim(w.rule, w.limit);
            if !l.met(t as i64 - w.since.t as i64, k as i64 - w.since.c as i64) {
                self.report(w.rule, None, None, "CKE low while the VRCG mode change is in progress".into());
            }
        }
        // CS must be stable low before CKE low: an unsampled CS pulse
        let l = lim(Rule::tCSCKE, self.tim.min("tCSCKE"));
        if let Some(r) = self.cs_rise_t
            && !self.cs_rise_sampled
            && (self.cs || ((t - r) as i64) < l.ps)
        {
            self.report(Rule::tCSCKE, None, None, format!("CS not stable low for tCSCKE {} ps before CKE low", l.ps));
        }
    }

    fn tinit4_count(&self) -> i64 {
        self.tim.min("tINIT4").nck
    }

    pub(crate) fn prev_pins(&self) -> Option<PinsIn> {
        self.prev
    }

    pub(crate) fn ck_is_low(&self) -> bool {
        self.ck != Some(true)
    }

    pub(crate) fn stable_since_mark(&self) -> Option<Mark> {
        self.stable_since
    }
}
