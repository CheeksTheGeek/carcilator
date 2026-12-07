// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR5 / LPDDR5X device: pin-event interface, clock / command sampling, state and the violation log. The command semantics live in
//! `exec.rs` (bank commands and the core timing rules), `power.rs` (refresh, RFM, power states, ZQ, initialization), `modereg.rs` (MRW / MRR / FSP),
//! `burst.rs` (read and write data path, DBI, DMI, link ECC) and `train.rs` (CBT, WCK2CK leveling, RDC / WFF / RFF). All of them are `impl Device`.
//!
//! Time model (docs/design/lpddr5.md): `eval(t_ps, pins)` is called on every input change. A CK_t rising crossing samples CS and CA[6:0] (R1), the next
//! falling crossing samples CA[6:0] (F1) and executes the command; the command's cycle number is that of its R1 edge, and every nCK limit is measured
//! between R1 edges. WL / RL are counted from the R1 edge: UI0 of the data burst is at `t(R1) + WL * tCK` (+ tWCK2DQ, nominal 0, defined here).
//! Write data is sampled on both WCK_t crossings, read data changes on the WCK_t crossings.

use crate::command;
use crate::memory::Memory;
use crate::mr::{self, Latency, ModeRegisters};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::{CheckMode, Config, Kind, Mode, Org, Timings, Width};

/// Bank state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    /// ACT-1 seen, ACT-2 pending.
    Activating,
    Active,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bank {
    pub st: BankState,
    pub row: u32,
    pub act1: u64,
    pub act2: u64,
    /// Cycle of the last PRE / auto-precharge point (None = never precharged since reset).
    pub pre_cy: Option<u64>,
    /// The PRE that closed the bank was an all-bank one (tRPab applies).
    pub pre_ab: bool,
    /// Auto-precharge point (cycle) when the open row closes by itself.
    pub ap: Option<u64>,
    pub last_rd: Option<(u64, u64)>,
    pub last_wr: Option<(u64, u64, u64)>,
    pub busy_until: u64,
    pub busy_rule: Rule,
    pub raa: u32,
    pub act1_t: u64,
    pub ras_max_reported: bool,
}

impl Bank {
    pub fn new() -> Bank {
        Bank {
            st: BankState::Idle,
            row: 0,
            act1: 0,
            act2: 0,
            pre_cy: None,
            pre_ab: false,
            ap: None,
            last_rd: None,
            last_wr: None,
            busy_until: 0,
            busy_rule: Rule::tRFCab,
            raa: 0,
            act1_t: 0,
            ras_max_reported: false,
        }
    }
}

/// Device power / initialization state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pm {
    /// RESET_n low.
    Reset,
    /// RESET_n high, initialization sequence in progress (no MRW / MRR seen yet).
    Init,
    Normal,
    PowerDown,
    SelfRefresh,
    SelfRefreshPd,
    DeepSleep,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ColCmd {
    pub cy: u64,
    pub bank: u8,
    pub mwr: bool,
    pub bl32: bool,
}

/// A CAS-armed expectation: the very next command (1 nCK later) must be of the listed family.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WsNext {
    pub cy: u64,
    pub wr: bool,
}

pub(crate) struct RdBurst {
    pub start_t: u64,
    pub ui: u32,
    pub data: Vec<(u16, u16)>,
    pub dmi: Vec<u8>,
    pub lane_mask: u8,
}

pub(crate) struct WrBurst {
    pub start_t: u64,
    pub ui: u32,
    pub bank: u8,
    pub row: u32,
    pub blk: u32,
    pub mwr: bool,
    pub kind: WrKind,
    pub dq: Vec<(u16, u16)>,
    pub dmi: Vec<(u8, u8)>,
    pub par: Vec<[(bool, bool); 2]>,
    pub next: [u32; 2],
    pub toggle_reported: bool,
    /// Write data copy hit flags (DC0..DC3 of the CAS before the write): groups of eight UIs carrying the reference byte on DQ0 / DQ8 only.
    pub dc: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WrKind {
    Mem,
    Fifo,
}

/// Read FIFO / write FIFO of the training functions (§4.2.10).
#[derive(Clone, Debug, Default)]
pub(crate) struct Fifo {
    pub entries: [[(u16, u16); 16]; 8],
    pub wp: usize,
    pub rp: usize,
    pub written: [bool; 8],
}

pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) tm: Timings,
    pub(crate) mr: ModeRegisters,
    pub(crate) lat: Latency,
    pub(crate) mode: Mode,
    pub(crate) mem: Memory,
    pub(crate) viol: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) trace: Option<Vec<String>>,
    // clock
    pub(crate) now: u64,
    pub(crate) cycle: u64,
    pub(crate) ck_hi: Option<bool>,
    pub(crate) t_rise: Option<u64>,
    pub(crate) t_fall: Option<u64>,
    pub(crate) tck_meas: u64,
    pub(crate) edges: u64,
    pub(crate) r1: Option<(Bits, Bits, u64)>,
    pub(crate) pde_wait: Option<u64>,
    // reset / init
    pub(crate) pm: Pm,
    pub(crate) t_reset_fall: u64,
    pub(crate) t_reset_rise: u64,
    pub(crate) cs_last_hi_t: Option<u64>,
    pub(crate) first_cs_hi: Option<(u64, u64)>,
    pub(crate) clk_edges_since_reset: u64,
    pub(crate) init_done: bool,
    pub(crate) prev_reset_hi: bool,
    pub(crate) cs_prev: Option<bool>,
    // banks
    pub(crate) banks: [Bank; 16],
    pub(crate) pend_act: Option<(u8, u32, u64)>,
    pub(crate) act_hist: std::collections::VecDeque<u64>,
    pub(crate) last_act1: Option<(u64, u8)>,
    pub(crate) last_rd: Option<ColCmd>,
    pub(crate) last_wr: Option<ColCmd>,
    pub(crate) last_pre: Option<u64>,
    pub(crate) all_busy_until: u64,
    pub(crate) all_busy_rule: Rule,
    pub(crate) pbr_last: Option<(u64, u8)>,
    pub(crate) pbr2act_until: [u64; 2],
    // sync / CAS
    pub(crate) synced: bool,
    pub(crate) sync_until: Option<u64>,
    /// The current synchronization was last used by a write-family command: a read-family command then needs a new CAS (Table 211, WR to RD: no max).
    pub(crate) sync_wr: bool,
    pub(crate) ws_next: Option<WsNext>,
    pub(crate) wsoff_cy: Option<u64>,
    pub(crate) cas_fs_cy: Option<u64>,
    pub(crate) pending_b3: bool,
    /// The DC / write X operands of the last CAS(DC / WRX): (DC0-3, WRX, WXSA, WXSB); consumed by the next column command.
    pub(crate) pending_dc: Option<(u8, bool, bool, bool)>,
    /// The last two commands (not NOP / DES) with their cycles, and the cycle of a CAS(WCKSUS) whose WCK suspend has not been left yet (§7.7.10).
    pub(crate) last_cmd: Option<(crate::command::Cmd, u64)>,
    pub(crate) prev_cmd: Option<(crate::command::Cmd, u64)>,
    pub(crate) wcksus: Option<u64>,
    /// Statistics of the data copy functions: write data copy hit groups, write X writes, read data copy hit groups.
    pub(crate) st_copy: [u32; 3],
    // MRW / MRR
    pub(crate) mrw1: Option<(u8, u64)>,
    pub(crate) mrw_done_cy: Option<u64>,
    pub(crate) mrr_cy: Option<u64>,
    pub(crate) fsp_busy_until: u64,
    pub(crate) combo_checked: bool,
    // refresh
    pub(crate) ref_start_t: u64,
    pub(crate) ref_units: i64,
    pub(crate) ref_pb_cnt: u32,
    // power
    pub(crate) pd_entry_t: u64,
    /// Clock stop windows (`Options::clock_stop`): the time of the SRE edge, and the first CK_t edge after the last clock stop.
    pub(crate) sre_t: u64,
    pub(crate) clk_restart_t: Option<u64>,
    pub(crate) pd_cs_hi_t: Option<u64>,
    pub(crate) pd_exit_t: Option<u64>,
    pub(crate) pd_from: Pm,
    pub(crate) sr_entry_cy: u64,
    pub(crate) sr_exit_cy: Option<u64>,
    pub(crate) sr_needs_ref: bool,
    pub(crate) dsm_entry_t: u64,
    pub(crate) dsm_exit_t: Option<u64>,
    pub(crate) last_cmd_cy: Option<u64>,
    pub(crate) last_cmd_valid_cy: u64,
    pub(crate) last_mrw_cy: Option<u64>,
    pub(crate) last_zq_cy: Option<u64>,
    pub(crate) zq_started: Option<u64>,
    pub(crate) zq_latch_done: Option<u64>,
    pub(crate) zq_reset_cy: Option<u64>,
    pub(crate) last_osc_cy: Option<u64>,
    // data path
    pub(crate) rd: Vec<RdBurst>,
    pub(crate) wr: Vec<WrBurst>,
    pub(crate) wck_prev: [Option<bool>; 2],
    pub(crate) wck_last_rise: [Option<u64>; 2],
    pub(crate) wck_edge_t: [Option<u64>; 2],
    pub(crate) fifo: Fifo,
    pub(crate) out: PinsOut,
    pub(crate) ecc_err: u32,
    pub(crate) ecc_sbe: u32,
    // training
    pub(crate) cbt: Option<crate::train::Cbt>,
    pub(crate) lvl_out: [Option<bool>; 2],
    pub(crate) lvl_entry_t: Option<u64>,
    pub(crate) lvl: crate::train::Lvl,
    pub(crate) cbt_exit_cy: Option<u64>,
    pub(crate) prev_cmd_cy: Option<u64>,
    /// Open on-die termination windows (`odt.rs`).
    pub(crate) odt: crate::odt::OdtWin,
}

pub(crate) fn lim(rule: Rule, base: u64) -> u64 {
    #[cfg(feature = "mutation")]
    {
        (base as i64 + crate::mutation::rule_delta(rule.name())).max(0) as u64
    }
    #[cfg(not(feature = "mutation"))]
    {
        let _ = rule;
        base
    }
}

pub(crate) fn lit(key: &str, v: u64) -> u64 {
    #[cfg(feature = "mutation")]
    {
        (v as i64 + crate::mutation::lit_delta(key)).max(0) as u64
    }
    #[cfg(not(feature = "mutation"))]
    {
        let _ = key;
        v
    }
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let mr = ModeRegisters::new(&cfg);
        let mode = mr.mode().unwrap_or(Mode { org: Org::B16, ckr: 2, dvfsc: 0, wecc: false, recc: false });
        let tm = Timings::resolve(&cfg, &mode).unwrap_or_else(|_| {
            Timings::resolve(&cfg, &Mode { org: Org::B16, ckr: 2, dvfsc: 0, wecc: false, recc: false }).expect("base table")
        });
        let lat = mr::latency(&mr, &cfg, &mode).unwrap_or(Latency { wl: 4, rl: 6, nrbtp: 0, nwr: 5 });
        let tck = cfg.tck_ps;
        let mem = Memory::new(cfg.options.uninit);
        Device {
            cfg,
            tm,
            mr,
            lat,
            mode,
            mem,
            viol: vec![],
            fatal: None,
            trace: None,
            now: 0,
            cycle: 0,
            ck_hi: None,
            t_rise: None,
            t_fall: None,
            tck_meas: tck,
            edges: 0,
            r1: None,
            pde_wait: None,
            pm: Pm::Reset,
            t_reset_fall: 0,
            t_reset_rise: 0,
            cs_last_hi_t: None,
            first_cs_hi: None,
            clk_edges_since_reset: 0,
            init_done: false,
            prev_reset_hi: false,
            cs_prev: None,
            banks: [Bank::new(); 16],
            pend_act: None,
            act_hist: Default::default(),
            last_act1: None,
            last_rd: None,
            last_wr: None,
            last_pre: None,
            all_busy_until: 0,
            all_busy_rule: Rule::tRFCab,
            pbr_last: None,
            pbr2act_until: [0; 2],
            synced: false,
            sync_until: None,
            sync_wr: false,
            ws_next: None,
            wsoff_cy: None,
            cas_fs_cy: None,
            pending_b3: false,
            pending_dc: None,
            last_cmd: None,
            prev_cmd: None,
            wcksus: None,
            st_copy: [0; 3],
            mrw1: None,
            mrw_done_cy: None,
            mrr_cy: None,
            fsp_busy_until: 0,
            combo_checked: false,
            ref_start_t: 0,
            ref_units: 0,
            ref_pb_cnt: 0,
            pd_entry_t: 0,
            sre_t: 0,
            clk_restart_t: None,
            pd_cs_hi_t: None,
            pd_exit_t: None,
            pd_from: Pm::Normal,
            sr_entry_cy: 0,
            sr_exit_cy: None,
            sr_needs_ref: false,
            dsm_entry_t: 0,
            dsm_exit_t: None,
            last_cmd_cy: None,
            last_cmd_valid_cy: 0,
            last_mrw_cy: None,
            last_zq_cy: None,
            zq_started: None,
            zq_latch_done: None,
            zq_reset_cy: None,
            last_osc_cy: None,
            rd: vec![],
            wr: vec![],
            wck_prev: [None; 2],
            wck_last_rise: [None; 2],
            wck_edge_t: [None; 2],
            fifo: Fifo::default(),
            out: PinsOut::default(),
            ecc_err: 0,
            ecc_sbe: 0,
            cbt: None,
            lvl_out: [None; 2],
            lvl_entry_t: None,
            lvl: Default::default(),
            cbt_exit_cy: None,
            prev_cmd_cy: None,
            odt: Default::default(),
        }
    }

    // ---------------------------------------------------------------- accessors
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        &self.tm
    }
    pub fn latency(&self) -> &Latency {
        &self.lat
    }
    pub fn mode(&self) -> &Mode {
        &self.mode
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn mode_registers_mut(&mut self) -> &mut ModeRegisters {
        &mut self.mr
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    pub fn violations(&self) -> &[Violation] {
        &self.viol
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn outputs(&self) -> PinsOut {
        self.out
    }
    pub fn cycle(&self) -> u64 {
        self.cycle
    }
    pub fn pm(&self) -> Pm {
        self.pm
    }
    pub fn synced(&self) -> bool {
        self.synced
    }
    pub fn tck_ps(&self) -> u64 {
        self.tck_meas
    }
    pub fn bank_state(&self, bank: usize) -> BankState {
        self.banks[bank].st
    }
    pub fn bank_row(&self, bank: usize) -> u32 {
        self.banks[bank].row
    }
    pub fn raa(&self, bank: usize) -> u32 {
        self.banks[bank].raa
    }
    /// (write data copy hit groups, write X writes, read data copy hit groups) since reset.
    pub fn copy_stats(&self) -> (u32, u32, u32) {
        (self.st_copy[0], self.st_copy[1], self.st_copy[2])
    }

    pub fn ecc_errors(&self) -> (u32, u32) {
        (self.ecc_sbe, self.ecc_err)
    }
    pub fn enable_trace(&mut self) {
        self.trace = Some(vec![]);
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }
    /// Time (ps) from which the refresh debt is counted (end of initialization / last self refresh exit).
    pub fn ref_start_ps(&self) -> u64 {
        self.ref_start_t
    }
    pub fn kind(&self) -> Kind {
        self.cfg.kind
    }
    pub fn width(&self) -> Width {
        self.cfg.width
    }

    pub(crate) fn tr(&mut self, s: impl FnOnce() -> String) {
        if let Some(t) = self.trace.as_mut() {
            t.push(s());
        }
    }

    // ---------------------------------------------------------------- violation log
    pub(crate) fn v(&mut self, rule: Rule, cmd: Option<&'static str>, bank: Option<u32>, detail: String) {
        let v = Violation { rule, t_ps: self.now, cycle: self.cycle, command: cmd, bank, detail, src: rule.src() };
        match self.cfg.options.check {
            CheckMode::Panic => panic!("{v}"),
            CheckMode::Strict => {
                if self.fatal.is_none() {
                    self.fatal = Some(v.clone());
                }
            }
            CheckMode::Report => {}
        }
        self.viol.push(v);
    }

    /// `cy - since >= need`? (since = None: no earlier event). Reports `rule` otherwise.
    pub(crate) fn chk(&mut self, rule: Rule, since: Option<u64>, need: u64, cmd: &'static str, bank: Option<u32>, what: &str) -> bool {
        let need = lim(rule, need);
        if let Some(s) = since {
            let d = self.cycle.saturating_sub(s);
            if d < need {
                self.v(rule, Some(cmd), bank, format!("{what}: {d} nCK since the earlier command, need {need}"));
                return false;
            }
        }
        true
    }

    // ---------------------------------------------------------------- mode
    /// Re-resolve the mode, the timing table and the latencies after a mode register change.
    pub(crate) fn remode(&mut self) {
        let Some(m) = self.mr.mode() else {
            self.v(Rule::MR_reserved, None, None, "MR3 OP[4:3] = 11B (reserved bank architecture)".into());
            return;
        };
        let mut cfg = self.cfg.clone();
        cfg.tck_ps = self.tck_meas;
        self.mode = m;
        match Timings::resolve(&cfg, &m) {
            Ok(t) => self.tm = t,
            Err(e) => {
                self.v(Rule::MR_combination, None, None, e);
                let mut b = m;
                b.wecc = false;
                b.dvfsc = 0;
                if let Ok(t) = Timings::resolve(&cfg, &b) {
                    self.tm = t;
                }
            }
        }
        match mr::latency(&self.mr, &cfg, &m) {
            Ok(l) => self.lat = l,
            Err(e) => self.v(Rule::MR_latency, None, None, e),
        }
        self.combo_checked = false;
    }

    pub(crate) fn nck(&self, name: &str) -> u64 {
        self.tm.nck(name)
    }

    pub(crate) fn reset_state(&mut self) {
        let cfg = self.cfg.clone();
        self.mr = ModeRegisters::new(&cfg);
        self.mem = std::mem::take(&mut self.mem);
        self.banks = [Bank::new(); 16];
        self.pend_act = None;
        self.act_hist.clear();
        self.last_act1 = None;
        self.last_rd = None;
        self.last_wr = None;
        self.last_pre = None;
        self.all_busy_until = 0;
        self.pbr_last = None;
        self.pbr2act_until = [0; 2];
        self.synced = false;
        self.sync_until = None;
        self.ws_next = None;
        self.wsoff_cy = None;
        self.cas_fs_cy = None;
        self.pending_b3 = false;
        self.pending_dc = None;
        self.last_cmd = None;
        self.prev_cmd = None;
        self.wcksus = None;
        self.mrw1 = None;
        self.mrw_done_cy = None;
        self.mrr_cy = None;
        self.fsp_busy_until = 0;
        self.rd.clear();
        self.wr.clear();
        self.cbt = None;
        self.lvl_out = [None; 2];
        self.lvl_entry_t = None;
        self.ref_units = 0;
        self.ref_pb_cnt = 0;
        self.sr_needs_ref = false;
        self.sr_exit_cy = None;
        self.last_cmd_cy = None;
        self.last_cmd_valid_cy = 0;
        self.last_mrw_cy = None;
        self.zq_started = None;
        self.zq_latch_done = None;
        self.zq_reset_cy = None;
        self.fifo = Fifo::default();
        self.init_done = false;
        self.first_cs_hi = None;
        self.clk_edges_since_reset = 0;
        self.pde_wait = None;
        self.odt = Default::default();
        self.out = PinsOut::default();
        self.remode();
    }

    // ---------------------------------------------------------------- the pin interface
    /// Evaluate the device at time `t_ps` with the pin values `p`. Returns the output pins.
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if t_ps < self.now {
            panic!("lpddr5: time went backwards: {} < {}", t_ps, self.now);
        }
        self.now = t_ps;
        // RESET_n
        match p.reset_n.level() {
            Some(false) => {
                if self.pm != Pm::Reset {
                    self.pm = Pm::Reset;
                    self.t_reset_fall = t_ps;
                    self.reset_state();
                }
                if p.cs.level() == Some(true) {
                    self.cs_last_hi_t = Some(t_ps);
                }
                self.prev_reset_hi = false;
                self.out = PinsOut::default();
                self.cs_prev = p.cs.level();
                return self.out;
            }
            Some(true) => {
                if !self.prev_reset_hi {
                    self.on_reset_rise(t_ps, p);
                }
                self.prev_reset_hi = true;
            }
            None => {
                if self.pm != Pm::Reset {
                    self.v(Rule::X_cmd, None, None, "RESET_n is X / Z".into());
                }
                return self.out;
            }
        }
        // power-down: CS is asynchronous
        self.cs_async(t_ps, p);
        // clock
        let ck = match (p.ck_t.level(), p.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        if let Some(hi) = ck {
            if self.ck_hi != Some(hi) {
                let first = self.ck_hi.is_none();
                self.ck_hi = Some(hi);
                if hi {
                    self.on_rising(t_ps, p, first);
                } else if !first {
                    self.on_falling(t_ps, p);
                } else {
                    self.t_fall = Some(t_ps);
                }
            }
        }
        // WCK
        self.wck_events(t_ps, p);
        // data path progress
        self.settle(t_ps, p);
        self.cs_prev = p.cs.level();
        self.drive(t_ps, p)
    }

    fn on_reset_rise(&mut self, t: u64, p: &PinsIn) {
        let first_power = self.t_reset_rise == 0 && !self.init_done && self.first_cs_hi.is_none();
        let low_for = t.saturating_sub(self.t_reset_fall);
        let o = self.cfg.options.clone();
        if first_power {
            let need = lit("tINIT1", self.tm_ps("tINIT1") / o.init_div.max(1));
            if low_for < need {
                self.v(Rule::tINIT1, None, None, format!("RESET_n low for {low_for} ps, need {need} ps"));
            }
        } else {
            let need = lit("tPW_RESET", self.tm_ps("tPW_RESET"));
            if low_for < need {
                self.v(Rule::tPW_RESET, None, None, format!("RESET_n low for {low_for} ps, need {need} ps"));
            }
        }
        // tINIT2: CS low >= 10 ns before RESET_n high
        let need2 = lit("tINIT2", self.tm_ps("tINIT2"));
        if p.cs.level() == Some(true) {
            self.v(Rule::tINIT2, None, None, "CS high at the RESET_n rising edge".into());
        } else if let Some(h) = self.cs_last_hi_t {
            if h > self.t_reset_fall && t.saturating_sub(h) < need2 {
                self.v(Rule::tINIT2, None, None, format!("CS low for {} ps before RESET_n high, need {need2} ps", t.saturating_sub(h)));
            }
        }
        self.t_reset_rise = t;
        self.pm = Pm::Init;
        self.clk_edges_since_reset = 0;
        self.first_cs_hi = None;
        self.ref_start_t = t;
    }

    pub(crate) fn tm_ps(&self, name: &str) -> u64 {
        for (n, l) in crate::generated::MISC {
            if *n == name {
                return l.ps.max(0) as u64;
            }
        }
        0
    }

    pub(crate) fn tm_ps_max(&self, name: &str) -> u64 {
        for (n, l) in crate::generated::MISC_MAX {
            if *n == name {
                return l.ps.max(0) as u64;
            }
        }
        0
    }

    fn on_rising(&mut self, t: u64, p: &PinsIn, first: bool) {
        // clock period / duty checks
        if let Some(prev) = self.t_rise {
            let per = t - prev;
            // a gap of more than four clock periods is a clock stop (power down, self refresh): the period is not a clock period
            if per <= 4 * self.cfg.tck_ps {
                self.edges += 1;
                if self.edges >= 2 {
                    self.tck_meas = per;
                    // a new clock frequency (frequency set point switch): resolve the timings and latencies again
                    if self.init_done && self.tm.tck_ps.abs_diff(per) * 100 > per {
                        self.remode();
                    }
                }
                if self.init_done {
                    self.check_clock(per, t);
                }
            } else if self.cfg.options.clock_stop && self.init_done {
                self.clock_restart(prev, t);
            }
        }
        if let Some(f) = self.t_fall {
            if self.t_rise.is_some() && self.init_done {
                let low = t - f;
                self.check_duty(low, "tCL(abs)", t);
            }
        }
        let _ = first;
        self.t_rise = Some(t);
        self.cycle += 1;
        self.clk_edges_since_reset += 1;
        self.on_rising_edge(t, p);
    }

    fn on_falling(&mut self, t: u64, p: &PinsIn) {
        if let Some(r) = self.t_rise {
            if self.init_done {
                self.check_duty(t - r, "tCH(abs)", t);
            }
        }
        self.t_fall = Some(t);
        self.on_falling_edge(t, p);
    }

    /// A clock stop of the self refresh / power-down states ended: the edge `t` follows the last edge `stopped_at` by more than four clock periods.
    /// The clock must have been valid for max(5 ns, 3 nCK) after SRE (tSRECK) and after PDE (tCSLCK) before it stopped (§7.5.4.4 Table 242, §7.5.7.4
    /// Table 245; "clock stop is inhibited during tCSLCK"). The restart edge is remembered for tCKSSR (SRX) and tCKCSH (CS high at power-down exit).
    fn clock_restart(&mut self, stopped_at: u64, t: u64) {
        let tck = self.tck_meas.max(1);
        let sr = matches!(self.pm, Pm::SelfRefresh | Pm::SelfRefreshPd);
        let pd = matches!(self.pm, Pm::PowerDown | Pm::SelfRefreshPd);
        if sr {
            let need = lim(Rule::tSRECK, self.tm_ps("tSRECK").max(3 * tck));
            if stopped_at.saturating_sub(self.sre_t) < need {
                self.v(Rule::tSRECK, None, None, format!("clock stopped {} ps after SRE, tSRECK = {need} ps", stopped_at.saturating_sub(self.sre_t)));
            }
        }
        if pd {
            let need = lim(Rule::tCSLCK, self.tm_ps("tCSLCK").max(3 * tck));
            if stopped_at.saturating_sub(self.pd_entry_t) < need {
                self.v(Rule::tCSLCK, None, None, format!("clock stopped {} ps after PDE, tCSLCK = {need} ps", stopped_at.saturating_sub(self.pd_entry_t)));
            }
        }
        self.clk_restart_t = Some(t);
    }

    fn check_clock(&mut self, per: u64, _t: u64) {
        let min = self.min_tck_ps();
        if per < lit("tCK_avg", min) {
            self.v(Rule::tCK_avg, None, None, format!("CK period {per} ps below tCK(abs) min {min} ps"));
        }
    }

    fn check_duty(&mut self, w: u64, which: &str, _t: u64) {
        let tck = self.min_tck_ps();
        // 0.43 tCK(avg) (Tables 453-457)
        let lo = tck * lit("duty_pct", 43) / 100;
        if w < lo {
            let r = if which == "tCH(abs)" { Rule::tCH_abs } else { Rule::tCL_abs };
            self.v(r, None, None, format!("{which} = {w} ps below 0.43 tCK = {lo} ps"));
        }
    }

    /// tCK(abs) floor of the speed grade: the CK frequency is the data rate / 8 (Tables 453-457), 0.1 percent tolerance of the printed rates.
    pub(crate) fn min_tck_ps(&self) -> u64 {
        ps_floor_for_grade(self.cfg.grade_mbps)
    }

    /// Decode the pair (R1, F1) at the falling edge and execute.
    fn on_falling_edge(&mut self, t: u64, p: &PinsIn) {
        let Some((cs, ca1, cy)) = self.r1.take() else { return };
        if self.cbt_active() {
            self.cbt_sample(t, p, false);
            return;
        }
        if cs.level() == Some(false) {
            self.des_cycle();
            let _ = t;
            return;
        }
        if cs.level().is_none() {
            if self.init_done || self.pm != Pm::Init {
                self.v(Rule::X_cmd, None, None, "CS is X / Z at the rising edge".into());
            }
            return;
        }
        let f1 = p.ca;
        let unk = ca1.unk | f1.unk;
        let r1v = ca1.val as u8 & 0x7f;
        let f1v = f1.val as u8 & 0x7f;
        let is_nop_pde = r1v == 0 || r1v == 0x40;
        if (ca1.unk != 0) || (!is_nop_pde && f1.unk != 0) {
            let _ = unk;
            self.v(Rule::X_cmd, None, None, format!("CA[6:0] has X / Z bits (R1 {:07b}/{:07b}, F1 {:07b}/{:07b})", ca1.val, ca1.unk, f1.val, f1.unk));
            return;
        }
        let _ = cy;
        self.prev_cmd_cy = self.last_cmd_cy;
        match command::decode(true, r1v, f1v, self.mode.org) {
            Ok(c) => self.execute(c, t, r1v, f1v),
            Err(command::DecodeError::Illegal(e)) => {
                self.v(Rule::CMD_illegal, None, None, e);
            }
            Err(command::DecodeError::CasOperands) => {
                self.v(Rule::CMD_RFU, Some("CAS"), None, format!("CAS operands R1 {r1v:07b} F1 {f1v:07b} are not a Table 202 combination"));
            }
        }
    }

    fn on_rising_edge(&mut self, t: u64, p: &PinsIn) {
        // PDE: CS low at R2
        if let Some(c) = self.pde_wait.take() {
            if p.cs.level() == Some(false) {
                self.enter_pd(t, c);
            } else {
                self.v(Rule::CMD_illegal, Some("PDE"), None, "PDE (CS H, CA = 0x40 at R1) needs CS low at R2".into());
            }
        }
        if self.cbt_active() {
            self.cbt_sample(t, p, true);
        }
        let cs = p.cs;
        if cs.level() == Some(true) {
            self.cs_last_hi_t = Some(t);
        }
        if cs.level() == Some(true) && self.first_cs_hi.is_none() {
            self.first_cs_hi = Some((t, self.clk_edges_since_reset));
            self.on_first_cs(t);
        }
        self.r1 = Some((cs, p.ca, self.cycle));
        self.rising_housekeeping(t);
    }

}

fn ps_floor_for_grade(grade: u32) -> u64 {
    8_000_000u64 * 1000 / (grade as u64 * 1001)
}
