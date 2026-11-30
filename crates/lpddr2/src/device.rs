// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR2 device at the pins (docs/design/lpddr2.md LP1-LP7): `Device::eval(t_ps, &PinsIn) -> PinsOut`.
//!
//! Event driven: `eval` is called on every input change with the simulation time. The device detects the CK_t/CK_c and
//! DQS_t/DQS_c crossings itself, latches CS_n / CKE / CA at the rising crossing and the falling half of the CA word at the
//! falling crossing (the command is time-stamped by its rising edge), samples DQ / DM at the DQS crossings and checks setup /
//! hold against the change time of every pin. All limits are named [`Rule`]s resolved by [`Timings`]; every spacing check goes
//! through [`Device::need`] so the mutation hook (src/mutation.rs) reaches all of them.

use crate::burst;
use crate::command::Cmd;
use crate::config::{CheckMode, Config, Kind, ZqConn};
use crate::memory::Memory;
use crate::mr::{self, MrCheck, ModeRegisters};
use crate::mutation;
use crate::nvm::Overlay;
use crate::pins::{PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::Timings;
use std::collections::VecDeque;

const P_CS: usize = 10;
const P_CKE: usize = 11;
const P_DQ: usize = 12;
const P_DM: usize = 44;
const NP: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    PowerOn,
    Resetting,
    Normal,
}

/// The CKE-defined state of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pwr {
    On,
    PowerDown,
    SelfRefresh,
    DeepPowerDown,
}

/// State of one bank (SDRAM) or row buffer (NVM).
#[derive(Clone, Debug)]
pub struct Bank {
    pub open: bool,
    pub row: u32,
    act_c: Option<u64>,
    act_t: u64,
    pre_start: Option<u64>,
    pre_all: bool,
    pre_ready: u64,
    pre_rule: Rule,
    ap: bool,
    refpb_c: Option<u64>,
    tras_flag: bool,
    // NVM
    rab: u32,
    preact_c: Option<u64>,
    act_ready: u64,
    act_ready_rule: Rule,
    rdb: Vec<(u8, u8)>,
    rdb_base: u64,
}

impl Bank {
    fn new() -> Bank {
        Bank {
            open: false,
            row: 0,
            act_c: None,
            act_t: 0,
            pre_start: None,
            pre_all: false,
            pre_ready: 0,
            pre_rule: Rule::tRTP,
            ap: false,
            refpb_c: None,
            tras_flag: false,
            rab: 0,
            preact_c: None,
            act_ready: 0,
            act_ready_rule: Rule::tWRA,
            rdb: Vec::new(),
            rdb_base: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Gate {
    rule: Rule,
    since: u64,
    nck: u32,
}

#[derive(Clone, Copy, Debug)]
struct Pend {
    t: u64,
    rise: u16,
    ok: bool,
}

#[derive(Clone, Debug)]
struct RdBurst {
    c: u64,
    /// Edge index of beat 0.
    start: u64,
    bl: u32,
    bl_eff: u32,
    bank: usize,
    row: u32,
    col: u32,
    interleaved: bool,
    wrap: bool,
    nvm_base: u64,
    /// MRR data: (register value, known) else a memory read.
    mrr: Option<MrrData>,
    bad: bool,
}

#[derive(Clone, Copy, Debug)]
enum MrrData {
    Val(u8),
    Undef,
    Pattern([u8; 4]),
}

#[derive(Clone, Debug)]
struct WrBurst {
    id: u64,
    c: u64,
    t_rise: u64,
    bank: usize,
    row: u32,
    col: u32,
    bl: u32,
    bl_eff: u32,
    interleaved: bool,
    wrap: bool,
    nvm_base: u64,
    started: [bool; 4],
    done: [bool; 4],
    bad: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Lane {
    st: Option<bool>,
    low_since: u64,
    last_rise: u64,
    last_fall: u64,
    cur: Option<u64>,
    beat: u32,
    last_end: Option<u64>,
    /// Last data byte written: memory address (for turning it unknown on a hold violation).
    last_addr: Option<u64>,
}

/// An LPDDR2 component at the pins.
pub struct Device {
    cfg: Config,
    tim: Timings,
    tim_d: Timings,
    pristine: Timings,
    pristine_d: Timings,
    banks: Vec<Bank>,
    mem: Memory,
    ow: Option<Overlay>,
    mr: ModeRegisters,
    // --- time and clock
    t: u64,
    t_start: Option<u64>,
    ck: Option<bool>,
    t_rise: u64,
    t_fall: u64,
    cycle: u64,
    edge: u64,
    prev_period: u64,
    have_rise: bool,
    stable: u32,
    // --- pins
    prev: PinsIn,
    chg: [u64; NP],
    hold_until: [u64; NP],
    sampled: [bool; NP],
    pend: Option<Pend>,
    // --- modes
    mode: Mode,
    pwr: Pwr,
    cke_prev: bool,
    cke_hi_since: u64,
    entry_c: u64,
    entry_t: u64,
    entry_active: bool,
    t_cke_hi0: Option<u64>,
    t_reset: u64,
    dai_end: u64,
    first_edge_c: Option<u64>,
    gates: Vec<Gate>,
    // --- bursts
    rd: Vec<RdBurst>,
    wr: Vec<WrBurst>,
    next_wr_id: u64,
    wr_bank: std::collections::HashMap<u64, usize>,
    lane: [Lane; 4],
    lrd: Option<(u64, u32, bool)>,
    lwr: Option<(u64, u32, bool)>,
    last_is_read: bool,
    last_cmd_c: u64,
    last_act_c: Option<u64>,
    faw: VecDeque<u64>,
    refpb_counter: usize,
    dqs_falls: Vec<u64>,
    // --- refresh
    ref_log: VecDeque<(u64, u32)>,
    ref_units: u32,
    refab_log: VecDeque<u64>,
    refresh_since_sr: bool,
    sr_log: VecDeque<(u64, u64)>,
    t_ready: Option<u64>,
    refw_flag: bool,
    // --- misc
    temp_c: i32,
    zq_done: bool,
    last_rd_cmd_c: u64,
    last_wr_cmd_c: u64,
    last_mrr_c: u64,
    last_mrw_c: u64,
    violations: Vec<Violation>,
    n_violations: u64,
    fatal: Option<Violation>,
    out: PinsOut,
    last_edge_out: u64,
    /// The strobe pins carry the device's own (delayed) read output until this time: edges seen then are not write strobes.
    echo_until: u64,
    pub trace: Vec<String>,
    trace_on: bool,
    pub ignored_array_writes: u64,
}

fn ck_state(p: &PinsIn) -> Option<bool> {
    match (p.ck_t.level(), p.ck_c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}

fn temp_code(t: i32) -> u8 {
    match t {
        ..=-26 => 0,
        -25..=-1 => 1,
        0..=44 => 2,
        45..=85 => 3,
        86..=95 => 5,
        96..=105 => 6,
        _ => 7,
    }
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tim = Timings::resolve(&cfg, false, true);
        let tim_d = Timings::resolve(&cfg, true, true);
        let pristine = Timings::resolve(&cfg, false, false);
        let pristine_d = Timings::resolve(&cfg, true, false);
        let banks = (0..cfg.geo.banks).map(|_| Bank::new()).collect();
        let (mem_uninit, ow) = match cfg.kind {
            Kind::Nvm => (cfg.opt.nvm.virgin, Some(Overlay::new(&cfg.opt.nvm))),
            _ => (cfg.opt.uninit, None),
        };
        let temp_c = cfg.opt.temp_c;
        let mr = ModeRegisters::reset(temp_code(temp_c));
        Device {
            tim,
            tim_d,
            pristine,
            pristine_d,
            banks,
            mem: Memory::new(mem_uninit),
            ow,
            mr,
            t: 0,
            t_start: None,
            ck: None,
            t_rise: 0,
            t_fall: 0,
            cycle: 0,
            edge: 0,
            prev_period: 0,
            have_rise: false,
            stable: 0,
            prev: PinsIn::default(),
            chg: [0; NP],
            hold_until: [0; NP],
            sampled: [false; NP],
            pend: None,
            mode: Mode::PowerOn,
            pwr: Pwr::On,
            cke_prev: false,
            cke_hi_since: 0,
            entry_c: 0,
            entry_t: 0,
            entry_active: false,
            t_cke_hi0: None,
            t_reset: 0,
            dai_end: 0,
            first_edge_c: None,
            gates: Vec::new(),
            rd: Vec::new(),
            wr: Vec::new(),
            next_wr_id: 0,
            wr_bank: std::collections::HashMap::new(),
            lane: [Lane::default(); 4],
            lrd: None,
            lwr: None,
            last_is_read: true,
            last_cmd_c: 0,
            last_act_c: None,
            faw: VecDeque::new(),
            refpb_counter: 0,
            dqs_falls: Vec::new(),
            ref_log: VecDeque::new(),
            ref_units: 0,
            refab_log: VecDeque::new(),
            refresh_since_sr: true,
            sr_log: VecDeque::new(),
            t_ready: None,
            refw_flag: false,
            temp_c,
            zq_done: false,
            last_rd_cmd_c: 0,
            last_wr_cmd_c: 0,
            last_mrr_c: 0,
            last_mrw_c: 0,
            violations: Vec::new(),
            n_violations: 0,
            fatal: None,
            out: PinsOut::default(),
            last_edge_out: u64::MAX,
            echo_until: 0,
            trace: Vec::new(),
            trace_on: false,
            ignored_array_writes: 0,
            cfg,
        }
    }

    // ------------------------------------------------------------------ public accessors
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    /// The pristine (never mutated) limits for the current MR4 de-rating state.
    pub fn timings(&self) -> &Timings {
        if self.derating() { &self.pristine_d } else { &self.pristine }
    }
    pub fn mode_registers(&self) -> &ModeRegisters {
        &self.mr
    }
    pub fn memory(&self) -> &Memory {
        &self.mem
    }
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    pub fn overlay(&self) -> Option<&Overlay> {
        self.ow.as_ref()
    }
    pub fn power_state(&self) -> Pwr {
        self.pwr
    }
    /// The first violation in `CheckMode::Strict`.
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.violations)
    }
    pub fn violation_count(&self) -> u64 {
        self.n_violations
    }
    pub fn cycle(&self) -> u64 {
        self.cycle
    }
    pub fn enable_trace(&mut self) {
        self.trace_on = true;
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.trace)
    }
    /// Device Auto-Initialization is complete and the device is in the Idle state.
    pub fn ready(&self) -> bool {
        self.mode == Mode::Normal
    }
    pub fn bank_open(&self, b: usize) -> bool {
        self.banks[b].open
    }
    /// Case temperature in degrees C (MR4 follows it; the update flag is set when the code changes).
    pub fn set_temperature_c(&mut self, t: i32) {
        self.temp_c = t;
        let code = temp_code(t);
        if code != self.mr.mr4_code {
            self.mr.mr4_code = code;
            self.mr.mr4_tuf = true;
        }
    }

    // ------------------------------------------------------------------ internals
    fn derating(&self) -> bool {
        self.mr.mr4_code == 6
    }
    fn tm(&self) -> &Timings {
        if self.derating() { &self.tim_d } else { &self.tim }
    }
    fn viol(&mut self, rule: Rule, msg: String) {
        let v = Violation { rule, t_ps: self.t, cycle: self.cycle, msg };
        self.n_violations += 1;
        if self.cfg.opt.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = Some(v.clone());
        }
        if self.trace_on {
            self.trace.push(format!("VIOLATION {v}"));
        }
        self.violations.push(v);
    }
    fn tr(&mut self, s: String) {
        if self.trace_on {
            let l = format!("[c{} t{}] {}", self.cycle, self.t, s);
            self.trace.push(l);
        }
    }

    /// The single funnel of every clock spacing limit: `cycle - since >= nck` (mutation hook included).
    fn need(&mut self, rule: Rule, since: u64, nck: u32, what: &str) -> bool {
        let lim = nck as i64 + mutation::rule_delta(rule.name());
        let have = self.cycle as i64 - since as i64;
        if have < lim {
            self.viol(rule, format!("{what}: {have} clocks, need {lim}"));
            return false;
        }
        true
    }
    /// A limit in ps from `since_t`.
    fn need_ps(&mut self, rule: Rule, since_t: u64, ps: u64, what: &str) -> bool {
        let lim = ps as i64 + mutation::rule_delta(rule.name());
        let have = self.t as i64 - since_t as i64;
        if have < lim {
            self.viol(rule, format!("{what}: {have} ps, need {lim} ps"));
            return false;
        }
        true
    }

    fn rl_wl(&self) -> (u32, u32) {
        self.mr.rl_wl().unwrap_or((3, 1))
    }
    fn bl(&self) -> u32 {
        self.mr.bl().unwrap_or(4)
    }
    fn nbanks(&self) -> usize {
        self.cfg.geo.banks as usize
    }
    /// RU(tDQSCKmax / tCK) at the clock period in use: the slow boot clock (3.4.1) while it runs, else the operating tCK.
    fn ru_dqsck(&self) -> u32 {
        let tck = self.tm().tck_ps as u64;
        let per = if self.prev_period > 4 * tck { self.prev_period } else { tck };
        self.tm().tdqsck_max_ps.div_ceil(per) as u32
    }

    // ------------------------------------------------------------------ pin tracking
    fn pin_change(&mut self, pin: usize, rule_hold: Rule, ipw_rule: Rule, ipw_ps: u64) {
        let t = self.t;
        if t < self.hold_until[pin] {
            self.viol(rule_hold, format!("pin {pin} changed {} ps after its sampling edge", t as i64 - (self.hold_until[pin] as i64 - self.hold_ps(rule_hold) as i64)));
            if (P_DQ..P_DM + 4).contains(&pin) {
                let lane = if pin < P_DM { (pin - P_DQ) / 8 } else { pin - P_DM };
                if let Some(a) = self.lane[lane].last_addr {
                    self.mem.lose(a);
                }
            }
        }
        if self.sampled[pin] && t - self.chg[pin] < ipw_ps {
            self.viol(ipw_rule, format!("pin {pin}: pulse of {} ps, need {ipw_ps} ps", t - self.chg[pin]));
        }
        self.sampled[pin] = false;
        self.chg[pin] = t;
    }

    fn hold_ps(&self, rule: Rule) -> u64 {
        let boot = self.mode != Mode::Normal;
        let tm = self.tm();
        match rule {
            Rule::tIH => if boot { tm.tih_boot_ps } else { tm.tih_ps },
            Rule::tIHCKE => if boot { tm.tihcke_boot_ps } else { tm.tihcke_ps },
            Rule::tDH => tm.tdh_ps,
            _ => 0,
        }
    }

    fn track(&mut self, p: &PinsIn) {
        let pr = self.prev;
        let (tipw, tdipw) = (self.tm().tipw_ps, self.tm().tdipw_ps);
        let mut m = pr.ca.diff(&p.ca, 0x3FF);
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            self.pin_change(i, Rule::tIH, Rule::tIPW, tipw);
        }
        if pr.cs_n.diff(&p.cs_n, 1) != 0 {
            self.pin_change(P_CS, Rule::tIH, Rule::tIPW, tipw);
        }
        if pr.cke.diff(&p.cke, 1) != 0 {
            self.pin_change(P_CKE, Rule::tIHCKE, Rule::tIPW, tipw);
        }
        let bits = self.cfg.width.bits();
        let mask = if bits >= 32 { u32::MAX } else { (1u32 << bits) - 1 };
        let mut m = pr.dq.diff(&p.dq, mask);
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            self.pin_change(P_DQ + i, Rule::tDH, Rule::tDIPW, tdipw);
        }
        let mut m = pr.dm.diff(&p.dm, (1u32 << self.cfg.width.lanes()) - 1);
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            self.pin_change(P_DM + i, Rule::tDH, Rule::tDIPW, tdipw);
        }
    }

    /// Setup check of `pin` against the sampling edge now: the pin must have been stable for `lim` ps.
    fn setup(&mut self, pin: usize, rule: Rule, lim: u64) {
        let lim_m = lim as i64 + mutation::rule_delta(rule.name());
        let stable = self.t as i64 - self.chg[pin] as i64;
        if stable < lim_m {
            self.viol(rule, format!("pin {pin} stable {stable} ps before the sampling edge, need {lim_m} ps"));
        }
    }
    /// The hold window of `pin` after the sampling edge now (`rule` names the limit for the mutation hook).
    fn arm_hold(&mut self, pin: usize, lim: u64, rule: Rule) {
        self.hold_until[pin] = (self.t as i64 + lim as i64 + mutation::rule_delta(rule.name())).max(0) as u64;
        self.sampled[pin] = true;
    }

    // ------------------------------------------------------------------ eval
    /// Evaluate the device at simulation time `t_ps` (ps) with the input pins `p`; returns the output pins.
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if self.t_start.is_none() {
            self.t_start = Some(t_ps);
            self.prev = *p;
            self.chg = [t_ps; NP];
            self.hold_until = [0; NP];
        }
        self.t = t_ps;
        if let Some(ow) = self.ow.as_mut() {
            ow.tick(t_ps, &mut self.mem);
        }
        if self.mode == Mode::Resetting && t_ps >= self.dai_end {
            self.mode = Mode::Normal;
            self.t_ready = Some(t_ps);
            self.ref_log.clear();
            self.ref_units = 0;
            self.refab_log.clear();
            self.tr("Device Auto-Initialization complete".into());
        }
        self.track(p);
        // CK crossing
        if let Some(st) = ck_state(p)
            && self.ck != Some(st)
        {
            let first = self.ck.is_none();
            self.ck = Some(st);
            if !first {
                if st { self.on_rise(p) } else { self.on_fall(p) }
            } else if st {
                // power-on in the high phase: counted as a rising edge without sampling
                self.t_rise = t_ps;
            }
        }
        self.dqs(p);
        self.prev = *p;
        self.out
    }

    // ------------------------------------------------------------------ clock edges
    fn on_rise(&mut self, p: &PinsIn) {
        let t = self.t;
        self.cycle += 1;
        self.edge += 1;
        let c = self.cycle;
        // clock quality
        if self.have_rise {
            let period = t - self.t_rise;
            let (abs_min, ru) = (self.tm().tck_abs_min_ps, mutation::rule_delta("tCK(abs)"));
            if (period as i64) < abs_min as i64 + ru {
                self.viol(Rule::tCK_abs, format!("period {period} ps < tCK(abs)min {abs_min} ps"));
            }
            if self.t_fall > self.t_rise {
                let hi = self.t_fall - self.t_rise;
                let lo = t - self.t_fall;
                let tck = self.tm().tck_ps as u64;
                // the boot clock (tCKb) is judged against its own period
                let min_pulse = if (self.tm().tckb_min_ps..=self.tm().tckb_max_ps).contains(&period) { self.tm().tch_abs_min_ps.min(period * 43 / 100) } else { self.tm().tch_abs_min_ps };
                if hi < min_pulse {
                    self.viol(Rule::tCH_abs, format!("high pulse {hi} ps < {min_pulse} ps"));
                }
                if lo < min_pulse {
                    self.viol(Rule::tCL_abs, format!("low pulse {lo} ps < {min_pulse} ps"));
                }
                // the slow boot clock (tCKb) is not judged by the operating clock's duty cycle
                let (bmin, bmax) = (self.tm().tckb_min_ps, self.tm().tckb_max_ps);
                let slow = |p: u64| (bmin..=bmax).contains(&p) && p * 2 > tck * 3;
                let boot_like = slow(period) || slow(self.prev_period) || slow(2 * hi) || slow(2 * lo);
                if self.mode == Mode::Normal && period < 4 * tck && !boot_like {
                    let max = self.tm().tch_abs_max_ps * period / tck.max(1);
                    if hi > max {
                        self.viol(Rule::tCH_abs, format!("high pulse {hi} ps > {max} ps"));
                    }
                    if lo > max {
                        self.viol(Rule::tCL_abs, format!("low pulse {lo} ps > {max} ps"));
                    }
                }
            }
            // a constant boot clock (tCKb, 3.4.1) counts as stable like the operating clock
            let (bmin, bmax) = (self.tm().tckb_min_ps, self.tm().tckb_max_ps);
            let steady_boot = (bmin..=bmax).contains(&period) && period.abs_diff(self.prev_period) * 50 <= period;
            if period > 4 * self.tm().tck_ps as u64 && !steady_boot {
                self.stable = 0;
            } else {
                self.stable += 1;
            }
            self.prev_period = period;
        }
        self.have_rise = true;
        self.t_rise = t;
        if self.first_edge_c.is_none() {
            self.first_edge_c = Some(c);
        }
        // deferred tDSS checks of the DQS falling edges since the last rising edge
        let dss = self.tm().tdss_ps as i64 + mutation::rule_delta("tDSS");
        let falls = std::mem::take(&mut self.dqs_falls);
        for f in falls {
            if (t as i64 - f as i64) < dss {
                self.viol(Rule::tDSS, format!("DQS falling edge {} ps before CK, need {dss} ps", t - f));
            }
        }
        // write bursts whose data never arrived expire
        let (wl, tck) = (self.rl_wl().1 as u64, self.tm().tck_ps as u64);
        self.wr.retain(|w| t <= w.t_rise + (wl + w.bl_eff as u64 / 2 + 6) * tck);
        // a bank with auto precharge is idle once the precharge has begun (5.9.3: tRP counts from there; tRC is checked at the Activate)
        let cyc = self.cycle;
        for bk in self.banks.iter_mut() {
            if bk.ap && bk.open && bk.pre_start.is_some_and(|ps| cyc >= ps) {
                bk.open = false;
                bk.ap = false;
            }
        }
        self.sample_ctl(p);
        self.refresh_accounting();
        self.drive_out();
    }

    fn on_fall(&mut self, p: &PinsIn) {
        let t = self.t;
        self.edge += 1;
        self.t_fall = t;
        if let Some(pd) = self.pend.take() {
            let boot = self.mode != Mode::Normal;
            let lim = if boot { self.tm().tis_boot_ps } else { self.tm().tis_ps };
            let hold = if boot { self.tm().tih_boot_ps } else { self.tm().tih_ps };
            if pd.ok {
                for i in 0..10 {
                    self.setup(i, Rule::tIS, lim);
                }
                for i in 0..10 {
                    self.arm_hold(i, hold, Rule::tIH);
                }
                if p.ca.unk & 0x3FF != 0 {
                    self.viol(Rule::x_on_pin, "X / Z on a CA pin at the falling edge of a command".into());
                } else {
                    let fall = p.ca.val as u16 & 0x3FF;
                    match Cmd::decode(self.cfg.kind, pd.rise, fall) {
                        Some(cmd) => {
                            let nv = self.n_violations;
                            self.exec(cmd, pd);
                            let _ = nv;
                        }
                        None => self.viol(Rule::bank_state, format!("undefined command encoding CA rise {:#05x}", pd.rise)),
                    }
                }
            }
        }
        self.drive_out();
    }

    // ------------------------------------------------------------------ CS_n / CKE sampling at the rising edge
    fn sample_ctl(&mut self, p: &PinsIn) {
        let c = self.cycle;
        let t = self.t;
        let boot = self.mode != Mode::Normal;
        let (ts, th, tsc, thc) = {
            let m = self.tm();
            if boot { (m.tis_boot_ps, m.tih_boot_ps, m.tiscke_boot_ps, m.tihcke_boot_ps) } else { (m.tis_ps, m.tih_ps, m.tiscke_ps, m.tihcke_ps) }
        };
        self.setup(P_CKE, Rule::tISCKE, tsc);
        self.setup(P_CS, Rule::tIS, ts);
        self.arm_hold(P_CKE, thc, Rule::tIHCKE);
        self.arm_hold(P_CS, th, Rule::tIH);
        let cke = p.cke.level();
        let cs = p.cs_n.level();
        let (Some(cke), Some(cs)) = (cke, cs) else {
            self.viol(Rule::x_on_pin, "X / Z on CKE or CS_n at a rising edge".into());
            return;
        };
        let prev = self.cke_prev;
        self.cke_prev = cke;
        match (prev, cke) {
            (true, true) => {
                if self.pwr != Pwr::On {
                    self.pwr = Pwr::On;
                }
                if !cs {
                    let ok = if p.ca.unk & 0x3FF != 0 {
                        self.viol(Rule::x_on_pin, "X / Z on a CA pin at the rising edge of a command".into());
                        false
                    } else {
                        let lim = if boot { self.tm().tis_boot_ps } else { self.tm().tis_ps };
                        for i in 0..10 {
                            self.setup(i, Rule::tIS, lim);
                        }
                        for i in 0..10 {
                            self.arm_hold(i, th, Rule::tIH);
                        }
                        true
                    };
                    self.pend = Some(Pend { t, rise: (p.ca.val & 0x3FF) as u16, ok });
                }
            }
            (true, false) => self.cke_fall(cs, p),
            (false, false) => {
                if self.entry_active && c == self.entry_c + 1 && !cs {
                    // the cycle after an entry must be a NOP
                    let nop = p.ca.is_known(7) && (p.ca.val & 7) == 7;
                    if !nop {
                        self.viol(Rule::pd_nop, "a NOP must follow the power-down / self refresh / deep power-down entry".into());
                    }
                }
            }
            (false, true) => self.cke_rise(cs),
        }
        let _ = t;
    }

    fn all_idle_reason(&self, nvm_ok: bool) -> Option<String> {
        let c = self.cycle;
        for (i, b) in self.banks.iter().enumerate() {
            if b.open && !nvm_ok {
                return Some(format!("bank {i} is active"));
            }
            if let Some(ps) = b.pre_start
                && !b.open
                && (c as i64) < ps as i64 + self.tm().trppb as i64
                && self.cfg.kind != Kind::Nvm
            {
                return Some(format!("bank {i} is precharging"));
            }
        }
        if let Some(g) = self.gates.iter().find(|g| (c as i64) - (g.since as i64) < g.nck as i64) {
            return Some(format!("{} in progress", g.rule.name()));
        }
        if self.rd.iter().any(|r| r.start + r.bl_eff as u64 >= self.edge) || !self.wr.is_empty() {
            return Some("a data burst is in progress".into());
        }
        None
    }

    fn cke_fall(&mut self, cs: bool, p: &PinsIn) {
        let c = self.cycle;
        let t = self.t;
        let sdram = self.cfg.kind.is_sdram();
        self.need(Rule::tCKE, self.cke_hi_since, self.tm().tcke, "CKE high pulse");
        // which entry? (CS_n high or NVM: power down; CS_n low + CA0..2 pattern: self refresh / deep power down)
        let ca = (p.ca.val & 7) as u8;
        let mut target = Pwr::PowerDown;
        if !cs && sdram {
            if p.ca.unk & 7 != 0 {
                self.viol(Rule::x_on_pin, "X on CA0..CA2 of a CKE-falling command".into());
            } else if ca == 0b100 {
                target = Pwr::SelfRefresh;
            } else if ca == 0b011 {
                target = Pwr::DeepPowerDown;
            } else if ca != 0b111 {
                self.viol(Rule::bank_state, format!("CKE falling with command CA0..2 = {ca:03b} is not defined (Table 60)"));
            }
        }
        // timing of the entry
        let rl_wl = self.rl_wl();
        let (rl, wl) = rl_wl;
        let ru = self.ru_dqsck();
        // read in flight: CKE low >= RL + RU(tDQSCKmax) + BL/2 + 1 after the read command
        if let Some((rc, bl, _)) = self.lrd {
            let lim = rl + ru + bl / 2 + 1;
            self.need(Rule::pd_entry, rc, lim, "CKE low after a read");
        }
        if let Some((wc, bl, ap)) = self.lwr {
            let rec = if sdram { self.tm().twr } else { self.tm().twra };
            let lim = wl + 1 + bl / 2 + rec + if sdram && ap { 1 } else { 0 };
            self.need(Rule::pd_entry, wc, lim, "CKE low after a write");
        }
        if self.last_mrr_c != 0 {
            let lim = rl + ru + 2 + 1;
            self.need(Rule::pd_entry, self.last_mrr_c, lim, "CKE low after MRR");
        }
        if self.last_mrw_c != 0 {
            self.need(Rule::pd_entry, self.last_mrw_c, self.tm().tmrw, "CKE low after MRW");
        }
        for g in self.gates.clone() {
            if matches!(g.rule, Rule::tZQINIT | Rule::tZQCL | Rule::tZQCS | Rule::tZQRESET) {
                self.need(Rule::zq_state, g.since, g.nck, "CKE low during ZQ calibration");
            }
        }
        match target {
            Pwr::SelfRefresh => {
                if let Some(r) = self.all_idle_reason_sr() {
                    self.viol(Rule::sr_entry, format!("self refresh entry: {r}"));
                }
                if !self.refresh_since_sr {
                    self.viol(Rule::sr_reentry_refresh, "no refresh since the previous self refresh exit".into());
                }
                self.sr_log.push_back((t, u64::MAX));
                self.lose_pasr();
            }
            Pwr::DeepPowerDown => {
                if let Some(r) = self.all_idle_reason_sr() {
                    self.viol(Rule::dpd_entry, format!("deep power-down entry: {r}"));
                }
                self.mem.lose_all();
            }
            _ => {}
        }
        self.pwr = target;
        self.entry_c = c;
        self.entry_t = t;
        self.entry_active = true;
        self.pend = None;
        self.entry_active_state();
        let _ = (rl, wl);
    }

    fn entry_active_state(&mut self) {
        let any = self.banks.iter().any(|b| b.open);
        self.tr(format!("CKE low: {:?} ({})", self.pwr, if any { "active" } else { "idle" }));
    }

    fn all_idle_reason_sr(&self) -> Option<String> {
        self.all_idle_reason(false)
    }

    fn cke_rise(&mut self, cs: bool) {
        let c = self.cycle;
        let t = self.t;
        self.cke_hi_since = c;
        self.entry_active = false;
        // the clock must have been stable for 2 clocks before the edge that registers CKE high (after a stop)
        if self.mode != Mode::PowerOn && self.stable < 2 && self.have_rise && self.prev_period > 0 {
            self.viol(Rule::clock_stable, format!("only {} stable clock edges before CKE high", self.stable));
        }
        match self.pwr {
            Pwr::On if self.mode == Mode::PowerOn => {
                // first CKE assertion (3.4.1 step 2)
                let t0 = self.t_start.unwrap_or(0);
                let tinit1 = self.tm().tinit1_ps;
                self.need_ps(Rule::tINIT1, t0, tinit1, "CKE low time after the power ramp");
                let fe = self.first_edge_c.unwrap_or(c);
                let n2 = self.tm().tinit2;
                self.need(Rule::tINIT2, fe, n2, "stable clock before the first CKE high");
                self.t_cke_hi0 = Some(t);
            }
            Pwr::On => {
                // CKE low then high with no entry recorded (cannot happen): ignore
            }
            Pwr::PowerDown => {
                if cs {
                    // exit with CS_n high
                } else {
                    self.viol(Rule::pd_exit_cs, "CS_n must be high with CKE high on power-down exit".into());
                }
                self.need(Rule::tCKE, self.entry_c, self.tm().tcke, "CKE low pulse");
                let g = Gate { rule: Rule::tXP, since: c, nck: self.tm().txp };
                self.gates.push(g);
            }
            Pwr::SelfRefresh => {
                self.need_ps(Rule::tCKESR, self.entry_t, self.tm().tckesr_ps, "CKE low during self refresh");
                let g = Gate { rule: Rule::tXSR, since: c, nck: self.tm().txsr };
                self.gates.push(g);
                if let Some(l) = self.sr_log.back_mut() {
                    l.1 = t;
                }
                self.refresh_since_sr = false;
                self.refpb_counter = 0;
            }
            Pwr::DeepPowerDown => {
                self.need_ps(Rule::tDPD, self.entry_t, self.tm().tdpd_ps, "CKE low during deep power down");
                // re-initialization (3.4.1 from step 2): the device is a fresh power-on state
                self.reinit();
                self.t_cke_hi0 = Some(t);
            }
        }
        self.pwr = Pwr::On;
    }

    fn reinit(&mut self) {
        self.mode = Mode::PowerOn;
        self.mr = ModeRegisters::reset(temp_code(self.temp_c));
        for b in self.banks.iter_mut() {
            *b = Bank::new();
        }
        self.gates.clear();
        self.lrd = None;
        self.lwr = None;
        self.rd.clear();
        self.wr.clear();
        self.t_ready = None;
        self.ref_log.clear();
        self.ref_units = 0;
        self.refab_log.clear();
        self.sr_log.clear();
        self.refresh_since_sr = true;
    }

    // ------------------------------------------------------------------ refresh accounting
    fn refresh_accounting(&mut self) {
        let t = self.t;
        // tRAS(max) of the open banks
        let tmax = self.tm().tras_max_ps;
        if tmax != 0 {
            let lim = tmax as i64 + mutation::rule_delta("tRAS(max)");
            for i in 0..self.banks.len() {
                let b = &self.banks[i];
                if b.open && !b.tras_flag && (t as i64 - b.act_t as i64) > lim {
                    self.banks[i].tras_flag = true;
                    self.viol(Rule::tRAS_max, format!("bank {i} active for {} ps > {lim} ps", t - self.banks[i].act_t));
                }
            }
        }
        // tREFW: R refresh commands in every rolling window (SDRAM, after the first window since the device became ready)
        if !self.cfg.kind.is_sdram() {
            return;
        }
        let Some(ready) = self.t_ready else { return };
        let window = match self.mr.mr4_code {
            1 => self.tm().trefw_ps * 4,
            2 => self.tm().trefw_ps * 2,
            5 | 6 => self.tm().trefw_ps / 4,
            _ => self.tm().trefw_ps,
        };
        while let Some(&(rt, u)) = self.ref_log.front() {
            if rt + window < t {
                self.ref_units -= u;
                self.ref_log.pop_front();
            } else {
                break;
            }
        }
        while let Some(&rt) = self.refab_log.front() {
            if rt + 32 * self.tm().trfcab_ps < t { self.refab_log.pop_front(); } else { break; }
        }
        if t < ready + window || self.pwr == Pwr::DeepPowerDown {
            return;
        }
        // time spent in self refresh inside the window
        let start = t - window;
        let mut tsrf = 0u64;
        for &(a, b) in &self.sr_log {
            let b = if b == u64::MAX { t } else { b };
            if b > start {
                tsrf += b - a.max(start);
            }
        }
        let r = self.tm().r_refresh as u64;
        let credit = (r * tsrf).div_ceil(window);
        let lit = mutation::lit_delta("R");
        let need_units = ((r as i64 - credit as i64 + lit).max(0)) as u32 * 8;
        if self.ref_units < need_units {
            if !self.refw_flag {
                self.refw_flag = true;
                let have = self.ref_units;
                self.viol(Rule::tREFW, format!("{have}/8 refresh commands in the last {window} ps, need {} (R = {r}, self refresh credit {credit})", need_units / 8));
            }
        } else {
            self.refw_flag = false;
        }
        while let Some(&(_, e)) = self.sr_log.front() {
            if e != u64::MAX && e < start { self.sr_log.pop_front(); } else { break; }
        }
    }

    fn lose_pasr(&mut self) {
        let geo = self.cfg.geo;
        let w = self.cfg.width.bytes() as u64;
        let cols = 1u64 << geo.col_bits;
        let rows = 1u64 << geo.row_bits;
        let bank_mask = self.mr.mr16;
        let seg = self.mr.mr17;
        let kind = self.cfg.kind;
        let banks = geo.banks;
        let seg_shift = match self.cfg.density {
            crate::config::Density::Gb1 => 10,
            crate::config::Density::Gb2 | crate::config::Density::Gb4 => 11,
            _ => 12,
        };
        let seg_on = kind == Kind::S4 && self.cfg.density >= crate::config::Density::Gb1;
        let s2 = self.mr.mr16 & 3;
        self.mem.lose_where(|a| {
            let idx = a / (cols * w);
            let bank = (idx / rows) as u32;
            let row = (idx % rows) as u32;
            if kind == Kind::S4 {
                if (bank_mask >> bank) & 1 == 1 {
                    return true;
                }
                if seg_on && (seg >> ((row >> seg_shift) & 7)) & 1 == 1 {
                    return true;
                }
                false
            } else {
                // S2 PASR: 1/2, 1/4, 1/8 of the array (lower numbered banks) keep refreshing
                let keep = match (s2, banks) {
                    (0, _) => banks,
                    (1, _) => banks / 2,
                    (2, _) => banks / 4,
                    _ => banks / 8,
                };
                bank >= keep.max(1)
            }
        });
    }

    // ------------------------------------------------------------------ commands
    fn gate_check(&mut self) {
        let c = self.cycle;
        self.gates.retain(|g| (c as i64) - (g.since as i64) < g.nck as i64 + 4);
        for g in self.gates.clone() {
            self.need(g.rule, g.since, g.nck, "command inside the busy window");
        }
    }

    fn init_gate(&mut self, cmd: Cmd) -> bool {
        let t = self.t;
        match self.mode {
            Mode::PowerOn => {
                if let Cmd::Mrw { ma: 63, .. } = cmd {
                    if let Some(h) = self.t_cke_hi0 {
                        let lim = self.tm().tinit3_ps;
                        self.need_ps(Rule::tINIT3, h, lim, "NOPs after the first CKE high before the Reset");
                    }
                    return true;
                }
                self.viol(Rule::init_order, format!("{cmd:?} before the MRW Reset of the initialization sequence"));
                false
            }
            Mode::Resetting => {
                let lim = self.tm().tinit4_ps;
                if !self.need_ps(Rule::tINIT4, self.t_reset, lim, "idle time after the Reset") {
                    return false;
                }
                if let Cmd::Mrr { .. } = cmd {
                    // boot: clock period 18 .. 100 ns while Mode Register Reads are issued
                    let (lo, hi) = (self.tm().tckb_min_ps, self.tm().tckb_max_ps);
                    if self.prev_period < lo || self.prev_period > hi {
                        self.viol(Rule::tCKb, format!("MRR during boot with a {} ps clock period (tCKb {lo}..{hi} ps)", self.prev_period));
                    }
                    return true;
                }
                if let Cmd::Mrw { ma: 63, .. } = cmd {
                    return true;
                }
                self.viol(Rule::init_order, format!("{cmd:?} before Device Auto-Initialization completes (only MRR and power down are legal)"));
                false
            }
            Mode::Normal => true,
        }
    }

    fn exec(&mut self, cmd: Cmd, pd: Pend) {
        let c = self.cycle;
        let nvm = self.cfg.kind == Kind::Nvm;
        if cmd == Cmd::Nop {
            return;
        }
        self.tr(format!("{cmd:?}"));
        if !self.init_gate(cmd) {
            return;
        }
        if matches!(cmd, Cmd::Sre | Cmd::Dpd) {
            return;
        }
        self.gate_check();
        let nv0 = self.n_violations;
        match cmd {
            Cmd::Nop | Cmd::Sre | Cmd::Dpd => {}
            Cmd::Mrw { ma, op } => self.do_mrw(ma, op),
            Cmd::Mrr { ma } => self.do_mrr(ma),
            Cmd::RefAb => self.do_refab(),
            Cmd::RefPb => self.do_refpb(),
            Cmd::Act { ba, row } => {
                if nvm { self.nvm_act(ba, row) } else { self.do_act(ba, row) }
            }
            Cmd::Pre { ba, all } => self.do_pre(ba, all),
            Cmd::Preact { ba, upper } => self.nvm_preact(ba, upper),
            Cmd::Rd { ba, col, ap } => self.do_rw(true, ba, col, ap),
            Cmd::Wr { ba, col, ap } => self.do_rw(false, ba, col, ap),
            Cmd::Bst => self.do_bst(),
        }
        if self.n_violations != nv0 {
            // data of an access that violated a rule is unknown
            if let Some(r) = self.rd.last_mut().filter(|r| r.c == c) {
                r.bad = true;
            }
            if let Some(w) = self.wr.last_mut().filter(|w| w.t_rise == pd.t) {
                w.bad = true;
            }
        }
        self.last_cmd_c = c;
    }

    fn bank_of(&self, ba: u8) -> usize {
        (ba as usize) & (self.nbanks() - 1)
    }

    fn do_act(&mut self, ba: u8, row: u32) {
        let c = self.cycle;
        // commands are time stamped by their rising clock edge
        let t_cmd = self.t_rise;
        let b = self.bank_of(ba);
        if self.cfg.geo.partial_rows && (row >> 13) & 3 == 3 {
            self.tr("ACT with R13 = R14 = 1 ignored (Table 3 note 4)".into());
            return;
        }
        if self.banks[b].open {
            self.viol(Rule::bank_state, format!("ACT to the active bank {b}"));
        }
        if self.banks[b].ap && self.banks[b].pre_start.is_none() {
            self.viol(Rule::ap_busy, format!("ACT to bank {b} with auto precharge in progress"));
        }
        if let Some(ps) = self.banks[b].pre_start {
            let (lim, rule) = if self.banks[b].pre_all { (self.tm().trpab, Rule::tRPab) } else { (self.tm().trppb, Rule::tRPpb) };
            self.need(rule, ps, lim, "precharge to activate");
        }
        if let Some(ac) = self.banks[b].act_c {
            let lim = if self.banks[b].pre_all { self.tm().trc_ab } else { self.tm().trc_pb };
            self.need(Rule::tRC, ac, lim, "activate to activate (same bank)");
        }
        if let Some(la) = self.last_act_c {
            let lim = self.tm().trrd;
            self.need(Rule::tRRD, la, lim, "activate to activate (different bank)");
        }
        if self.nbanks() == 8 && self.faw.len() >= 4 {
            let first = self.faw[self.faw.len() - 4];
            let lim = self.tm().tfaw;
            self.need(Rule::tFAW, first, lim, "five activations in the window");
        }
        if let Some(rc) = self.banks[b].refpb_c {
            let lim = self.tm().trfcpb;
            self.need(Rule::tRFCpb, rc, lim, "per bank refresh to activate (same bank)");
        }
        let bk = &mut self.banks[b];
        bk.open = true;
        bk.row = row;
        bk.act_c = Some(c);
        bk.act_t = t_cmd;
        bk.pre_start = None;
        bk.pre_all = false;
        bk.ap = false;
        bk.pre_ready = 0;
        bk.tras_flag = false;
        self.last_act_c = Some(c);
        self.faw.push_back(c);
        if self.faw.len() > 4 {
            self.faw.pop_front();
        }
    }

    fn do_pre(&mut self, ba: u8, all: bool) {
        let c = self.cycle;
        // commands are time stamped by their rising clock edge
        let t_cmd = self.t_rise;
        let targets: Vec<usize> = if all { (0..self.nbanks()).collect() } else { vec![self.bank_of(ba)] };
        for b in targets {
            let bk = self.banks[b].clone();
            if bk.open {
                if let Some(ac) = bk.act_c {
                    let lim = self.tm().tras;
                    self.need(Rule::tRAS, ac, lim, "activate to precharge");
                    let tmax = self.tm().tras_max_ps;
                    if t_cmd - bk.act_t > tmax && !bk.tras_flag {
                        self.viol(Rule::tRAS_max, format!("bank {b} active for {} ps", t_cmd - bk.act_t));
                    }
                }
                if bk.pre_ready > 0 {
                    let rule = bk.pre_rule;
                    // pre_ready is an absolute cycle: express as a spacing from cycle 0
                    self.need(rule, 0, bk.pre_ready as u32, "read / write to precharge");
                }
            }
            let bk = &mut self.banks[b];
            bk.open = false;
            bk.pre_start = Some(c);
            bk.pre_all = all;
            bk.ap = false;
            bk.pre_ready = 0;
        }
    }

    fn rd_pre_offset(&self, bl: u32) -> u32 {
        let rtp = self.tm().trtp;
        if self.cfg.kind == Kind::S4 { bl / 2 + rtp.max(2) - 2 } else { bl / 2 + rtp - 1 }
    }

    fn do_rw(&mut self, is_read: bool, ba: u8, col: u32, ap: bool) {
        let c = self.cycle;
        let t = self.t;
        let nvm = self.cfg.kind == Kind::Nvm;
        let b = self.bank_of(ba);
        let (rl, wl) = self.rl_wl();
        let bl = self.bl();
        let tm = self.tm().clone();
        let ru = self.ru_dqsck();
        let kind = self.cfg.kind;
        let bk = self.banks[b].clone();
        if nvm {
            if let Some(pc) = bk.preact_c
                && (c as i64) < pc as i64 + tm.trp_nvm as i64
                && !bk.open
            {
                self.viol(Rule::tRP_NVM, "READ / WRITE after Preactive before tRP".into());
            }
            if !bk.open {
                self.viol(Rule::nvm_state, format!("{} to the idle row buffer {b}", if is_read { "READ" } else { "WRITE" }));
            } else if let Some(ac) = bk.act_c {
                self.need(Rule::tRCD_NVM, ac, tm.trcd_nvm, "activate to read / write");
            }
        } else {
            if !bk.open {
                self.viol(Rule::bank_state, format!("{} to the idle bank {b}", if is_read { "READ" } else { "WRITE" }));
            }
            if bk.ap {
                self.viol(Rule::ap_busy, format!("{} to bank {b} with auto precharge in progress", if is_read { "READ" } else { "WRITE" }));
            }
            if let Some(ac) = bk.act_c {
                self.need(Rule::tRCD, ac, tm.trcd, "activate to read / write");
            }
        }
        if ap && nvm {
            // AP is ignored by NVM (5.8.3)
        }
        let ap = ap && !nvm;
        // spacing to the previous commands
        if is_read {
            if let Some((rc, rbl, rap)) = self.lrd {
                self.need(Rule::tCCD, rc, tm.tccd, "read to read");
                if (c - rc) < (rbl as u64) / 2 {
                    // the previous read burst is still running: an interrupt (5.4.1)
                    let k = (c - rc) as u32;
                    let ok = !rap && if kind == Kind::S2 { true } else { rbl >= 8 && k.is_multiple_of(2) };
                    if !ok {
                        self.viol(Rule::burst_interrupt, format!("read interrupts the read of {rc} after {k} clocks (BL {rbl}, AP {rap})"));
                    } else {
                        self.truncate_rd(rc, 2 * k);
                    }
                }
            }
            if let Some((wc, wbl, _)) = self.lwr {
                let lim = wl + wbl / 2 + tm.twtr + 1;
                self.need(Rule::tWTR, wc, lim, "write to read");
            }
        } else {
            if let Some((wc, wbl, wap)) = self.lwr {
                self.need(Rule::tCCD, wc, tm.tccd, "write to write");
                if (c - wc) < (wbl as u64) / 2 {
                    let k = (c - wc) as u32;
                    let ok = !wap && if kind == Kind::S2 { true } else { wbl >= 8 && k.is_multiple_of(2) };
                    if !ok {
                        self.viol(Rule::burst_interrupt, format!("write interrupts the write of {wc} after {k} clocks (BL {wbl}, AP {wap})"));
                    } else {
                        self.truncate_wr(wc, 2 * k);
                    }
                }
            }
            if let Some((rc, rbl, _)) = self.lrd {
                let lim = (rl + ru + rbl / 2 + 1).saturating_sub(wl);
                self.need(Rule::tRTW, rc, lim, "read to write");
            }
        }
        // MRR in flight is a read burst of 4 for read-to-write purposes (5.12 note 6)
        if !is_read && self.last_mrr_c != 0 {
            let lim = (rl + ru + 2 + 1).saturating_sub(wl);
            self.need(Rule::tRTW, self.last_mrr_c, lim, "MRR to write");
        }
        // bank bookkeeping
        let rowv = self.banks[b].row;
        let (inter, wrap) = (self.mr.interleaved(), !self.mr.nowrap());
        if !wrap && !burst::nowrap_legal(col, 1 << self.cfg.geo.col_bits.max(1), burst::subpage_cols(self.cfg.density.bits() >> 20, self.cfg.width.bits())) && !nvm {
            self.viol(Rule::burst_nowrap, format!("no-wrap BL4 burst at column {col:#x} crosses a page / sub page boundary"));
        }
        let nvm_base = if nvm { self.banks[b].rdb_base } else { 0 };
        if is_read {
            // the command's rising edge has index edge - 1; beat 0 is RL clocks (2 RL edges) later
            let start = self.edge + 2 * rl as u64 - 1;
            self.rd.push(RdBurst { c, start, bl, bl_eff: bl, bank: b, row: rowv, col, interleaved: inter, wrap, nvm_base, mrr: None, bad: false });
            self.lrd = Some((c, bl, ap));
            self.last_is_read = true;
            let off = self.rd_pre_offset(bl);
            let bk = &mut self.banks[b];
            if ap {
                bk.ap = true;
                bk.pre_start = Some(c + off as u64);
                bk.pre_all = false;
            } else if !nvm {
                bk.pre_ready = bk.pre_ready.max(c + off as u64);
                bk.pre_rule = Rule::tRTP;
            }
            if nvm {
                bk.act_ready = bk.act_ready.max(c + bl as u64 / 2);
                bk.act_ready_rule = Rule::RD_ACT;
            }
        } else {
            self.lwr = Some((c, bl, ap));
            self.last_is_read = false;
            let id = self.next_wr_id;
            self.next_wr_id += 1;
            self.wr_bank.insert(c, b);
            self.wr.push(WrBurst { id, c, t_rise: self.pend_t(), bank: b, row: rowv, col, bl, bl_eff: bl, interleaved: inter, wrap, nvm_base, started: [false; 4], done: [false; 4], bad: false });
            let end = wl + bl / 2 + tm.twr + 1;
            let bk = &mut self.banks[b];
            if ap {
                bk.ap = true;
                bk.pre_start = Some(c + end as u64);
                bk.pre_all = false;
            } else if !nvm {
                bk.pre_ready = bk.pre_ready.max(c + end as u64);
                bk.pre_rule = Rule::tWR;
            }
            if nvm {
                bk.act_ready = bk.act_ready.max(c + (wl + bl / 2 + 1 + tm.twra) as u64);
                bk.act_ready_rule = Rule::tWRA;
            }
        }
        self.last_wr_cmd_c = if is_read { self.last_wr_cmd_c } else { c };
        self.last_rd_cmd_c = if is_read { c } else { self.last_rd_cmd_c };
        let _ = t;
    }

    fn pend_t(&self) -> u64 {
        self.t_rise
    }

    fn truncate_rd(&mut self, rc: u64, eff: u32) {
        for r in self.rd.iter_mut() {
            if r.c == rc {
                r.bl_eff = eff;
            }
        }
        if let Some(l) = self.lrd.as_mut()
            && l.0 == rc
        {
            l.1 = eff;
        }
        // recompute the read-to-precharge point of the first read's bank
        let bank = self.rd.iter().find(|r| r.c == rc).map(|r| r.bank);
        if let Some(b) = bank {
            let off = self.rd_pre_offset(eff) as u64;
            let bk = &mut self.banks[b];
            if bk.ap {
                bk.pre_start = Some(rc + off);
            } else {
                bk.pre_ready = rc + off;
            }
        }
    }

    fn truncate_wr(&mut self, wc: u64, eff: u32) {
        let (_, wl) = self.rl_wl();
        for w in self.wr.iter_mut() {
            if w.c == wc {
                w.bl_eff = eff;
            }
        }
        if let Some(l) = self.lwr.as_mut()
            && l.0 == wc
        {
            l.1 = eff;
        }
        let twr = self.tm().twr;
        let twra = self.tm().twra;
        let nvm = self.cfg.kind == Kind::Nvm;
        let end = (wl + eff / 2 + twr + 1) as u64;
        let bank = self.wr_bank.get(&wc).copied();
        if let Some(b) = bank {
            let bk = &mut self.banks[b];
            if nvm {
                bk.act_ready = wc + (wl + eff / 2 + 1 + twra) as u64;
            } else if bk.ap {
                bk.pre_start = Some(wc + end);
            } else {
                bk.pre_ready = wc + end;
            }
        }
    }

    fn do_bst(&mut self) {
        let c = self.cycle;
        let kind = self.cfg.kind;
        let (_, wl) = self.rl_wl();
        let last = if self.last_is_read { self.lrd } else { self.lwr };
        let Some((lc, bl, ap)) = last else {
            self.viol(Rule::bst_state, "BST without a preceding read / write".into());
            return;
        };
        let k = (c - lc) as u32;
        if k == 0 || k >= bl / 2 {
            self.viol(Rule::bst_state, format!("BST {k} clocks after the read / write: not inside the burst (BL {bl})"));
            return;
        }
        if kind != Kind::S2 && !k.is_multiple_of(2) {
            self.viol(Rule::bst_state, format!("BST {k} clocks after the read / write: S4 / NVM need an even clock count"));
            return;
        }
        if ap {
            self.viol(Rule::ap_busy, "BST of a burst with auto precharge".into());
            return;
        }
        let eff = 2 * k;
        if self.last_is_read {
            self.truncate_rd(lc, eff);
            let nvm = self.cfg.kind == Kind::Nvm;
            let bank = self.rd.iter().find(|r| r.c == lc).map(|r| r.bank);
            if let Some(b) = bank {
                let bk = &mut self.banks[b];
                if nvm {
                    bk.act_ready = lc + eff as u64 / 2;
                } else if !bk.ap {
                    bk.pre_ready = c + 1;
                    bk.pre_rule = Rule::BST_PRE;
                }
            }
        } else {
            self.truncate_wr(lc, eff);
            let twr = self.tm().twr;
            let bank = self.wr_bank.get(&lc).copied();
            if let Some(b) = bank
                && self.cfg.kind != Kind::Nvm
                && !self.banks[b].ap
            {
                self.banks[b].pre_ready = c + (wl + twr + 1) as u64;
                self.banks[b].pre_rule = Rule::BST_PRE;
            }
        }
    }

    fn do_refab(&mut self) {
        let c = self.cycle;
        // commands are time stamped by their rising clock edge
        let t_cmd = self.t_rise;
        if !self.cfg.kind.is_sdram() {
            self.viol(Rule::bank_state, "refresh commands do not exist on LPDDR2-N".into());
            return;
        }
        if let Some(r) = self.all_idle_reason(false) {
            self.viol(Rule::bank_state, format!("REFab needs all banks idle: {r}"));
        }
        for b in 0..self.banks.len() {
            if let Some(ps) = self.banks[b].pre_start {
                let (lim, rule) = if self.banks[b].pre_all { (self.tm().trpab, Rule::tRPab) } else { (self.tm().trppb, Rule::tRPpb) };
                self.need(rule, ps, lim, "precharge to refresh");
            }
            if let Some(rc) = self.banks[b].refpb_c {
                let lim = self.tm().trfcpb;
                self.need(Rule::tRFCpb, rc, lim, "per bank refresh to all bank refresh");
            }
        }
        let g = Gate { rule: Rule::tRFCab, since: c, nck: self.tm().trfcab };
        self.gates.push(g);
        for b in self.banks.iter_mut() {
            b.refpb_c = None;
        }
        self.refpb_counter = 0;
        self.ref_log.push_back((t_cmd, 8));
        self.ref_units += 8;
        self.refab_log.push_back(t_cmd);
        let burst_limit = 8 + mutation::lit_delta("REFBW") as usize;
        if self.refab_log.len() > burst_limit {
            self.viol(Rule::tREFBW, format!("{} REFab inside tREFBW = 32 x tRFCab", self.refab_log.len()));
        }
        self.refresh_since_sr = true;
    }

    fn do_refpb(&mut self) {
        let c = self.cycle;
        // commands are time stamped by their rising clock edge
        let t_cmd = self.t_rise;
        if self.cfg.geo.banks != 8 || !self.cfg.kind.is_sdram() {
            self.viol(Rule::refpb_bank, "per bank refresh exists only on 8-bank SDRAM devices".into());
            return;
        }
        let b = self.refpb_counter;
        let bk = self.banks[b].clone();
        if bk.open {
            self.viol(Rule::refpb_bank, format!("REFpb: the round-robin bank {b} is active"));
        }
        if let Some(ps) = bk.pre_start {
            let (lim, rule) = if bk.pre_all { (self.tm().trpab, Rule::tRPab) } else { (self.tm().trppb, Rule::tRPpb) };
            self.need(rule, ps, lim, "precharge to per bank refresh");
        }
        if let Some(la) = self.last_act_c {
            let lim = self.tm().trrd;
            self.need(Rule::tRRD, la, lim, "activate to per bank refresh (different bank)");
        }
        for i in 0..8 {
            if let Some(rc) = self.banks[i].refpb_c {
                let lim = self.tm().trfcpb;
                self.need(Rule::tRFCpb, rc, lim, "per bank refresh to per bank refresh");
                break;
            }
        }
        if self.faw.len() >= 4 {
            let first = self.faw[self.faw.len() - 4];
            let lim = self.tm().tfaw;
            self.need(Rule::tFAW, first, lim, "per bank refresh counts as an activation");
        }
        self.faw.push_back(c);
        if self.faw.len() > 4 {
            self.faw.pop_front();
        }
        self.last_act_c = Some(c);
        for i in 0..8 {
            self.banks[i].refpb_c = None;
        }
        self.banks[b].refpb_c = Some(c);
        self.refpb_counter = (b + 1) % 8;
        self.ref_log.push_back((t_cmd, 1));
        self.ref_units += 1;
        if self.refpb_counter == 0 {
            self.refresh_since_sr = true;
        }
    }

    fn do_mrw(&mut self, ma: u8, op: u8) {
        let c = self.cycle;
        let nvm = self.cfg.kind == Kind::Nvm;
        let (rl, wl) = self.rl_wl();
        let ru = self.ru_dqsck();
        let twtr = self.tm().twtr;
        if nvm {
            // MRW from the idle or active state; after a read / write: 5.13.2
            if let Some((rc, bl, _)) = self.lrd {
                self.need(Rule::MRW_seq, rc, rl + ru + bl / 2, "MRW after a read");
            }
            if let Some((wc, bl, _)) = self.lwr {
                self.need(Rule::MRW_seq, wc, wl + 1 + bl / 2 + twtr, "MRW after a write");
            }
        } else if let Some(r) = self.all_idle_reason(false) {
            self.viol(Rule::mr_state, format!("MRW needs all banks idle: {r}"));
        }
        match mr::check_write(&self.cfg, ma, op) {
            MrCheck::Bad(m) => {
                self.viol(Rule::mr_value, m);
                self.gates.push(Gate { rule: Rule::tMRW, since: c, nck: self.tm().tmrw });
                self.last_mrw_c = c;
                return;
            }
            MrCheck::Ignored => {}
            MrCheck::Ok => self.apply_mrw(ma, op),
        }
        self.gates.push(Gate { rule: Rule::tMRW, since: c, nck: self.tm().tmrw });
        self.last_mrw_c = c;
    }

    fn apply_mrw(&mut self, ma: u8, op: u8) {
        let c = self.cycle;
        let t = self.t;
        match ma {
            1 => {
                self.mr.mr1 = op;
                let (bl, nwr) = (self.mr.bl().unwrap_or(4), self.mr.nwr());
                let _ = bl;
                if let Some(n) = nwr {
                    let need = self.tm().twr;
                    if self.cfg.kind.is_sdram() && n < need {
                        self.viol(Rule::RL_WL, format!("MR1 nWR = {n} < RU(tWR/tCK) = {need}"));
                    }
                }
            }
            2 => {
                self.mr.mr2 = op;
                let (rl, wl) = self.mr.rl_wl().unwrap_or((3, 1));
                let (rlm, wlm) = (self.tm().rl_min, self.tm().wl_min);
                if rl < rlm || wl < wlm {
                    self.viol(Rule::RL_WL, format!("RL/WL = {rl}/{wl} below the bin's {rlm}/{wlm}"));
                }
            }
            3 => self.mr.mr3 = op,
            9 => self.mr.mr9 = op,
            10 => {
                self.mr.mr10 = op;
                self.do_zq(op);
            }
            16 => self.mr.mr16 = op,
            17 => self.mr.mr17 = op,
            24 => {
                if op & 2 != 0 {
                    self.mr.owe = false;
                } else if op & 1 != 0 {
                    self.mr.owe = true;
                }
            }
            25 => {
                if !self.mr.owe { self.mr.mr25 = op } else { self.viol(Rule::mr_value, "OWBA changed while the overlay window is enabled".into()) }
            }
            26 => {
                if !self.mr.owe { self.mr.mr26 = op } else { self.viol(Rule::mr_value, "OWBA changed while the overlay window is enabled".into()) }
            }
            27 => {
                if !self.mr.owe { self.mr.mr27 = op } else { self.viol(Rule::mr_value, "OWBA changed while the overlay window is enabled".into()) }
            }
            63 => {
                // MRW Reset (5.13.3)
                let code = temp_code(self.temp_c);
                self.mr = ModeRegisters::reset(code);
                self.mode = Mode::Resetting;
                self.t_reset = t;
                let dai = self.cfg.opt.dai_ps.unwrap_or(if self.cfg.kind == Kind::Nvm { 20_000_000 } else { 5_000_000 });
                self.dai_end = t + dai;
                for b in self.banks.iter_mut() {
                    let rab_keep = 0;
                    *b = Bank::new();
                    b.rab = rab_keep;
                }
                self.gates.clear();
                self.lrd = None;
                self.lwr = None;
                self.rd.clear();
                self.wr.clear();
                self.faw.clear();
                self.last_act_c = None;
                self.refpb_counter = 0;
                self.zq_done = false;
                self.last_mrr_c = 0;
                if self.cfg.kind.is_sdram() {
                    self.mem.lose_all();
                }
                if let Some(ow) = self.ow.as_mut() {
                    ow.reset();
                }
                let _ = c;
            }
            _ => {}
        }
    }

    fn do_zq(&mut self, code: u8) {
        let c = self.cycle;
        if self.cfg.kind == Kind::S2 || self.cfg.opt.zq != ZqConn::Resistor {
            if self.cfg.opt.zq == ZqConn::Vddca && code == 0xFF {
                self.mr.rzqi = 1;
            } else if self.cfg.opt.zq == ZqConn::Gnd && code == 0xFF {
                self.mr.rzqi = 2;
            }
            return;
        }
        let (rule, n) = match code {
            0xFF => (Rule::tZQINIT, self.tm().tzqinit),
            0xAB => (Rule::tZQCL, self.tm().tzqcl),
            0x56 => (Rule::tZQCS, self.tm().tzqcs),
            0xC3 => (Rule::tZQRESET, self.tm().tzqreset),
            _ => return,
        };
        if self.cfg.kind == Kind::S4
            && let Some(r) = self.all_idle_reason(false)
        {
            self.viol(Rule::zq_state, format!("ZQ calibration needs all banks idle: {r}"));
        }
        if code == 0xFF {
            self.mr.rzqi = 3;
            self.zq_done = true;
        }
        self.gates.push(Gate { rule, since: c, nck: n });
    }

    fn do_mrr(&mut self, ma: u8) {
        let c = self.cycle;
        let nvm = self.cfg.kind == Kind::Nvm;
        let tm = self.tm().clone();
        let (rl, wl) = self.rl_wl();
        // MRR is never allowed to truncate a burst (5.12)
        if let Some((rc, bl, _)) = self.lrd {
            self.need(Rule::MRR_seq, rc, bl / 2, "MRR after a read");
        }
        if let Some((wc, bl, _)) = self.lwr {
            self.need(Rule::MRR_seq, wc, wl + 1 + bl / 2 + tm.twtr, "MRR after a write");
        }
        if let Some(l) = self.rd.last()
            && l.mrr.is_some()
        {
            self.need(Rule::tMRR, l.c, tm.tmrr, "MRR to MRR");
        }
        let data = self.mrr_value(ma);
        if (ma == 32 || ma == 40) && !nvm && self.banks.iter().any(|b| b.open) {
            self.viol(Rule::mr_state, "DQ calibration MRR only in the Idle state".into());
        }
        let start = self.edge + 2 * rl as u64 - 1;
        self.rd.push(RdBurst { c, start, bl: 4, bl_eff: 4, bank: 0, row: 0, col: 0, interleaved: false, wrap: true, nvm_base: 0, mrr: Some(data), bad: false });
        self.gates.push(Gate { rule: Rule::tMRR, since: c, nck: tm.tmrr });
        self.last_mrr_c = c;
        if ma == 4 {
            self.mr.mr4_tuf = false;
        }
    }

    fn mrr_value(&self, ma: u8) -> MrrData {
        let kind = self.cfg.kind;
        let m = &self.mr;
        match ma {
            0 => {
                let dai = if self.mode == Mode::Resetting && self.t < self.dai_end { 1 } else { 0 };
                let di = (kind == Kind::Nvm) as u8;
                let dnvi = (kind == Kind::Nvm && self.cfg.opt.nvm.dnv) as u8;
                MrrData::Val(dai | di << 1 | dnvi << 2 | m.rzqi << 3)
            }
            4 => MrrData::Val(m.mr4_code | (m.mr4_tuf as u8) << 7),
            5 => MrrData::Val(self.cfg.opt.mr5),
            6 => MrrData::Val(self.cfg.opt.mr6),
            7 => MrrData::Val(self.cfg.opt.mr7),
            8 => MrrData::Val(kind.mr8_type() | self.cfg.density.mr8() << 2 | self.cfg.width.mr8() << 6),
            16 if kind.is_sdram() && false => MrrData::Undef,
            20 if kind == Kind::Nvm => {
                let n = &self.cfg.opt.nvm;
                let sz = n.rdb_bytes.trailing_zeros() as u8 - 5;
                MrrData::Val(sz | (n.rb8 as u8) << 3 | (n.derating & 3) << 4)
            }
            21 if kind == Kind::Nvm => {
                let ns = self.cfg.opt.nvm.trcd_ps / 1000;
                let (hi, lo) = (ns / 16, ns % 16);
                MrrData::Val((hi.min(15) << 4 | lo) as u8)
            }
            24 if kind == Kind::Nvm => MrrData::Val(m.owe as u8),
            25 if kind == Kind::Nvm => MrrData::Val(m.mr25 & 0xFE),
            26 if kind == Kind::Nvm => MrrData::Val(m.mr26),
            27 if kind == Kind::Nvm => MrrData::Val(m.mr27 & 0xF),
            29 if kind == Kind::Nvm => {
                let us = self.cfg.opt.nvm.tdnv_us;
                MrrData::Val((((us / 16).min(15) << 4) | (us % 16)) as u8)
            }
            32 => MrrData::Pattern([1, 0, 1, 0]),
            40 => MrrData::Pattern([0, 0, 1, 1]),
            _ => MrrData::Undef,
        }
    }

    // ------------------------------------------------------------------ NVM row buffers
    fn nvm_base_addr(&self, b: usize, lower: u32) -> u64 {
        let rdb = self.cfg.opt.nvm.rdb_bytes as u64;
        let upper = self.banks[b].rab as u64;
        let a = (upper << 20) | ((lower as u64) << 5);
        a & !(rdb - 1)
    }

    fn nvm_preact(&mut self, ba: u8, upper: u32) {
        let c = self.cycle;
        let b = self.bank_of(ba);
        let tm = self.tm().clone();
        // Row Active Time: an Activate holds its row buffer pair for tRAS before the next Preactive replaces the RAB (Table 103 NVM,
        // 5.1.2; the Preactive time is "defined here" as the Activate to Preactive spacing of the same row buffer)
        if let Some(ac) = self.banks[b].act_c
            && self.banks[b].open
        {
            self.need(Rule::tRAS_NVM, ac, tm.tras_nvm, "Activate to Preactive");
        }
        let bk = &mut self.banks[b];
        bk.rab = upper;
        bk.preact_c = Some(c);
        bk.open = false;
    }

    fn nvm_act(&mut self, ba: u8, lower: u32) {
        let c = self.cycle;
        let b = self.bank_of(ba);
        let tm = self.tm().clone();
        if let Some(pc) = self.banks[b].preact_c {
            self.need(Rule::tRP_NVM, pc, tm.trp_nvm, "Preactive to Activate");
        }
        if let Some(ac) = self.banks[b].act_c {
            self.need(Rule::tRC_NVM, ac, tm.trc_nvm, "Activate to Activate (same row buffer)");
        }
        // tRRD separates Activates to different row buffer pairs; the same pair is governed by tRC (5.8)
        let other = self.banks.iter().enumerate().filter(|(i, _)| *i != b).filter_map(|(_, k)| k.act_c).max();
        if let Some(la) = other {
            self.need(Rule::tRRD_NVM, la, tm.trrd_nvm, "Activate to Activate (different row buffer)");
        }
        let (ar, arule) = (self.banks[b].act_ready, self.banks[b].act_ready_rule);
        if ar > 0 {
            self.need(arule, 0, ar as u32, "read / write to Activate (same row buffer)");
        }
        let base = self.nvm_base_addr(b, lower);
        let rdb = self.cfg.opt.nvm.rdb_bytes as usize;
        let mut snap = Vec::with_capacity(rdb);
        let owba = self.mr.owba() as u64;
        let ow_on = self.mr.owe;
        for i in 0..rdb as u64 {
            let a = base + i;
            if ow_on && a >= owba && a < owba + 8192 {
                snap.push((0, 0xFF)); // overlay region: read live from the registers
            } else {
                snap.push(self.mem.read(a));
            }
        }
        let bk = &mut self.banks[b];
        bk.open = true;
        bk.row = lower;
        bk.act_c = Some(c);
        bk.act_t = self.t_rise;
        bk.rdb = snap;
        bk.rdb_base = base;
        bk.act_ready = 0;
        bk.preact_c = None;
        self.last_act_c = Some(c);
    }

    // ------------------------------------------------------------------ data path: DQS crossings
    fn dqs(&mut self, p: &PinsIn) {
        let t = self.t;
        let lanes = self.cfg.width.lanes();
        if t <= self.echo_until {
            // our own read strobes on the bus: follow the levels, judge nothing
            for l in 0..lanes {
                self.lane[l].st = match (p.dqs_t.get(l as u32), p.dqs_c.get(l as u32)) {
                    (Some(a), Some(b)) if a != b => Some(a),
                    _ => None,
                };
            }
            return;
        }
        for l in 0..lanes {
            let st = match (p.dqs_t.get(l as u32), p.dqs_c.get(l as u32)) {
                (Some(a), Some(b)) if a != b => Some(a),
                _ => None,
            };
            let old = self.lane[l].st;
            let Some(new) = st else {
                if old.is_some() && !self.wr.is_empty() && self.lane[l].cur.is_some() {
                    self.viol(Rule::x_on_pin, format!("DQS{l} unknown inside a write burst"));
                }
                self.lane[l].st = None;
                continue;
            };
            if old == Some(new) {
                continue;
            }
            self.lane[l].st = Some(new);
            match old {
                None => {
                    // first known level after Z / X: a low level starts the preamble
                    if !new {
                        self.lane[l].low_since = t;
                    }
                }
                Some(_) if new => self.dqs_rise(l, t, p),
                Some(_) => {
                    self.dqs_fall(l, t, p);
                    self.lane[l].low_since = t;
                }
            }
        }
    }

    fn dqs_rise(&mut self, l: usize, t: u64, p: &PinsIn) {
        let wl = self.rl_wl().1;
        let tck = self.tm().tck_ps as u64;
        let cur = self.lane[l].cur;
        self.lane[l].last_rise = t;
        if cur.is_none() {
            // possible burst start: the oldest burst this lane has not served
            let pick = self.wr.iter().position(|w| !w.started[l] && !w.done[l]);
            let Some(i) = pick else { return };
            let w = &self.wr[i];
            // 5.5 Fig 42: the first latching DQS edge is tDQSS (0.75 .. 1.25 tCK) after the WL-th clock edge following the command
            let exp = w.t_rise + wl as u64 * tck;
            let id = w.id;
            let (lo, hi) = (self.tm().tdqss_min_ps as i64, self.tm().tdqss_max_ps as i64);
            let dlo = lo + mutation::rule_delta("tDQSS");
            let dhi = hi + mutation::rule_delta("tDQSS");
            let rel = t as i64 - (exp as i64);
            if rel < dlo || rel > dhi {
                self.viol(Rule::tDQSS, format!("first DQS{l} latching edge {rel} ps after WL, allowed {dlo}..{dhi} ps"));
            }
            // preamble / previous postamble
            let gap = t - self.lane[l].low_since;
            let prev_end = self.lane[l].last_end;
            if prev_end.is_some_and(|e| e == self.lane[l].low_since) {
                let lim = self.tm().twpst_ps as i64 + mutation::rule_delta("tWPST");
                if (gap as i64) < lim {
                    self.viol(Rule::tWPST, format!("DQS{l} low for {gap} ps after the previous burst, need {lim} ps"));
                }
            } else {
                let lim = self.tm().twpre_ps as i64 + mutation::rule_delta("tWPRE");
                if (gap as i64) < lim {
                    self.viol(Rule::tWPRE, format!("DQS{l} low for {gap} ps before the burst, need {lim} ps"));
                }
            }
            self.wr[i].started[l] = true;
            self.lane[l].cur = Some(id);
            self.lane[l].beat = 0;
            self.capture(l, t, p);
        } else {
            // mid burst: the low pulse before this rising crossing
            let lo = t - self.lane[l].last_fall;
            let lim = self.tm().tdqsl_ps as i64 + mutation::rule_delta("tDQSL");
            if (lo as i64) < lim {
                self.viol(Rule::tDQSL, format!("DQS{l} low pulse {lo} ps, need {lim} ps"));
            }
            self.capture(l, t, p);
        }
    }

    fn dqs_fall(&mut self, l: usize, t: u64, p: &PinsIn) {
        self.lane[l].last_fall = t;
        // tDSH: falling edge hold from the CK rising edge; tDSS is checked at the next rising edge
        if self.lane[l].cur.is_some() {
            let hi = t - self.lane[l].last_rise;
            let lim = self.tm().tdqsh_ps as i64 + mutation::rule_delta("tDQSH");
            if (hi as i64) < lim {
                self.viol(Rule::tDQSH, format!("DQS{l} high pulse {hi} ps, need {lim} ps"));
            }
            let dsh = self.tm().tdsh_ps as i64 + mutation::rule_delta("tDSH");
            if self.have_rise && (t as i64 - self.t_rise as i64) < dsh {
                self.viol(Rule::tDSH, format!("DQS{l} falling edge {} ps after CK, need {dsh} ps", t - self.t_rise));
            }
            self.dqs_falls.push(t);
            self.capture(l, t, p);
        }
    }

    /// Sample the data of byte lane `l` at a DQS crossing (beat `self.lane[l].beat` of its current burst).
    fn capture(&mut self, l: usize, t: u64, p: &PinsIn) {
        let Some(id) = self.lane[l].cur else { return };
        let Some(wi) = self.wr.iter().position(|w| w.id == id) else {
            self.lane[l].cur = None;
            return;
        };
        let beat = self.lane[l].beat;
        let (bl_eff, bl, bank, row, col, inter, wrap, nbase, bad) = {
            let w = &self.wr[wi];
            (w.bl_eff, w.bl, w.bank, w.row, w.col, w.interleaved, w.wrap, w.nvm_base, w.bad)
        };
        if beat < bl_eff {
            // setup / hold of this lane's DQ bits and DM
            let tds = self.tm().tds_ps;
            let tdh = self.tm().tdh_ps;
            let mut bad_beat = bad;
            let n0 = self.viol_mark();
            for i in 0..8 {
                self.setup(P_DQ + l * 8 + i, Rule::tDS, tds);
                self.arm_hold(P_DQ + l * 8 + i, tdh, Rule::tDH);
            }
            self.setup(P_DM + l, Rule::tDS, tds);
            self.arm_hold(P_DM + l, tdh, Rule::tDH);
            if self.viol_since(n0) {
                bad_beat = true;
            }
            let dq = ((p.dq.val >> (8 * l)) & 0xFF) as u8;
            let dqu = ((p.dq.unk >> (8 * l)) & 0xFF) as u8;
            let dm = p.dm.get(l as u32);
            if dqu != 0 || dm.is_none() {
                self.viol(Rule::x_on_pin, format!("X on DQ / DM of lane {l} in a write burst (beat {beat})"));
                bad_beat = true;
            }
            let colb = burst::column(col, bl, inter, wrap, beat);
            if dm != Some(true) {
                let (v, u) = if bad_beat { (0, 0xFF) } else { (dq, 0) };
                self.write_lane_byte(l, bank, row, colb, nbase, v, u);
            }
            let _ = t;
        }
        self.lane[l].beat += 1;
        if self.lane[l].beat >= bl_eff.max(1) {
            // the last beat of the burst: the following DQS low period is the write postamble
            self.lane[l].cur = None;
            self.wr[wi].done[l] = true;
            self.lane[l].last_end = Some(t);
            let lanes = self.cfg.width.lanes();
            if (0..lanes).all(|k| self.wr[wi].done[k]) {
                self.wr.remove(wi);
            }
        }
    }

    fn viol_mark(&self) -> u64 {
        self.n_violations
    }
    fn viol_since(&self, m: u64) -> bool {
        self.n_violations != m
    }

    #[allow(clippy::too_many_arguments)]
    fn write_lane_byte(&mut self, l: usize, bank: usize, row: u32, col: u32, nbase: u64, v: u8, u: u8) {
        if self.cfg.kind == Kind::Nvm {
            let w = self.cfg.width.bytes() as u64;
            let rdb = self.cfg.opt.nvm.rdb_bytes as u64;
            let off = (col as u64 * w + l as u64) % rdb;
            let addr = nbase + off;
            let owba = self.mr.owba() as u64;
            if self.mr.owe && addr >= owba && addr < owba + 8192 {
                let t = self.t;
                let ow = self.ow.as_mut().unwrap();
                let vs = ow.write_byte((addr - owba) as u32, v, t, &mut self.mem);
                for (r, m) in vs {
                    self.viol(r, m);
                }
            } else {
                // array writes outside the overlay window are not allowed (4.1: "may not be allowed"): defined here, only the RDB changes
                self.ignored_array_writes += 1;
                if let Some(b) = self.banks.get_mut(bank)
                    && (off as usize) < b.rdb.len()
                {
                    b.rdb[off as usize] = (v, u);
                }
            }
            self.lane[l].last_addr = None;
        } else {
            let cols = 1u64 << self.cfg.geo.col_bits;
            let rows = 1u64 << self.cfg.geo.row_bits;
            let w = self.cfg.width.bytes() as u64;
            let a = (((bank as u64 * rows + row as u64) * cols + (col as u64 & (cols - 1))) * w) + l as u64;
            self.mem.write(a, v, u);
            self.lane[l].last_addr = Some(a);
        }
    }

    fn read_lane_byte(&self, l: usize, r: &RdBurst, beat: u32) -> (u8, u8) {
        let col = burst::column(r.col, r.bl, r.interleaved, r.wrap, beat);
        if self.cfg.kind == Kind::Nvm {
            let w = self.cfg.width.bytes() as u64;
            let rdb = self.cfg.opt.nvm.rdb_bytes as u64;
            let off = (col as u64 * w + l as u64) % rdb;
            let addr = r.nvm_base + off;
            let owba = self.mr.owba() as u64;
            if self.mr.owe && addr >= owba && addr < owba + 8192 {
                return self.ow.as_ref().unwrap().read_byte((addr - owba) as u32);
            }
            return self.banks[r.bank].rdb.get(off as usize).copied().unwrap_or((0, 0xFF));
        }
        let cols = 1u64 << self.cfg.geo.col_bits;
        let rows = 1u64 << self.cfg.geo.row_bits;
        let w = self.cfg.width.bytes() as u64;
        let a = (((r.bank as u64 * rows + r.row as u64) * cols + (col as u64 & (cols - 1))) * w) + l as u64;
        self.mem.read(a)
    }

    /// Compute the outputs for the current clock edge.
    fn drive_out(&mut self) {
        if self.last_edge_out == self.edge {
            return;
        }
        self.last_edge_out = self.edge;
        let n = self.edge;
        let lanes = self.cfg.width.lanes();
        let mut out = PinsOut::default();
        let dnv = self.cfg.opt.nvm.dnv && self.cfg.kind == Kind::Nvm;
        let mut done: Vec<usize> = Vec::new();
        // priority: the data beats of a burst, then the postamble of a burst (low), then the preamble of the next one (low): back to
        // back bursts keep the strobe toggling through the second burst's preamble window
        let mut data_active = false;
        for (ri, r) in self.rd.iter().enumerate() {
            let end = r.start + r.bl_eff as u64;
            if n > end {
                done.push(ri);
                continue;
            }
            if n >= r.start && n < end {
                data_active = true;
                for l in 0..lanes {
                    out.dqs_oe |= 1 << l;
                }
                let beat = (n - r.start) as u32;
                let high = beat.is_multiple_of(2);
                for l in 0..lanes {
                    if high {
                        out.dqs_t.val |= 1 << l;
                        out.dqs_c.val &= !(1 << l);
                    } else {
                        out.dqs_t.val &= !(1 << l);
                        out.dqs_c.val |= 1 << l;
                    }
                    let (v, u) = match r.mrr {
                        Some(MrrData::Val(x)) => if l == 0 && beat == 0 { (x, 0) } else { (0, 0) },
                        Some(MrrData::Undef) => if l == 0 && beat == 0 { (0, 0xFF) } else { (0, 0) },
                        Some(MrrData::Pattern(p)) => (if p[beat as usize & 3] == 1 { 0xFF } else { 0 }, 0),
                        None => if r.bad { (0, 0xFF) } else { self.read_lane_byte(l, r, beat) },
                    };
                    out.dq.val |= (v as u32 & !(u as u32)) << (8 * l);
                    out.dq.unk |= (u as u32) << (8 * l);
                    out.dq_oe |= 0xFF << (8 * l);
                    if dnv {
                        out.dm_oe |= 1 << l;
                    }
                }
            }
        }
        if !data_active {
            for r in self.rd.iter() {
                let end = r.start + r.bl_eff as u64;
                // preamble one clock before the first beat, postamble to the next rising edge after the last beat: strobe low
                let pre = r.start.saturating_sub(2);
                if (n >= pre && n < r.start) || n == end {
                    for l in 0..lanes {
                        out.dqs_oe |= 1 << l;
                        out.dqs_t.val &= !(1 << l);
                        out.dqs_c.val |= 1 << l;
                    }
                }
            }
        }
        for i in done.into_iter().rev() {
            self.rd.remove(i);
        }
        if out.dqs_oe != 0 {
            // the board may delay the read strobes by tDQSCK (Table 103): the resolved DQS pins show them up to tDQSCKmax later
            self.echo_until = self.echo_until.max(self.t + self.tm().tdqsck_max_ps + self.tm().tck_ps as u64);
        }
        self.out = out;
    }
}
