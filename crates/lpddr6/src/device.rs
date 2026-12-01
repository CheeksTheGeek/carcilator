// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device: pin front ends (CK / WCK / CS edge detection, command capture), reset and initialization checks, the output side of
//! reads, the write sampling and the rule checker. Command execution lives in `exec.rs`.

use crate::command::{self, Cmd, Frame};
use crate::config::{CheckMode, Config, Variant};
use crate::memory::{Addr, Memory};
use crate::mr::ModeRegisters;
use crate::pins::{Bits, PinsIn, PinsOut, ScIn};
use crate::rules::{Rule, Violation};
use std::collections::HashMap;

/// Bank state of one of the 16 banks of a logical sub-channel.
#[derive(Clone, Copy, Debug)]
pub struct Bank {
    pub open: bool,
    pub row: u32,
    /// Cycle (R2 of ACT-2) of the last activate.
    pub act_c: i64,
    /// Earliest cycle a PRE command may issue (nRTP / nWTP).
    pub pre_ok: i64,
    pub pre_rule: Rule,
    /// Earliest cycle an ACT or REF may issue to this bank (after PRE tRP, REF tRFC, auto precharge).
    pub ready: i64,
    pub ready_rule: Rule,
    /// Auto precharge has been scheduled: the bank closes at this cycle (it still counts as active for commands before it).
    pub ap_at: Option<i64>,
    pub last_pre_c: i64,
}

impl Bank {
    fn new() -> Bank {
        Bank { open: false, row: 0, act_c: i64::MIN / 2, pre_ok: 0, pre_rule: Rule::nRTP, ready: 0, ready_rule: Rule::tRPpb, ap_at: None, last_pre_c: i64::MIN / 2 }
    }
}

/// A column command in the history (for tCCD / tWTR / tRTW).
#[derive(Clone, Copy, Debug)]
pub struct ColEv {
    pub c2: i64,
    pub bank: u8,
    pub long: bool,
    pub write: bool,
    pub meta: bool,
}

/// Per sub-channel (logical) state.
pub struct Lg {
    pub mr: ModeRegisters,
    pub banks: [Bank; 16],
    pub act1: Option<(u8, u8, i64)>,
    pub act_hist: Vec<i64>,
    pub last_act_c: i64,
    pub last_rd: Option<ColEv>,
    pub last_wr: Option<ColEv>,
    pub last_col: Option<ColEv>,
    pub refab_c: i64,
    pub refdb_c: i64,
    pub refdb_pair: (u8, u8),
    pub refreshed: u16,
    pub group_done: bool,
    pub ref_units: Vec<u64>,
    pub ref_credits: i64,
    pub ref_t0: u64,
    pub mrw1: Option<(u8, bool, i64)>,
    pub mrw_done_c: i64,
    pub mrw_was_mrw: bool,
    pub mpc_c: i64,
    pub sr: bool,
    pub sr_c: i64,
    pub srx_c: i64,
    pub srx_t: u64,
    pub srx_pending_ref: bool,
    pub pd: bool,
    pub pde_c: i64,
    pub pde_t: u64,
    pub sre_t: u64,
    pub pdx_t: u64,
    pub pd_exit_nop_needed: bool,
    pub pd_gates: Vec<(Rule, i64)>,
    pub wck_sync: bool,
    pub wck_aon: bool,
    pub wck_expiry: i64,
    pub cas_off_c: i64,
    pub fifo: Vec<[u16; 24]>,
    pub fifo_wp: usize,
    pub fifo_rp: usize,
    pub mrr_c: i64,
    pub vrcg_until: i64,
    pub zqlat_until: i64,
    pub first_mr_done: bool,
    pub last_pre_any: i64,
    pub wff_c: i64,
    pub rff_c: i64,
    pub in_fifo_seq: bool,
    pub rtrrd_ref: i64,
    pub cas_ws_c: i64,
    pub osc_c: [i64; 2],
    /// Oscillator running (start cycle) for WCK2DQI / WCK2DQO, the cycle of the last oscillator MPC, and whether the count of each was lost (PDE).
    pub osc_run: [Option<i64>; 2],
    pub osc_mpc_c: i64,
    pub osc_lost: [bool; 2],
    /// Cycle of the PDX-NT command (tXPNT), `None` = none pending.
    pub pdxnt_c: Option<i64>,
    pub prev_cmd_c: i64,
    pub cksoff_c: i64,
    pub pdx_checked: bool,
    pub ref_log: Vec<(u64, u32)>,
    pub ref_full_t: u64,
    pub rfm_until: i64,
    pub nop_c: i64,
    pub first_cmd_t: Option<u64>,
    pub zq_latch_c: i64,
    pub fsp_busy_until: i64,
    /// The last write of VREF(CA) (MR12), VREF(DQ) (MR14), VREF(CS) (MR15): (R2 cycle, the step was two codes or more).
    pub vref_last: [Option<(i64, bool)>; 3],
    /// End (ps) of the valid-WCK window after the last CAS(WS_OFF) (tWCKSTOP, Table 262), 0 = none; `wckstop_flagged`: already reported for this CAS.
    pub wckstop_end: u64,
    pub wckstop_flagged: bool,
    pub prac: HashMap<(u8, u32), u32>,
    pub abo: Abo,
    pub alert_fault: bool,
    pub cbt: bool,
    pub cst: bool,
    pub ppr_key: u8,
    pub spprs: Vec<(u8, u32)>,
    pub ecs_count: u64,
    pub last_cmd_c: i64,
    pub in_mrr_reg: Option<u8>,
    pub nt_wr: u64,
    pub temp_flag: bool,
}

/// PRAC alert back-off state (JESD209-6 7.8.27.5).
#[derive(Clone, Copy, Debug, Default)]
pub struct Abo {
    pub pending: bool,
    pub active: bool,
    pub alert_until_t: u64,
    pub act_deadline_t: u64,
    pub recovery: bool,
    pub rfm_seen: u32,
    pub rfm_end_t: u64,
    pub acts_since: u32,
}

impl Lg {
    fn new(cfg: &Config, sub: u8) -> Lg {
        let mut mr = ModeRegisters::reset(cfg.density_gb, cfg.opt.static_eff, sub);
        mr.set_raw(32, 0, 0x5A);
        mr.set_raw(33, 0, 0x3C);
        mr.set_raw(34, 0, 0x50);
        mr.set_raw(30, 0, 0x05);
        mr.set_raw(31, 0, 0x55);
        Lg {
            mr,
            banks: [Bank::new(); 16],
            act1: None,
            act_hist: Vec::new(),
            last_act_c: i64::MIN / 2,
            last_rd: None,
            last_wr: None,
            last_col: None,
            refab_c: i64::MIN / 2,
            refdb_c: i64::MIN / 2,
            refdb_pair: (255, 255),
            refreshed: 0,
            group_done: false,
            ref_units: Vec::new(),
            ref_credits: 0,
            ref_t0: 0,
            mrw1: None,
            mrw_done_c: i64::MIN / 2,
            mrw_was_mrw: false,
            mpc_c: i64::MIN / 2,
            sr: false,
            sr_c: 0,
            srx_c: i64::MIN / 2,
            srx_t: 0,
            srx_pending_ref: false,
            pd: false,
            pde_c: 0,
            pde_t: 0,
            sre_t: 0,
            pdx_t: 0,
            pd_exit_nop_needed: false,
            pd_gates: Vec::new(),
            wck_sync: false,
            wck_aon: false,
            wck_expiry: i64::MIN / 2,
            cas_off_c: i64::MIN / 2,
            fifo: Vec::new(),
            fifo_wp: 0,
            fifo_rp: 0,
            mrr_c: i64::MIN / 2,
            vrcg_until: i64::MIN / 2,
            zqlat_until: i64::MIN / 2,
            first_mr_done: false,
            last_pre_any: i64::MIN / 2,
            wff_c: i64::MIN / 2,
            rff_c: i64::MIN / 2,
            in_fifo_seq: false,
            rtrrd_ref: i64::MIN / 2,
            cas_ws_c: i64::MIN / 2,
            osc_c: [0; 2],
            osc_run: [None; 2],
            osc_mpc_c: i64::MIN / 2,
            osc_lost: [false; 2],
            pdxnt_c: None,
            prev_cmd_c: i64::MIN / 2,
            cksoff_c: i64::MIN / 2,
            pdx_checked: true,
            ref_log: Vec::new(),
            ref_full_t: 0,
            rfm_until: i64::MIN / 2,
            nop_c: i64::MIN / 2,
            first_cmd_t: None,
            zq_latch_c: i64::MIN / 2,
            fsp_busy_until: i64::MIN / 2,
            vref_last: [None; 3],
            wckstop_end: 0,
            wckstop_flagged: false,
            prac: HashMap::new(),
            abo: Abo::default(),
            alert_fault: false,
            cbt: false,
            cst: false,
            ppr_key: 0,
            spprs: Vec::new(),
            ecs_count: 0,
            last_cmd_c: i64::MIN / 2,
            in_mrr_reg: None,
            nt_wr: 0,
            temp_flag: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FeState {
    Idle,
    WaitF1,
    WaitR2,
    WaitF2,
}

/// Pin front end of one physical sub-channel.
pub struct Fe {
    ck_prev: Option<bool>,
    pub edge: i64,
    pub last_rise_t: u64,
    pub ck_start_t: u64,
    /// The last CK_t rising edge before the clock restart that set `ck_start_t` (the end of the last stop).
    pub stop_from: u64,
    /// Time of the last WCK edge seen.
    pub wck_last_t: u64,
    pub tck: u64,
    st: FeState,
    r1_t: u64,
    r1_edge: i64,
    cs1: Bits,
    r1: Bits,
    f1: Bits,
    cs2: Bits,
    r2: Bits,
    pub r2_t: u64,
    pub r2_edge: i64,
    pub synced: bool,
    even: i64,
    pub nop_c2: i64,
    pub cksnc_until: i64,
    wck_prev: Option<bool>,
    cs_prev: Option<bool>,
    cs_rise_t: u64,
    cs_fall_t: u64,
    pub first_cs_t: Option<u64>,
    pub clock_run: bool,
}

impl Fe {
    fn new() -> Fe {
        Fe {
            ck_prev: None,
            edge: 0,
            last_rise_t: 0,
            ck_start_t: 0,
            stop_from: 0,
            wck_last_t: 0,
            tck: 0,
            st: FeState::Idle,
            r1_t: 0,
            r1_edge: 0,
            cs1: Bits::x(1),
            r1: Bits::x(4),
            f1: Bits::x(4),
            cs2: Bits::x(1),
            r2: Bits::x(4),
            r2_t: 0,
            r2_edge: 0,
            synced: false,
            even: 0,
            nop_c2: i64::MIN / 2,
            cksnc_until: i64::MIN / 2,
            wck_prev: None,
            cs_prev: None,
            cs_rise_t: 0,
            cs_fall_t: 0,
            first_cs_t: None,
            clock_run: false,
        }
    }
}

/// An output burst being driven: beats are released on WCK edges.
pub struct RdBurst {
    pub pin: usize,
    pub t_first: u64,
    pub beats: Vec<Bits>,
    pub next: usize,
    pub pre_ui: u64,
    pub rdqs: bool,
    pub rdqs_c: bool,
    pub rdqs_t_en: bool,
}

/// An input burst being sampled on WCK edges.
pub struct WrBurst {
    pub pin: usize,
    pub lg: usize,
    pub t_first: u64,
    pub beats: Vec<u16>,
    pub unk: Vec<u16>,
    pub next: usize,
    pub n: usize,
    pub kind: WrKind,
    pub nbl: usize,
}

#[derive(Clone, Copy, Debug)]
pub enum WrKind {
    Array { bank: u8, row: u32, col: u8, long: bool, ap: bool, c2: i64, meta_cmd: bool },
    Fifo,
}

pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) mem: Memory,
    pub(crate) now: u64,
    pub(crate) fe: [Fe; 2],
    pub(crate) lg: [Lg; 2],
    pub(crate) viol: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) out: PinsOut,
    pub(crate) rd: Vec<RdBurst>,
    pub(crate) wr: Vec<WrBurst>,
    reset_prev: Option<bool>,
    reset_fall_t: Option<u64>,
    reset_rise_t: Option<u64>,
    cs_low_since: [Option<u64>; 2],
    first_reset: bool,
    powered: bool,
    pub(crate) trace: Vec<String>,
    pub(crate) tracing: bool,
    pub(crate) detected_link: u64,
    pub(crate) detected_parity: u64,
    pub(crate) tr: [crate::train::Tr; 2],
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let u = cfg.opt.uninit;
        let lgs = [Lg::new(&cfg, 0), Lg::new(&cfg, 1)];
        Device {
            mem: Memory::new(u),
            cfg,
            now: 0,
            fe: [Fe::new(), Fe::new()],
            lg: lgs,
            viol: Vec::new(),
            fatal: None,
            out: PinsOut::default(),
            rd: Vec::new(),
            wr: Vec::new(),
            reset_prev: None,
            reset_fall_t: Some(0),
            reset_rise_t: None,
            cs_low_since: [Some(0), Some(0)],
            first_reset: true,
            powered: false,
            trace: Vec::new(),
            tracing: false,
            detected_link: 0,
            detected_parity: 0,
            tr: [crate::train::Tr::new(), crate::train::Tr::new()],
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    /// Mode register of logical sub-channel `sc` (operating set point).
    pub fn mode_registers(&self, sc: usize) -> &ModeRegisters {
        &self.lg[sc].mr
    }
    pub fn enable_trace(&mut self) {
        self.tracing = true;
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.trace)
    }
    /// Violations found since the last call.
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    /// Number of link ECC/EDC and CA parity errors the device detected (not violations of the controller's protocol rules).
    pub fn detected(&self) -> (u64, u64) {
        (self.detected_link, self.detected_parity)
    }
    pub fn set_temperature_c(&mut self, c: i32) {
        self.cfg.opt.temp_c = c;
    }

    pub(crate) fn ui(&self) -> u64 {
        (self.cfg.tck_ps / 4) as u64
    }
    pub(crate) fn t_trace(&mut self, s: String) {
        if self.tracing {
            self.trace.push(format!("{} ps: {}", self.now, s));
        }
    }

    /// A literal limit (mutation hook: tools/lpddr6/mutate.sh offsets it); `unit` = ps per unit of the mutation delta.
    #[allow(unused_variables)]
    pub(crate) fn lit(&self, key: &str, v: i64, unit: i64) -> i64 {
        #[cfg(feature = "mutation")]
        let v = v + crate::mutation::lit_delta(key) * unit;
        v
    }

    /// Record a violation.
    pub(crate) fn flag(&mut self, rule: Rule, msg: String) {
        let v = Violation { rule, t_ps: self.now, msg };
        if self.cfg.opt.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = Some(v.clone());
        }
        self.viol.push(v);
    }

    /// Require `now - since >= limit` (cycles). `lattice` = the limit sits on the even command grid (see mutation.rs).
    pub(crate) fn need(&mut self, rule: Rule, since: i64, limit: i64, now: i64, lattice: bool, what: &str) {
        #[cfg(feature = "mutation")]
        let limit = if since <= -(1 << 60) { limit } else { crate::mutation::rule_limit(rule.name(), limit, if lattice { Some((now - since) & 1) } else { None }) };
        #[cfg(not(feature = "mutation"))]
        let _ = lattice;
        if now - since < limit {
            self.flag(rule, format!("{what}: {} nCK after the reference, limit {limit} nCK", now - since));
        }
    }

    /// Variant of the active mode of logical sub-channel `lg`.
    pub(crate) fn variant(&self, lg: usize) -> Variant {
        let mr = &self.lg[lg].mr;
        Variant {
            rdbi: mr.read_dbi(),
            eff: self.eff_mode(lg),
            dvfsl: mr.dvfsl(),
            wlp: mr.write_link_ecc() || mr.write_link_edc(),
            rlp: mr.read_link(),
            wls_b: mr.wls_b(),
        }
    }
    pub(crate) fn eff_mode(&self, lg: usize) -> bool {
        self.cfg.opt.static_eff || self.lg[lg].mr.eff_dynamic()
    }
    /// Physical pin set of a logical sub-channel (efficiency mode uses pin set 0 only).
    pub(crate) fn pin_of(&self, lg: usize) -> usize {
        if self.eff_mode(lg) { 0 } else { lg }
    }

    // ------------------------------------------------------------------------------------------------ eval
    /// Advance the model to `t_ps` with the new pin values and return the outputs.
    pub fn eval(&mut self, t_ps: u64, pins: &PinsIn) -> PinsOut {
        self.now = t_ps;
        self.handle_reset(pins);
        for p in 0..2 {
            self.step_pin(p, &pins.sc[p]);
        }
        self.expire_bursts();
        self.drive_outputs();
        self.out
    }

    fn handle_reset(&mut self, pins: &PinsIn) {
        let lvl = pins.reset_n.level();
        if lvl.is_none() {
            if self.reset_prev.is_some() {
                self.flag(Rule::x_clock, "RESET_n is X/Z".into());
            }
            self.reset_prev = None;
            return;
        }
        let hi = lvl.unwrap();
        if Some(hi) == self.reset_prev {
            return;
        }
        let t = self.now;
        if !hi {
            self.reset_fall_t = Some(t);
            self.reset_rise_t = None;
            if self.powered || self.reset_prev.is_some() {
                self.do_reset();
            }
        } else {
            if let Some(f) = self.reset_fall_t {
                let low_ps = t - f;
                let (need, rule) = if self.first_reset {
                    let n = self.cfg.opt.fast_init.map_or(200_000_000, |x| x.0);
                    (n, Rule::tINIT1)
                } else {
                    (100_000, Rule::tPW_RESET)
                };
                #[cfg(feature = "mutation")]
                let need = (need as i64 + crate::mutation::lit_delta(rule.name()) * 1000) as u64;
                if low_ps < need {
                    self.flag(rule, format!("RESET_n low {low_ps} ps, need {need} ps"));
                }
            }
            for p in 0..2 {
                if let Some(c) = self.cs_low_since[p] {
                    let low = t.saturating_sub(c);
                    if (low as i64) < self.lit("tINIT2", 10_000, 1000) {
                        self.flag(Rule::tINIT2, format!("CS{p} low {low} ps before RESET_n high, need 10000 ps"));
                    }
                } else if pins.sc[p].cs.level() == Some(true) {
                    self.flag(Rule::tINIT2, format!("CS{p} high at RESET_n rising"));
                }
            }
            self.reset_rise_t = Some(t);
            self.first_reset = false;
            self.powered = true;
        }
        self.reset_prev = Some(hi);
    }

    fn do_reset(&mut self) {
        for p in 0..2 {
            self.fe[p] = Fe::new();
            self.rd.clear();
            self.wr.clear();
        }
        self.lg = [Lg::new(&self.cfg, 0), Lg::new(&self.cfg, 1)];
        self.tr = [crate::train::Tr::new(), crate::train::Tr::new()];
        self.out = PinsOut::default();
        self.powered = false;
    }

    fn step_pin(&mut self, p: usize, sc: &ScIn) {
        let t = self.now;
        // CS level tracking (asynchronous in power-down)
        let cs = sc.cs.level();
        if let Some(c) = cs {
            if self.fe[p].cs_prev != Some(c) {
                if c {
                    self.fe[p].cs_rise_t = t;
                    self.cs_low_since[p] = self.cs_low_since[p].filter(|_| false);
                    self.on_cs_rise(p, t);
                } else {
                    self.fe[p].cs_fall_t = t;
                    self.cs_low_since[p] = Some(t);
                    self.on_cs_fall(p, t);
                }
                self.fe[p].cs_prev = Some(c);
            }
        }
        self.train_dq(p, sc);
        // WCK edges (both polarities)
        let wck = match (sc.wck_t.level(), sc.wck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        if wck.is_some() {
            if self.tr[p].wck_valid_since.is_none() {
                self.tr[p].wck_valid_since = Some(t);
            }
        } else {
            self.tr[p].wck_valid_since = None;
            if let Some(x) = self.tr[p].lvl_exit_t {
                let lim = self.lit("tWLVWCKOFF", 14_000.max(5 * self.cfg.tck_ps as i64), 1).max(0) as u64;
                if self.powered && t > x && t - x < lim {
                    self.flag(Rule::tWLVWCKOFF, format!("WCK undriven {} ps after the WCK2CK leveling exit MRW, tWLVWCKOFF = {lim} ps", t - x));
                }
            }
        }
        if let Some(w) = wck {
            if self.fe[p].wck_prev.is_some_and(|q| q != w) {
                self.on_wck_edge(p, sc, w);
            }
            self.fe[p].wck_prev = Some(w);
        }
        // CK
        let ck = match (sc.ck_t.level(), sc.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            (None, _) | (_, None) => {
                if self.fe[p].ck_prev.is_some() && self.powered {
                    self.flag(Rule::x_clock, format!("CK_t/CK_c unknown on sub-channel {p}"));
                }
                self.fe[p].ck_prev = None;
                None
            }
            _ => None,
        };
        if let Some(k) = ck {
            let prev = self.fe[p].ck_prev;
            self.fe[p].ck_prev = Some(k);
            if prev == Some(false) && k {
                self.ck_rise(p, sc);
            } else if prev == Some(true) && !k {
                self.ck_fall(p, sc);
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ CK edges
    fn ck_rise(&mut self, p: usize, sc: &ScIn) {
        let t = self.now;
        {
            let f = &mut self.fe[p];
            let gap = if f.last_rise_t > 0 || f.edge > 0 { t - f.last_rise_t } else { 0 };
            if f.edge == 0 || gap > 8 * f.tck.max(1) {
                f.stop_from = f.last_rise_t;
                f.ck_start_t = t;
            }
            if f.edge > 0 && gap > 0 {
                if gap < 8 * f.tck.max(1) || f.tck == 0 {
                    f.tck = gap;
                }
            }
            f.last_rise_t = t;
            f.edge += 1;
        }
        self.clock_checks(p);
        // tWCKSTOP: at the first CK edge after the valid-WCK window that follows CAS(WS_OFF), the last WCK edge must lie within a quarter clock of its end (WCK runs at 2 x CK: an edge
        // every quarter clock; that is the tolerance of this check, defined here)
        if self.cfg.opt.clock_stop && self.lg[p].wckstop_end > 0 {
            let (end, tck) = (self.lg[p].wckstop_end, self.cfg.tck_ps as u64);
            if t >= end {
                if self.fe[p].wck_last_t + tck / 4 < end {
                    self.flag(Rule::tWCKSTOP, format!("last WCK edge {} ps before the end of the valid-WCK window after CAS(WS_OFF) (tWCKSTOP)", end - self.fe[p].wck_last_t));
                }
                self.lg[p].wckstop_end = 0;
            }
        }
        let edge = self.fe[p].edge;
        self.train_cst_sample(p, sc.cs.level(), t);
        // second rising edge of a command
        if self.fe[p].st == FeState::WaitR2 {
            let f = &mut self.fe[p];
            f.cs2 = sc.cs;
            f.r2 = sc.ca;
            f.r2_t = t;
            f.r2_edge = edge;
            f.st = FeState::WaitF2;
            return;
        }
        // CS at a (possible) first rising edge: only on even edges once synced
        let cs = sc.cs.level();
        let (synced, even) = (self.fe[p].synced, self.fe[p].even);
        let on_even = !synced || (edge - even) % 2 == 0;
        match cs {
            None => {
                if self.powered {
                    self.flag(Rule::x_cmd, format!("CS{p} unknown at CK rising edge"));
                }
            }
            Some(true) => {
                if on_even {
                    if self.fe[p].first_cs_t.is_none() {
                        self.fe[p].first_cs_t = Some(t);
                        self.first_cs(p, t);
                    }
                    let f = &mut self.fe[p];
                    f.cs1 = sc.cs;
                    f.r1 = sc.ca;
                    f.r1_t = t;
                    f.r1_edge = edge;
                    f.st = FeState::WaitF1;
                } else if !self.lg[p].pd && !(self.tr[p].mode == 2 && self.tr[p].active) {
                    self.flag(Rule::cmd_gap, format!("CS{p} high on an odd CK edge (commands start on even edges only)"));
                }
            }
            Some(false) => {}
        }
    }

    fn ck_fall(&mut self, p: usize, sc: &ScIn) {
        match self.fe[p].st {
            FeState::WaitF1 => {
                self.fe[p].f1 = sc.ca;
                self.fe[p].st = FeState::WaitR2;
            }
            FeState::WaitF2 => {
                self.fe[p].st = FeState::Idle;
                let f = &self.fe[p];
                let frame = Frame { cs1: f.cs1, r1: f.r1, f1: f.f1, cs2: f.cs2, r2: f.r2, f2: sc.ca };
                let (r1_t, r1_edge, r2_t, r2_edge) = (f.r1_t, f.r1_edge, f.r2_t, f.r2_edge);
                self.on_frame(p, frame, r1_t, r1_edge, r2_t, r2_edge);
            }
            _ => {}
        }
    }

    /// Clock-validity rules (valid clock after SRE / PDE, before CS high / the first command after SRX).
    fn clock_checks(&mut self, p: usize) {
        let t = self.now;
        let f = &self.fe[p];
        let restarted = f.ck_start_t == t && f.edge > 1;
        if !restarted {
            return;
        }
        if !self.cfg.opt.clock_stop {
            return;
        }
        // the clock was stopped: the stop must not have started before the valid-clock requirements ended (tSRECK after SRE: Max(5 ns, 3 nCK), Table 303; tCSLCK after PDE:
        // Max(5 ns, 4 nCK), Table 306 note 1: the time AND the clock count). The last edge before the stop is `stop_from`.
        let tck = self.cfg.tck_ps as u64;
        let stopped_at = self.fe[p].stop_from;
        if self.tr[p].mode == 1 && self.tr[p].active {
            // tDQ11HCK (CBT): the clock stays valid for Max(5 ns, 4 nCK) after DQ[11] rises
            let need = self.lit("tDQ11HCK", 5_000.max(4 * tck as i64), 1).max(0) as u64;
            let r11 = self.tr[p].dq11_rise_t();
            if stopped_at >= r11 && stopped_at - r11 < need {
                self.flag(Rule::tDQ11HCK, format!("clock stopped {} ps after DQ[11] rose, tDQ11HCK = {need} ps", stopped_at - r11));
            }
        }
        let (sr, pd, sre_t, pde_t) = (self.lg[p].sr, self.lg[p].pd, self.lg[p].sre_t, self.lg[p].pde_t);
        if sr {
            let need = self.lit("tSRECK", 5_000.max(3 * tck) as i64, tck as i64) as u64;
            let got = stopped_at.saturating_sub(sre_t);
            if got < need {
                self.flag(Rule::tSRECK, format!("clock stopped {got} ps after SRE, tSRECK = {need} ps"));
            }
        }
        if pd {
            let need = self.lit("tCSLCK", 5_000.max(4 * tck) as i64, tck as i64) as u64;
            let got = stopped_at.saturating_sub(pde_t);
            if got < need {
                self.flag(Rule::tCSLCK, format!("clock stopped {got} ps after PDE, tCSLCK = {need} ps"));
            }
        }
    }

    fn first_cs(&mut self, p: usize, t: u64) {
        let tck = self.fe[p].tck.max(1);
        if let Some(r) = self.reset_rise_t {
            let need = self.cfg.opt.fast_init.map_or(4_000_000_000, |x| x.1);
            let need = self.lit("tINIT3", need as i64, 1000) as u64;
            if t - r < need {
                self.flag(Rule::tINIT3, format!("CS{p} high {} ps after RESET_n high, need {need} ps", t - r));
            }
        }
        let start = self.fe[p].ck_start_t;
        let need = self.lit("tINIT4", 5 * tck as i64, tck as i64) as u64;
        if t.saturating_sub(start) < need {
            self.flag(Rule::tINIT4, format!("first CS{p} {} ps after CK started, need {need} ps (5 tCK)", t.saturating_sub(start)));
        }
    }

    fn on_cs_rise(&mut self, p: usize, t: u64) {
        let lg = p;
        if !self.lg[lg].pd {
            return;
        }
        // asynchronous power-down exit
        let c_pde = self.lg[lg].pde_t;
        let tcspd = (10_000 + self.cfg.tck_ps as u64) as i64;
        let since = t as i64 - c_pde as i64;
        #[cfg(feature = "mutation")]
        let tcspd = tcspd + crate::mutation::lit_delta("tCSPD") * 1000;
        if since < tcspd {
            self.flag(Rule::tCSPD, format!("CS high {since} ps after PDE, need {tcspd} ps"));
        }
        let low = t.saturating_sub(self.fe[p].cs_fall_t);
        if (low as i64) < self.lit("tCSL", 4_000, 1000) {
            self.flag(Rule::tCSL, format!("CS low {low} ps before PDX, need 4000 ps"));
        }
        let ck_run = t.saturating_sub(self.fe[p].ck_start_t);
        let need = self.lit("tCKCSH", self.cfg.max_ns_nck(1.75, 4) * self.cfg.tck_ps as i64, 1000) as u64;
        if self.fe[p].ck_start_t > c_pde && ck_run < need {
            self.flag(Rule::tCKCSH, format!("CK valid {ck_run} ps before CS high, need {need} ps"));
        }
        self.lg[lg].pd = false;
        self.lg[lg].pdx_t = t;
        self.lg[lg].pdx_checked = false;
        self.lg[lg].pd_exit_nop_needed = true;
        self.fe[p].synced = false;
        self.t_trace(format!("sc{p}: PDX"));
    }

    fn on_cs_fall(&mut self, p: usize, t: u64) {
        let lg = p;
        if self.lg[lg].pdx_t != 0 && t > self.lg[lg].pdx_t && ((t - self.lg[lg].pdx_t) as i64) < self.lit("tCSH", 3_000, 1000) && self.fe[p].cs_prev == Some(true) {
            let w = t - self.lg[lg].pdx_t;
            self.flag(Rule::tCSH, format!("CS high pulse {w} ps at PDX, need 3000 ps"));
        }
    }

    // ------------------------------------------------------------------------------------------------ commands
    fn on_frame(&mut self, p: usize, frame: Frame, r1_t: u64, r1_edge: i64, r2_t: u64, r2_edge: i64) {
        if self.train_cbt_frame(p, frame.r1, frame.f1, frame.r2, frame.f2, r1_t) {
            return;
        }
        // CS training: the toggle pattern (CS high at R1 only, CA low) is not a command
        if self.tr[p].mode == 2 && self.tr[p].active && frame.cs2.level() == Some(false) && frame.r1.is_known(0xf) && frame.r1.val == 0 && frame.f1.val == 0 && frame.r2.val == 0 && frame.f2.val == 0 {
            return;
        }
        let parity_on = self.lg[p].mr.ca_parity_on();
        let cmd = match command::decode(&frame, parity_on) {
            Ok(c) => c,
            Err(_) => {
                if self.powered {
                    self.flag(Rule::x_cmd, format!("X/Z on CS/CA of a command at {r1_t} ps"));
                }
                return;
            }
        };
        if parity_on && cmd != Cmd::Des {
            let is_cas = matches!(cmd, Cmd::Cas { .. });
            let want = command::parity_bit(&frame, is_cas);
            let got = if is_cas { frame.r2.get(3) } else { frame.r1.get(3) };
            if want.is_some() && got.is_some() && want != got {
                self.exec_parity_error(p, &frame);
                return;
            }
        }
        // CK sync state (7.2.2): before sync only a NOP
        if !self.fe[p].synced {
            if cmd == Cmd::Des {
                return;
            }
            if cmd == Cmd::Nop || (self.lg[p].pd_exit_nop_needed && cmd == Cmd::Nop) {
                self.start_sync(p, r1_t, r1_edge, r2_edge);
                return;
            }
            // PDX-NT (Table 254 note 15, 7.7.1): CS high at R1 and R2 with CA[0] at a valid level after a power-down of a device with dynamic Write NT-ODT enabled (MR20 OP[5:3] not zero)
            // is the exit and the CK sync command; it has no pin pattern of its own and is recognised by that state only. Without dynamic Write NT-ODT the same frame is an ordinary
            // command before CK sync (CK(sync)).
            if self.lg[p].pd_exit_nop_needed
                && self.dyn_nt_odt(p)
                && frame.cs1.level() == Some(true)
                && frame.cs2.level() == Some(true)
                && [frame.r1, frame.f1, frame.r2, frame.f2].iter().all(|b| b.get(0).is_some())
            {
                self.lg[p].pdxnt_c = Some(self.cy(r2_t));
                self.start_sync(p, r1_t, r1_edge, r2_edge);
                return;
            }
            self.flag(Rule::ck_sync, format!("{:?} before CK is in sync (only DES, then a NOP)", cmd));
            return;
        }
        self.exec_command(p, cmd, &frame, r1_t, r1_edge, r2_t, r2_edge);
    }

    fn start_sync(&mut self, p: usize, r1_t: u64, r1_edge: i64, r2_edge: i64) {
        let pre = self.lit("tCKSNCPRE", self.cfg.max_ns_nck(7.0, 4) * self.cfg.tck_ps as i64, 1000) as u64;
        let run = r1_t.saturating_sub(self.fe[p].ck_start_t);
        if run < pre && self.fe[p].ck_start_t > 0 {
            self.flag(Rule::tCKSNCPRE, format!("CK toggled {run} ps before the sync NOP, need {pre} ps"));
        }
        if self.lg[p].first_cmd_t.is_none() {
            self.lg[p].first_cmd_t = Some(r1_t);
        }
        let offc = self.lg[p].cksoff_c;
        let nopc = self.cy(r1_t) + 1;
        self.need(Rule::tCKSNOFF, offc, 4, nopc, false, "MPC CK sync off to the sync NOP");
        let f = &mut self.fe[p];
        f.synced = true;
        f.even = r1_edge;
        f.nop_c2 = r2_edge;
        let ev = (3000.0 / self.cfg.tck_ps as f64).ceil() as i64;
        let tcksnc = 1 + ((ev + 1) & !1);
        f.cksnc_until = r2_edge + tcksnc;
        self.lg[p].pd_exit_nop_needed = false;
        self.train_sync_nop(p, r1_t);
        self.t_trace(format!("sc{p}: CK sync started"));
    }

    // ------------------------------------------------------------------------------------------------ WCK edges: data beats
    fn on_wck_edge(&mut self, p: usize, sc: &ScIn, lvl: bool) {
        let t = self.now;
        self.fe[p].wck_last_t = t;
        if lvl {
            self.train_wck_rise(p, sc);
            self.train_lvl_sample(p);
        }
        let ui = self.ui();
        // writes: sample DQ
        let mut done = Vec::new();
        for (i, w) in self.wr.iter_mut().enumerate() {
            if w.pin != p {
                continue;
            }
            let te = w.t_first + w.next as u64 * ui;
            if t + ui / 2 < te {
                continue;
            }
            if t > te + ui / 2 {
                // a beat was missed
                done.push((i, true));
                continue;
            }
            let dq = sc.dq;
            w.beats[w.next] = (dq.val & 0xfff) as u16;
            w.unk[w.next] = (dq.unk & 0xfff) as u16;
            w.next += 1;
            if w.next == w.n {
                done.push((i, false));
            }
        }
        for (i, missed) in done.into_iter().rev() {
            let w = self.wr.remove(i);
            self.finish_write(w, missed);
        }
        // reads: drive the next beat
        self.advance_reads(p, true);
    }

    pub(crate) fn advance_reads(&mut self, p: usize, wck: bool) {
        let t = self.now;
        let ui = self.ui();
        let mut done = Vec::new();
        for (i, r) in self.rd.iter_mut().enumerate() {
            if r.pin != p {
                continue;
            }
            let te = r.t_first + r.next as u64 * ui;
            if r.next >= r.beats.len() {
                if t >= r.t_first + r.beats.len() as u64 * ui {
                    done.push((i, false));
                }
                continue;
            }
            if t < te {
                continue;
            }
            if wck && t <= te + ui / 2 {
                r.next += 1;
            } else if t > te + ui / 2 {
                done.push((i, true));
            }
        }
        for (i, missed) in done.into_iter().rev() {
            let r = self.rd.remove(i);
            if missed {
                self.flag(Rule::wck_toggle, format!("WCK did not toggle for read beat {} of a burst", r.next));
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ outputs
    fn drive_outputs(&mut self) {
        let t = self.now;
        let ui = self.ui();
        for p in 0..2 {
            self.out.sc[p].dq_oe = 0;
            self.out.sc[p].dq = Bits::default();
            self.out.sc[p].rdqs_t_oe = false;
            self.out.sc[p].rdqs_c_oe = false;
        }
        for r in &self.rd {
            let o = &mut self.out.sc[r.pin];
            let n = r.beats.len();
            let (pre_start, end) = (r.t_first.saturating_sub(r.pre_ui * ui), r.t_first + n as u64 * ui + ui);
            if r.rdqs && t >= pre_start && t < end {
                let level = if t < r.t_first { false } else { (r.next.saturating_sub(1)) % 2 == 0 };
                let level = if t < r.t_first { false } else { level };
                o.rdqs_t_oe = r.rdqs_t_en;
                o.rdqs_c_oe = r.rdqs_c;
                o.rdqs_t = Bits::bit(level);
                o.rdqs_c = Bits::bit(!level);
            }
            if r.next > 0 && t < r.t_first + n as u64 * ui {
                let b = r.beats[(r.next - 1).min(n - 1)];
                o.dq = b;
                o.dq_oe = 0xfff;
            }
        }
        for p in 0..2 {
            if let Some((v, oe)) = self.train_out(p) {
                self.out.sc[p].dq = Bits::known(v);
                self.out.sc[p].dq_oe = oe;
            }
        }
        let alert = (0..2).any(|l| {
            let lg = &self.lg[l];
            let mr97 = lg.mr.raw(97, 0);
            let mr99 = lg.mr.raw(99, 0);
            ((mr97 & mr99 & 0x7f) != 0 && !lg.sr) || (lg.abo.active && t < lg.abo.alert_until_t)
        });
        self.out.alert = alert;
    }

    pub(crate) fn addr(&self, lg: usize, bank: u8, row: u32, col: u8) -> Addr {
        Addr { sc: lg as u8, bank, row, col }
    }

}
