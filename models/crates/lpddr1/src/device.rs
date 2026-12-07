// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR1 device: pin-event interface (`eval`), command decode, bank / rank state, data path and the timing checker (LP2-LP6).
//!
//! Every limit the checker applies goes through `lps` / `lclk` under its name so that `tools/lpddr1/mutate.sh` can offset it
//! (`crate::mutation`). All times are picoseconds; a rule is checked on the real clock edges (no rounding).

use crate::burst::order;
use crate::command::{AddrMasks, CaFrame, Command, decode};
use crate::config::{CheckMode, Config, Width};
use crate::memory::Memory;
use crate::mr::{self, ModeRegisters, Status};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::Timings;
use std::collections::VecDeque;

#[cfg(feature = "mutation")]
fn lps(name: &str, v: i64) -> i64 {
    crate::mutation::ps(name, v)
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
fn lps(_name: &str, v: i64) -> i64 {
    v
}
#[cfg(feature = "mutation")]
fn lclk(name: &str, v: i64) -> i64 {
    crate::mutation::clk(name, v)
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
fn lclk(_name: &str, v: i64) -> i64 {
    v
}

// ---- tracked command / address pins: bit positions
const NCA: usize = 21;
const B_CKE: usize = 0;
const B_CS: usize = 1;
const B_RAS: usize = 2;
const B_CAS: usize = 3;
const B_WE: usize = 4;
const B_BA0: usize = 5;
const B_A0: usize = 7;

fn pack_ca(p: &PinsIn) -> (u32, u32) {
    let parts: [(Bits, usize, u32); 7] = [
        (p.cke, B_CKE, 1),
        (p.cs_n, B_CS, 1),
        (p.ras_n, B_RAS, 1),
        (p.cas_n, B_CAS, 1),
        (p.we_n, B_WE, 1),
        (p.ba, B_BA0, 2),
        (p.a, B_A0, 14),
    ];
    let (mut v, mut u) = (0u32, 0u32);
    for (b, pos, w) in parts {
        let m = (1u32 << w) - 1;
        v |= (b.val & m) << pos;
        u |= (b.unk & m) << pos;
    }
    (v, u)
}

fn ca_name(bit: usize) -> String {
    match bit {
        B_CKE => "CKE".into(),
        B_CS => "CS#".into(),
        B_RAS => "RAS#".into(),
        B_CAS => "CAS#".into(),
        B_WE => "WE#".into(),
        5 | 6 => format!("BA{}", bit - B_BA0),
        _ => format!("A{}", bit - B_A0),
    }
}

/// State of one bank (JESD209B §4 Table 8 note 7-8 definitions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    /// Precharged and tRP met.
    Idle,
    /// Precharge in progress (tRP not yet met).
    Precharging,
    /// ACTIVE registered, tRCD not yet met.
    Activating,
    /// Row open, tRCD met.
    Active,
    /// Read/write with auto precharge registered; the precharge has not begun.
    ApPending,
}

/// Power state of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifeState {
    /// Power applied, no CK edge with CKE high yet.
    Before,
    Up,
    PowerDown { active: bool },
    SelfRefresh,
    DeepPowerDown,
}

#[derive(Clone, Copy, Debug)]
enum Life {
    Before,
    Up,
    Pd { active: bool },
    Sr { entry_t: i64, pasr: u32, tcsr_max: Option<i32>, max_temp: i32 },
    Dpd,
}

#[derive(Clone, Debug, Default)]
struct Bank {
    open: Option<u32>,
    act_t: i64,
    pre_t: Option<i64>,
    /// Start time of a pending auto precharge.
    ap_start: Option<i64>,
    /// Earliest ACT after a write with auto precharge (tDAL).
    dal_t: Option<i64>,
    last_act_t: Option<i64>,
    ras_max_reported: bool,
}

#[derive(Clone, Debug, Default)]
struct InitTrack {
    start_t: Option<i64>,
    pre_all: bool,
    arefs: u32,
    mr: bool,
    emr: bool,
    done: bool,
}

#[derive(Clone, Copy, Debug)]
struct ReadBurst {
    /// Time of the READ command edge.
    t0: i64,
    /// Half-edge index of the first data beat.
    h0: u64,
    nbeats: u32,
    data: [Bits; 16],
    /// Preamble length in half clocks.
    pre_h: u64,
    end_t: i64,
}

#[derive(Clone, Copy, Debug)]
struct LastRead {
    cycle: u64,
    bank: u32,
    /// Pairs actually output (after truncation).
    out_pairs: u32,
    cl: u32,
}

#[derive(Clone, Copy, Debug)]
enum LastCas {
    Read { cycle: u64, ap: bool, pairs: u32 },
    Write,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AfterKind {
    Pre,
    Read,
}

#[derive(Clone, Copy, Debug)]
struct Beat {
    dq: Bits,
    dm: Option<bool>,
    t: i64,
    bad: bool,
}

#[derive(Clone, Debug)]
struct WriteBurst {
    cmd_cycle: u64,
    t0: i64,
    bank: u32,
    row: Option<u32>,
    col: u32,
    interleave: bool,
    bl: u32,
    nbeats: u32,
    beats: [[Option<Beat>; 16]; 4],
    poisoned: bool,
    after: Vec<(AfterKind, i64, Option<u32>, u64)>,
    deadline: i64,
    last_pair: Option<u64>,
}

impl WriteBurst {
    /// Nominal end of the data of the burst (the clock edge after the last pair).
    fn data_end(&self, tck: i64) -> i64 {
        self.t0 + (self.nbeats as i64 / 2 + 1) * tck
    }
}

#[derive(Clone, Debug, Default)]
struct Lane {
    state: Option<bool>,
    driven_since: i64,
    last_edge_t: Option<i64>,
    last_burst_edge_t: Option<i64>,
    /// (write id, fall time) of the last data edge of a burst: the postamble must last tWPST.
    post_watch: Option<i64>,
    last_dq_change: Option<i64>,
    captured_since_change: bool,
    last_capture: Option<(u64, usize, i64)>,
}

/// One LPDDR1 component.
#[derive(Clone)]
pub struct Device {
    cfg: Config,
    tm: Timings,
    masks: AddrMasks,
    tck: i64,
    t: i64,
    started: bool,
    pins: PinsIn,
    ck: Option<bool>,
    rises: VecDeque<i64>,
    n_rises: u64,
    last_fall_t: Option<i64>,
    cke_prev: bool,
    cke_pin_t: Option<i64>,
    cke_pin_level: Option<bool>,
    life: Life,
    exit_pending: bool,
    // pin tracking
    ca_val: u32,
    ca_unk: u32,
    ca_change: [Option<i64>; NCA],
    ca_relevant_mask: u32,
    ca_relevant_t: [i64; NCA],
    ca_changed_ever: u32,
    // registers and memory
    mr: ModeRegisters,
    mem: Memory,
    banks: [Bank; 4],
    init: InitTrack,
    init_rule: Rule,
    // windows
    blocked_until: i64,
    blocked_rule: Rule,
    ref_until: i64,
    mrs_until: i64,
    mrs_cycle: u64,
    srr_pending: Option<(i64, u64)>,
    srr_cycle: u64,
    srr_until: i64,
    last_ref_t: Option<i64>,
    ref_reported: bool,
    sr_exit_t: Option<i64>,
    last_act_any: Option<(i64, u32)>,
    first_mrs_t: Option<i64>,
    // data path
    reads: Vec<ReadBurst>,
    writes: Vec<WriteBurst>,
    last_rd: Option<LastRead>,
    last_cas: Option<LastCas>,
    done_writes: VecDeque<WriteBurst>,
    lanes: Vec<Lane>,
    out: PinsOut,
    ignore_until: i64,
    // clock tracking
    after_stop: bool,
    gap_pending: bool,
    temp_c: i32,
    // reporting
    violations: Vec<Violation>,
    fatal: Option<Violation>,
    cur_cmd: Option<&'static str>,
    trace: Option<Vec<String>>,
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let tm = Timings::resolve(&cfg);
        let g = cfg.geometry();
        let lanes = cfg.width.lanes();
        let mem = Memory::new(cfg.width.dq_bits(), g.cols(), cfg.options.uninit);
        let temp = cfg.options.temperature_c;
        let colpins = (1u32 << (g.col_bits - g.col_a11 as u32)) - 1;
        let masks = AddrMasks {
            row: (1u32 << g.row_bits) - 1,
            col: colpins | 1 << 10 | if g.col_a11 { 1 << 11 } else { 0 },
            mrs: mr::mr_rfu_mask(&cfg) | 0x7f,
        };
        Device {
            masks,
            tck: cfg.tck_ps as i64,
            tm,
            t: 0,
            started: false,
            pins: PinsIn::default(),
            ck: None,
            rises: VecDeque::new(),
            n_rises: 0,
            last_fall_t: None,
            cke_prev: false,
            cke_pin_t: None,
            cke_pin_level: None,
            life: Life::Before,
            exit_pending: false,
            ca_val: 0,
            ca_unk: 0,
            ca_change: [None; NCA],
            ca_relevant_mask: 0,
            ca_relevant_t: [i64::MIN; NCA],
            ca_changed_ever: 0,
            mr: ModeRegisters::default(),
            mem,
            banks: Default::default(),
            init: InitTrack::default(),
            init_rule: Rule::tINIT,
            blocked_until: i64::MIN,
            blocked_rule: Rule::tXP,
            ref_until: i64::MIN,
            mrs_until: i64::MIN,
            mrs_cycle: 0,
            srr_pending: None,
            srr_cycle: 0,
            srr_until: i64::MIN,
            last_ref_t: None,
            ref_reported: false,
            sr_exit_t: None,
            last_act_any: None,
            first_mrs_t: None,
            reads: Vec::new(),
            writes: Vec::new(),
            last_rd: None,
            last_cas: None,
            done_writes: VecDeque::new(),
            lanes: vec![Lane::default(); lanes],
            out: PinsOut::default(),
            ignore_until: i64::MIN,
            after_stop: false,
            gap_pending: false,
            temp_c: temp,
            violations: Vec::new(),
            fatal: None,
            cur_cmd: None,
            trace: None,
            cfg,
        }
    }

    // ------------------------------------------------------------------------------------------------ public API
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    /// The pristine limits (the checker may hold mutated ones under the `mutation` feature).
    pub fn timings(&self) -> &Timings {
        &self.tm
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
    pub fn violations(&self) -> &[Violation] {
        &self.violations
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.violations)
    }
    /// The first violation in `CheckMode::Strict`.
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn outputs(&self) -> PinsOut {
        let mut o = self.out;
        o.tq = self.tq_at(self.t);
        o
    }
    /// Number of CK rising edges seen.
    pub fn cycles(&self) -> u64 {
        self.n_rises
    }
    pub fn set_temperature_c(&mut self, c: i32) {
        self.temp_c = c;
        if let Life::Sr { max_temp, .. } = &mut self.life {
            *max_temp = (*max_temp).max(c);
        }
    }
    pub fn temperature_c(&self) -> i32 {
        self.temp_c
    }
    pub fn enable_trace(&mut self) {
        self.trace = Some(Vec::new());
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }
    pub fn life(&self) -> LifeState {
        match self.life {
            Life::Before => LifeState::Before,
            Life::Up => LifeState::Up,
            Life::Pd { active } => LifeState::PowerDown { active },
            Life::Sr { .. } => LifeState::SelfRefresh,
            Life::Dpd => LifeState::DeepPowerDown,
        }
    }
    /// Is initialization (§3.1) complete?
    pub fn initialized(&self) -> bool {
        self.init.done
    }
    pub fn bank_state(&self, ba: u32) -> BankState {
        self.bank_state_at(ba as usize, self.t)
    }
    pub fn open_row(&self, ba: u32) -> Option<u32> {
        self.banks[ba as usize].open
    }
    /// Complete every pending write (end of simulation).
    pub fn flush(&mut self) {
        let t = self.t;
        self.finalize_due(i64::MAX / 2);
        self.t = t;
    }

    fn tr(&mut self, f: impl FnOnce() -> String) {
        if self.trace.is_some() {
            let s = format!("{} ps: {}", self.t, f());
            if let Some(t) = self.trace.as_mut() {
                t.push(s);
            }
        }
    }

    fn report(&mut self, rule: Rule, bank: Option<u32>, detail: String) {
        let v = Violation {
            rule,
            t_ps: self.t.max(0) as u64,
            cycle: self.n_rises.saturating_sub(1),
            command: self.cur_cmd,
            bank,
            detail,
            src: rule.src(),
        };
        match self.cfg.options.check {
            CheckMode::Panic => panic!("{v}"),
            CheckMode::Strict => {
                if self.fatal.is_none() {
                    self.fatal = Some(v.clone());
                }
            }
            CheckMode::Report => {}
        }
        self.violations.push(v);
    }

    fn cycle(&self) -> u64 {
        self.n_rises.saturating_sub(1)
    }

    /// Time of rising edge `c` (extrapolated on the nominal clock outside the history).
    fn ck_time(&self, c: u64) -> i64 {
        if self.n_rises == 0 {
            return self.t + (c as i64) * self.tck;
        }
        let base = self.n_rises - self.rises.len() as u64;
        if c >= base && c < self.n_rises {
            self.rises[(c - base) as usize]
        } else if c >= self.n_rises {
            self.rises.back().copied().unwrap_or(self.t) + (c as i64 - self.n_rises as i64 + 1) * self.tck
        } else {
            self.rises.front().copied().unwrap_or(0) - (base as i64 - c as i64) * self.tck
        }
    }

    fn frac(&self, milli: i64) -> i64 {
        self.tm.frac_ps(milli)
    }

    // ------------------------------------------------------------------------------------------------ eval
    /// Evaluate the device at simulation time `t_ps` with the pin values `p` (call on every input change; time never decreases).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        let t = t_ps as i64;
        if self.started && t < self.t {
            panic!("lpddr1: time went backwards ({} -> {t})", self.t);
        }
        self.t = t;
        self.cur_cmd = None;
        if !self.started {
            self.started = true;
            self.pins = *p;
            (self.ca_val, self.ca_unk) = pack_ca(p);
            self.ck = ck_state(p);
            self.cke_pin_level = p.cke.level();
            self.cke_pin_t = Some(t);
            if self.ck == Some(true) {
                // the first call sees the clock already high: not a crossing
            }
        }
        self.finalize_due(t);
        self.cke_pin(t, p);
        self.track_ca(t, p);
        self.track_dq(t, p);
        let old_ck = self.ck;
        let prev = self.pins;
        self.pins = *p;
        match (p.ck.level(), p.ck_n.level()) {
            (Some(a), Some(b)) if a != b => self.ck = Some(a),
            (Some(_), Some(_)) => {}
            _ => {
                if matches!(self.life, Life::Up) && self.cke_prev && self.init.start_t.is_some() && self.ck.is_some() {
                    self.report(Rule::x_clock, None, "CK/CK# X/Z while CKE is high".into());
                    self.ck = None;
                    self.last_fall_t = None;
                }
            }
        }
        match (old_ck, self.ck) {
            (Some(false), Some(true)) => self.ck_rise(),
            (Some(true), Some(false)) => self.ck_fall(),
            _ => {}
        }
        self.track_dqs(&prev);
        let mut o = self.out;
        o.tq = self.tq_at(t);
        o
    }

    fn tq_at(&self, t: i64) -> Bits {
        if !self.cfg.options.opt_tq {
            return Bits::x(1);
        }
        match self.first_mrs_t {
            Some(m) if t >= m + lps("tTQ", self.tm.ttq) => Bits::bit(self.temp_c >= 85),
            _ => Bits::x(1),
        }
    }

    // ------------------------------------------------------------------------------------------------ CKE (pin level)
    fn cke_pin(&mut self, t: i64, p: &PinsIn) {
        let now = p.cke.level();
        if now == self.cke_pin_level && p.cke.unk == self.pins.cke.unk {
            return;
        }
        let before = self.cke_pin_level;
        if !matches!(self.life, Life::Before) {
            // tCKE: CKE high and low pulse width (Table 14)
            let lim = lps("tCKE", lclk("tCKE", self.tm.tcke_clk) * self.tck);
            if let (Some(prev), Some(since)) = (before, self.cke_pin_t)
                && now.is_some()
                && now != Some(prev)
                && t - since < lim
            {
                let w = if prev { "high" } else { "low" };
                self.report(Rule::tCKE, None, format!("CKE {w} pulse {} ps < tCKE {lim} ps", t - since));
            }
        }
        if now == Some(true) && before != Some(true) {
            // asynchronous self refresh exit (Table 3 CKE, §5.11)
            if let Life::Sr { entry_t, pasr, tcsr_max, max_temp } = self.life {
                self.sr_exit(t, entry_t, pasr, tcsr_max, max_temp);
            }
            if matches!(self.life, Life::Sr { .. } | Life::Dpd) {
                // unreachable for Sr (handled above); Dpd exits at the registering clock edge
            }
            if matches!(self.life, Life::Pd { .. } | Life::Dpd) {
                self.clock_running_check(t, "CKE rises");
            }
        }
        if now.is_none() && !matches!(self.life, Life::Before) && before.is_some() {
            self.report(Rule::x_cmd, None, "CKE X/Z".into());
        }
        if now.is_some() {
            self.cke_pin_level = now;
        }
        self.cke_pin_t = Some(t);
    }

    fn clock_running_check(&mut self, t: i64, what: &str) {
        let tck_max = lps("tCK(max)", self.tm.tck_max);
        let ok = self.rises.back().is_some_and(|&r| t - r <= tck_max);
        if !ok {
            self.report(Rule::CKE_clock, None, format!("{what} but no CK rising edge within tCK(max) {tck_max} ps"));
        }
    }

    fn sr_exit(&mut self, t: i64, entry_t: i64, pasr: u32, tcsr_max: Option<i32>, max_temp: i32) {
        let lim = lps("tSR(min)", self.tm.trfc);
        if t - entry_t < lim {
            self.report(Rule::tSR_min, None, format!("self refresh lasted {} ps < tRFC {lim} ps", t - entry_t));
        }
        self.clock_running_check(t, "CKE rises in self refresh");
        // PASR: the unrefreshed part of the array is lost (§3.2.2.1)
        self.pasr_loss(pasr);
        if let Some(mx) = tcsr_max
            && max_temp > mx
        {
            self.report(Rule::tcsr_range, None, format!("device temperature {max_temp} degC above the TCSR maximum {mx} degC during self refresh"));
            self.mem.destroy();
        }
        self.life = Life::Up;
        self.exit_pending = true;
        self.sr_exit_t = Some(t);
        self.blocked_until = t + lps("tXSR", self.tm.txsr);
        self.blocked_rule = Rule::tXSR;
        self.last_ref_t = Some(t);
        self.ref_reported = false;
        self.tr(|| "self refresh exit".into());
    }

    fn pasr_loss(&mut self, pasr: u32) {
        if !self.cfg.options.opt_pasr && !self.cfg.options.opt_pasr_fine {
            return;
        }
        let rb = self.cfg.geometry().row_bits;
        match pasr & 7 {
            1 => self.mem.destroy_region(2, 2, 0, 0),
            2 => {
                for b in 1..4 {
                    self.mem.destroy_region(3, b, 0, 0);
                }
            }
            5 => {
                for b in 1..4 {
                    self.mem.destroy_region(3, b, 0, 0);
                }
                self.mem.destroy_region(3, 0, 1 << (rb - 1), 1 << (rb - 1));
            }
            6 => {
                for b in 1..4 {
                    self.mem.destroy_region(3, b, 0, 0);
                }
                let m = 3u32 << (rb - 2);
                for v in 1..4u32 {
                    self.mem.destroy_region(3, 0, m, v << (rb - 2));
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------------------ CA pin tracking (tIS / tIH / tIPW)
    fn track_ca(&mut self, t: i64, p: &PinsIn) {
        let (v, u) = pack_ca(p);
        let changed = (v ^ self.ca_val) | (u ^ self.ca_unk);
        self.ca_val = v;
        self.ca_unk = u;
        if changed == 0 {
            return;
        }
        let tih = lps("tIH", self.tm.tih);
        let tipw = lps("tIPW", self.tm.tipw);
        let on = matches!(self.life, Life::Up | Life::Pd { .. } | Life::Sr { .. }) && self.cke_prev;
        let mut hold_bad = None;
        let mut pw_bad = None;
        for bit in 0..NCA {
            if (changed >> bit) & 1 == 0 {
                continue;
            }
            let rel = (self.ca_relevant_mask >> bit) & 1 == 1;
            if on
                && rel
                && let Some(&rt) = self.rises.back()
                && t - rt < tih
                && self.ca_relevant_t[bit] == rt
            {
                hold_bad.get_or_insert(bit);
            }
            if on
                && let Some(last) = self.ca_change[bit]
                && t - last < tipw
                && (bit == B_CKE || bit == B_CS || self.ca_relevant_t[bit] > last)
                && (self.ca_changed_ever >> bit) & 1 == 1
            {
                pw_bad.get_or_insert(bit);
            }
            self.ca_change[bit] = Some(t);
        }
        self.ca_changed_ever |= changed;
        if let Some(bit) = hold_bad {
            let rt = self.rises.back().copied().unwrap_or(0);
            self.report(Rule::tIH, None, format!("{} changed {} ps after CK (tIH {tih} ps)", ca_name(bit), t - rt));
        }
        if let Some(bit) = pw_bad {
            self.report(Rule::tIPW, None, format!("{} pulse narrower than tIPW {tipw} ps", ca_name(bit)));
        }
    }

    fn setup_check(&mut self, t: i64, mask: u32) {
        let tis = lps("tIS", self.tm.tis);
        for bit in 0..NCA {
            if (mask >> bit) & 1 == 0 {
                continue;
            }
            if let Some(last) = self.ca_change[bit]
                && t - last < tis
                && last > i64::MIN
                && self.ca_changed_ever >> bit & 1 == 1
            {
                self.report(Rule::tIS, None, format!("{} changed {} ps before CK (tIS {tis} ps)", ca_name(bit), t - last));
                return;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ write data pin tracking (tDS / tDH / tDIPW)
    fn lane_dq_mask(&self, l: usize) -> u32 {
        0xff << (8 * l)
    }

    fn track_dq(&mut self, t: i64, p: &PinsIn) {
        if self.out.dqs_oe != 0 || t < self.ignore_until {
            return;
        }
        let tdh = lps("tDH", self.tm.tdh);
        let tdipw = lps("tDIPW", self.tm.tdipw);
        for l in 0..self.lanes.len() {
            let ch = p.dq.diff(&self.pins.dq, self.lane_dq_mask(l)) | p.dm.diff(&self.pins.dm, 1 << l);
            if ch == 0 {
                continue;
            }
            if let Some((id, b, tc)) = self.lanes[l].last_capture
                && t - tc < tdh
            {
                if let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id)
                    && let Some(bt) = w.beats[l][b].as_mut()
                {
                    bt.bad = true;
                }
                self.report(Rule::tDH, None, format!("DQ/DM lane {l} changed {} ps after its DQS edge (tDH {tdh} ps)", t - tc));
            }
            if let Some(last) = self.lanes[l].last_dq_change
                && self.lanes[l].captured_since_change
                && t - last < tdipw
            {
                self.report(Rule::tDIPW, None, format!("DQ/DM lane {l} pulse {} ps narrower than tDIPW {tdipw} ps", t - last));
            }
            self.lanes[l].last_dq_change = Some(t);
            self.lanes[l].captured_since_change = false;
        }
    }

    // ------------------------------------------------------------------------------------------------ clock edges
    fn ck_fall(&mut self) {
        let t = self.t;
        if let Some(&r) = self.rises.back()
            && self.cke_prev
            && matches!(self.life, Life::Up)
            && self.init.start_t.is_some()
        {
            let high = t - r;
            let tck_max = lps("tCK(max)", self.tm.tck_max);
            if high > tck_max {
                self.report(Rule::ck_stop, None, format!("CK held high for {high} ps: a stopped clock must be held low"));
                self.gap_pending = true;
            } else {
                let lo = lps("tCH.min", self.frac(self.tm.tch_min));
                let hi = lps("tCH.max", self.frac(self.tm.tch_max));
                if high < lo || high > hi {
                    self.report(Rule::tCH, None, format!("CK high {high} ps outside [{lo}, {hi}] ps"));
                }
            }
        }
        self.last_fall_t = Some(t);
        let h = 2 * self.cycle() + 1;
        self.drive(h);
    }

    fn ck_rise(&mut self) {
        let t = self.t;
        let prev_rise = self.rises.back().copied();
        // ---- clock quality (CKE high at this and the previous edge)
        let mut legal_gap = false;
        let checks_on = matches!(self.life, Life::Up) && self.cke_prev && self.init.start_t.is_some();
        if checks_on && let Some(pr) = prev_rise {
            let period = t - pr;
            let tck_max = lps("tCK(max)", self.tm.tck_max);
            if period > tck_max || self.gap_pending {
                // a clock stop (§5.14): legal only when everything had completed at the last edge
                let busy = self.busy_until();
                if busy > pr && period > tck_max {
                    self.report(Rule::ck_stop, None, format!("clock stopped for {period} ps while an operation was still pending until {busy} ps (last edge {pr} ps)"));
                }
                if !self.init.done && period > tck_max {
                    self.report(Rule::ck_stop, None, "clock stop before initialization is complete".into());
                }
                legal_gap = true;
                self.after_stop = true;
                self.gap_pending = false;
            } else {
                let min = lps("tCK", self.tm.tck_min_for(self.mr.cl()));
                if period < min {
                    self.report(Rule::tCK, None, format!("clock period {period} ps < tCK {min} ps"));
                }
            }
            if !legal_gap && let Some(f) = self.last_fall_t {
                let low = t - f;
                let lo = lps("tCL.min", self.frac(self.tm.tcl_min));
                let hi = lps("tCL.max", self.frac(self.tm.tcl_max));
                if low < lo || low > hi {
                    self.report(Rule::tCL, None, format!("CK low {low} ps outside [{lo}, {hi}] ps"));
                }
            }
        }
        // ---- the edge
        self.rises.push_back(t);
        if self.rises.len() > 4096 {
            self.rises.pop_front();
        }
        self.n_rises += 1;
        self.refresh_check(t);
        self.ras_max_check(t);
        if self.exit_pending || matches!(self.life, Life::Sr { .. }) {
            // counted for the two clock pulses of tXSR
        }
        self.sample_edge();
        let h = 2 * self.cycle();
        self.drive(h);
    }

    /// The latest end of every operation in progress (tRCD, tWR, tRP, tRFC, tMRD, data bursts): the clock may stop only after it.
    fn busy_until(&self) -> i64 {
        let mut b = self.ref_until.max(self.mrs_until).max(self.blocked_until).max(self.srr_until);
        for bk in self.banks.iter() {
            if bk.open.is_some() {
                b = b.max(bk.act_t + self.tm.trcd);
            }
            if let Some(p) = bk.pre_t {
                b = b.max(p + self.tm.trp);
            }
            if let Some(a) = bk.ap_start {
                b = b.max(a + self.tm.trp);
            }
            if let Some(d) = bk.dal_t {
                b = b.max(d);
            }
        }
        for w in &self.done_writes {
            if let Some(lp) = w.last_pair {
                b = b.max(self.ck_time(w.cmd_cycle + 2 + lp) + self.tm.twr);
            }
        }
        for r in &self.reads {
            b = b.max(r.end_t);
        }
        for w in &self.writes {
            b = b.max(w.data_end(self.tck) + self.tm.twr);
        }
        b
    }

    fn ras_max_check(&mut self, t: i64) {
        let lim = lps("tRAS(max)", self.tm.tras_max);
        for i in 0..4 {
            let b = &self.banks[i];
            if b.open.is_some() && !b.ras_max_reported && t - b.act_t > lim {
                self.banks[i].ras_max_reported = true;
                self.report(Rule::tRAS_max, Some(i as u32), format!("row open for {} ps > tRAS(max) {lim} ps", t - self.banks[i].act_t));
            }
        }
    }

    /// Refresh interval (Table 14 note 30): at most 8 x tREFI between refresh commands (x0.25 at 85 degC and above, §3.2.4).
    fn refresh_limit(&self) -> i64 {
        let base = lps("tREFI(max)", 8 * self.tm.trefi);
        if self.temp_c >= 85 { base / 4 } else { base }
    }

    fn refresh_check(&mut self, t: i64) {
        if !self.init.done || !matches!(self.life, Life::Up | Life::Pd { .. }) || self.ref_reported {
            return;
        }
        if let Some(last) = self.last_ref_t {
            let lim = self.refresh_limit();
            if t - last > lim {
                self.ref_reported = true;
                self.report(Rule::tREFI_max, None, format!("{} ps since the last refresh > 8 x tREFI limit {lim} ps: array contents lost", t - last));
                self.mem.destroy();
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ the sampled edge (Table 5 + Table 7)
    fn frame(&self) -> CaFrame {
        let p = &self.pins;
        CaFrame { cke: p.cke, cs_n: p.cs_n, ras_n: p.ras_n, cas_n: p.cas_n, we_n: p.we_n, ba: p.ba, a: p.a }
    }

    fn sample_edge(&mut self) {
        let t = self.t;
        let f = self.frame();
        let cke = match f.cke.level() {
            Some(v) => v,
            None => {
                self.report(Rule::x_cmd, None, "CKE X/Z at a rising CK edge".into());
                self.cke_prev
            }
        };
        let was = self.cke_prev;
        self.ca_relevant_mask = 1 << B_CKE | 1 << B_CS;
        let dec = decode(&f, &self.masks);
        match self.life {
            Life::Before => {
                if cke {
                    self.life = Life::Up;
                    self.init.start_t = Some(t);
                    self.init_rule = Rule::tINIT;
                    self.cke_prev = true;
                    self.after_stop = false;
                    self.run_command(dec, t);
                } else {
                    self.cke_prev = false;
                }
            }
            Life::Up => {
                if cke && was {
                    self.run_command(dec, t);
                } else if cke && !was {
                    // first edge after an asynchronous self refresh exit
                    self.exit_pending = false;
                    self.cke_prev = true;
                    if let Ok(c) = dec
                        && !c.is_nop()
                    {
                        self.cur_cmd = Some(c.name());
                        self.report(Rule::CKE_exit, None, "self refresh exit must be registered with NOP or DESELECT".into());
                    }
                    self.run_command(dec, t);
                } else if !cke && was {
                    self.cke_entry(dec, t);
                } else {
                    self.cke_prev = false;
                }
            }
            Life::Pd { .. } => {
                if cke {
                    self.pd_exit(dec, t);
                }
                self.cke_prev = cke;
            }
            Life::Sr { .. } => {
                // exit is handled at the CKE pin change; a rising edge with CKE high before it cannot occur
                self.cke_prev = cke;
            }
            Life::Dpd => {
                if cke {
                    self.dpd_exit(dec, t);
                }
                self.cke_prev = cke;
            }
        }
        if cke {
            self.cke_prev = true;
        } else if matches!(self.life, Life::Up) {
            self.cke_prev = false;
        }
        // the pins registered at this edge are the ones the hold check protects
        self.ca_relevant_t = [self.ca_relevant_t[0]; NCA];
        for bit in 0..NCA {
            self.ca_relevant_t[bit] = if (self.ca_relevant_mask >> bit) & 1 == 1 { t } else { i64::MIN };
        }
        let mask = self.ca_relevant_mask;
        self.setup_check(t, mask);
    }

    fn pd_exit(&mut self, dec: Result<Command, crate::command::Undefined>, t: i64) {
        if let Ok(c) = dec {
            self.cur_cmd = Some(c.name());
            if !c.is_nop() {
                self.report(Rule::CKE_exit, None, "power-down exit must be registered with NOP or DESELECT".into());
            }
        }
        self.life = Life::Up;
        self.blocked_until = t + lps("tXP", self.tm.txp);
        self.blocked_rule = Rule::tXP;
        self.cke_prev = true;
        self.tr(|| "power-down exit".into());
    }

    fn dpd_exit(&mut self, dec: Result<Command, crate::command::Undefined>, t: i64) {
        if let Ok(c) = dec {
            self.cur_cmd = Some(c.name());
            if !c.is_nop() {
                self.report(Rule::CKE_exit, None, "deep power-down exit must be registered with NOP or DESELECT".into());
            }
        }
        self.life = Life::Up;
        self.cke_prev = true;
        self.init = InitTrack { start_t: Some(t), ..InitTrack::default() };
        self.init_rule = Rule::tDPD;
        self.last_ref_t = None;
        self.tr(|| "deep power-down exit".into());
    }

    /// A read burst is still being output or write data is still being received.
    fn data_busy(&self, t: i64) -> bool {
        self.reads.iter().any(|r| r.end_t > t) || self.writes.iter().any(|w| w.data_end(self.tck) > t)
    }

    fn quiescent(&self, t: i64) -> bool {
        if self.data_busy(t) || self.ref_until > t || self.mrs_until > t || self.srr_pending.is_some() || self.srr_until > t {
            return false;
        }
        (0..4).all(|i| matches!(self.bank_state_at(i, t), BankState::Idle | BankState::Active))
    }

    fn all_idle(&self, t: i64) -> bool {
        (0..4).all(|i| self.bank_state_at(i, t) == BankState::Idle) && !self.data_busy(t)
    }

    fn cke_entry(&mut self, dec: Result<Command, crate::command::Undefined>, t: i64) {
        let cmd = match dec {
            Ok(c) => c,
            Err(_) => {
                self.report(Rule::x_cmd, None, "command pins X/Z at a CKE-low entry edge".into());
                return;
            }
        };
        self.cur_cmd = Some(cmd.name());
        if !self.init.done {
            self.report(Rule::init_cke, None, "CKE low before initialization is complete".into());
        }
        match cmd {
            c if c.is_nop() => {
                if !self.quiescent(t) {
                    self.report(Rule::PD_entry, None, "power-down entered with an access, refresh or mode register load in progress, or a bank in transition".into());
                }
                let active = (0..4).any(|i| self.bank_state_at(i, t) == BankState::Active);
                self.life = Life::Pd { active };
                self.tr(|| format!("power-down entry (active {active})"));
            }
            Command::AutoRefresh => {
                self.window_check(&cmd, t);
                if !self.all_idle(t) {
                    self.report(Rule::SR_entry, None, "self refresh entered with a bank not idle (or tRP not met) or a burst in progress".into());
                }
                self.finish_refresh_state();
                let emr = self.mr.emr;
                let (pasr, tcsr_max) = match emr {
                    Some(e) => {
                        let tc = if self.cfg.options.opt_tcsr && !self.cfg.options.internal_tcsr { Some(mr::tcsr_code(e >> 3).0) } else { None };
                        (e & 7, tc)
                    }
                    None => (0, None),
                };
                self.life = Life::Sr { entry_t: t, pasr, tcsr_max, max_temp: self.temp_c };
                self.tr(|| "self refresh entry".into());
            }
            Command::BurstTerminate => {
                if !self.all_idle(t) {
                    self.report(Rule::DPD_entry, None, "deep power-down entered with a bank not idle or activity on the data bus".into());
                }
                self.mem.destroy();
                self.mr = ModeRegisters::default();
                self.life = Life::Dpd;
                self.tr(|| "deep power-down entry".into());
            }
            _ => {
                self.report(Rule::cmd_illegal, None, "CKE low with a command other than NOP/DESELECT, AUTO REFRESH or BURST TERMINATE".into());
            }
        }
        self.cke_prev = false;
    }

    fn finish_refresh_state(&mut self) {
        // a refresh is done by entering self refresh: the interval restarts at exit
        self.last_ref_t = None;
    }

    // ------------------------------------------------------------------------------------------------ bank state
    fn bank_state_at(&self, i: usize, now: i64) -> BankState {
        let b = &self.banks[i];
        if let Some(a) = b.ap_start {
            if a > now {
                return BankState::ApPending;
            }
            // the precharge began at `a`
            return if now < a + lps("tRP", self.tm.trp) { BankState::Precharging } else { BankState::Idle };
        }
        if b.open.is_some() {
            return if now < b.act_t + lps("tRCD", self.tm.trcd) { BankState::Activating } else { BankState::Active };
        }
        match b.pre_t {
            Some(p) if now < p + lps("tRP", self.tm.trp) => BankState::Precharging,
            _ => BankState::Idle,
        }
    }

    /// Convert an auto precharge whose start has passed into the precharging state.
    fn settle(&mut self, now: i64) {
        for i in 0..4 {
            if let Some(a) = self.banks[i].ap_start
                && a <= now
            {
                let b = &mut self.banks[i];
                b.open = None;
                b.pre_t = Some(a);
                b.ap_start = None;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ command execution
    fn run_command(&mut self, dec: Result<Command, crate::command::Undefined>, t: i64) {
        self.settle(t);
        let cmd = match dec {
            Ok(c) => c,
            Err(_) => {
                self.report(Rule::x_cmd, None, "CS#/RAS#/CAS#/WE# X/Z at a rising CK edge".into());
                return;
            }
        };
        self.cur_cmd = Some(cmd.name());
        if self.after_stop {
            self.after_stop = false;
            if !cmd.is_nop() {
                self.report(Rule::ck_restart, None, "the first command after a clock restart must be NOP or DESELECT".into());
            }
        }
        if cmd.is_nop() {
            return;
        }
        // which pins this command samples (for tIS / tIH)
        let mut mask = 1 << B_CKE | 1 << B_CS | 1 << B_RAS | 1 << B_CAS | 1 << B_WE;
        let ba = 3u32 << B_BA0;
        let abits = 0x3fffu32 << B_A0;
        match cmd {
            Command::Active { .. } | Command::Mrs { .. } => mask |= ba | abits,
            Command::Read { .. } | Command::Write { .. } => mask |= ba | abits,
            Command::Precharge { .. } => mask |= ba | 1 << (B_A0 + 10),
            Command::PrechargeAll => mask |= 1 << (B_A0 + 10),
            _ => {}
        }
        self.ca_relevant_mask = mask;
        if self.window_check(&cmd, t) {
            return;
        }
        match cmd {
            Command::Active { ba, row, x_addr } => self.cmd_act(ba, row, x_addr, t),
            Command::Read { ba, a, ap, x_addr } => self.cmd_read(ba, a, ap, x_addr, t),
            Command::Write { ba, a, ap, x_addr } => self.cmd_write(ba, a, ap, x_addr, t),
            Command::BurstTerminate => self.cmd_bst(t),
            Command::Precharge { ba, x_addr } => self.cmd_pre(Some(ba), x_addr, t),
            Command::PrechargeAll => self.cmd_pre(None, false, t),
            Command::AutoRefresh => self.cmd_ref(t),
            Command::Mrs { ba, op, x_addr } => self.cmd_mrs(ba, op, x_addr, t),
            Command::Deselect | Command::Nop => {}
        }
        self.init_progress(&cmd, t);
    }

    /// The windows and initialization gates that apply to every non-NOP command. `true` = the command is not executed.
    fn window_check(&mut self, cmd: &Command, t: i64) -> bool {
        // 200 us of clocks after power-up / deep power-down exit
        if let Some(s) = self.init.start_t.filter(|_| !self.init.done) {
            let wait = lps("tINIT", self.cfg.options.init_wait_ps as i64);
            if t - s < wait {
                let rule = self.init_rule;
                self.report(rule, None, format!("command {} ps after the first clock with CKE high (< {wait} ps)", t - s));
            }
        }
        if t < self.blocked_until {
            let rule = self.blocked_rule;
            let d = format!("command {} ps before the window ends ({} ps)", self.blocked_until - t, self.blocked_until);
            self.report(rule, None, d);
        }
        if let Some(x) = self.sr_exit_t.take() {
            let n = self.rises.iter().rev().take_while(|&&r| r >= x).count() as i64;
            // the current edge is already counted in `rises`? no: sample_edge runs before the edge is appended? it runs after, so exclude it
            let pulses = n - 1;
            let need = lclk("tXSR(clocks)", self.tm.txsr_pulses);
            if pulses < need {
                self.report(Rule::tXSR_clk, None, format!("{pulses} clock pulses since the self refresh exit < {need}"));
            }
        }
        if t < self.ref_until {
            let d = format!("command {} ps before tRFC ends", self.ref_until - t);
            self.report(Rule::tRFC, None, d);
        }
        let cyc = self.cycle();
        if cyc < self.mrs_cycle {
            let d = format!("command {} clocks before tMRD ends", self.mrs_cycle - cyc);
            self.report(Rule::tMRD, None, d);
        }
        if let Some((_, c0)) = self.srr_pending {
            if !matches!(cmd, Command::Read { .. }) {
                self.report(Rule::srr_seq, None, "only NOP and DESELECT are allowed between the SRR and its READ".into());
                self.srr_pending = None;
            } else {
                let lim = lclk("tSRR", self.tm.tsrr_clk);
                if ((cyc - c0) as i64) < lim {
                    self.report(Rule::tSRR, None, format!("READ {} clocks after the SRR < tSRR {lim} clocks", cyc - c0));
                }
            }
        }
        if cyc < self.srr_cycle {
            let d = format!("command {} clocks before tSRC ends", self.srr_cycle - cyc);
            self.report(Rule::tSRC, None, d);
        }
        false
    }

    fn init_progress(&mut self, cmd: &Command, t: i64) {
        let _ = t;
        if self.init.done {
            return;
        }
        match cmd {
            Command::PrechargeAll => self.init.pre_all = true,
            Command::AutoRefresh => {
                if self.init.pre_all {
                    self.init.arefs += 1;
                }
            }
            Command::Mrs { ba: 0, .. } if self.init.pre_all => self.init.mr = true,
            Command::Mrs { ba: 2, .. } if self.init.pre_all => self.init.emr = true,
            _ => {}
        }
        if self.init.pre_all && self.init.arefs >= 2 && self.init.mr && self.init.emr {
            self.init.done = true;
            if self.last_ref_t.is_none() {
                self.last_ref_t = Some(t);
            }
            self.tr(|| "initialization complete".into());
        }
    }

    /// Gate for ACTIVE/READ/WRITE/PRECHARGE(single)/BST/SRR before initialization is complete; PRECHARGE ALL first; AUTO REFRESH and MRS after it.
    fn init_gate(&mut self, cmd_kind: InitUse) -> bool {
        if self.init.done {
            return true;
        }
        match cmd_kind {
            InitUse::Operating => {
                self.report(Rule::init_incomplete, None, "command before initialization is complete (two AUTO REFRESH and both register loads, §3.1)".into());
                false
            }
            InitUse::Sequence => {
                if !self.init.pre_all {
                    self.report(Rule::init_seq, None, "AUTO REFRESH / MODE REGISTER SET before the initial PRECHARGE ALL (§3.1)".into());
                }
                true
            }
            InitUse::SinglePre => {
                self.report(Rule::init_seq, None, "the initialization PRECHARGE must be PRECHARGE ALL (§3.1 step 4)".into());
                true
            }
        }
    }

    fn all_banks_state_check(&mut self, t: i64, what: &str, st_rule: Rule) {
        for i in 0..4usize {
            match self.bank_state_at(i, t) {
                BankState::Idle => {}
                BankState::Precharging => {
                    let lim = self.tm.trp;
                    let pt = self.banks[i].ap_start.or(self.banks[i].pre_t).unwrap_or(t);
                    self.report(Rule::tRP, Some(i as u32), format!("{what} {} ps after the precharge < tRP {lim} ps", t - pt));
                }
                _ => self.report(st_rule, Some(i as u32), format!("{what} with bank {i} not idle")),
            }
        }
        if self.data_busy(t) {
            self.report(st_rule, None, format!("{what} with a burst in progress"));
        }
    }

    fn cmd_act(&mut self, ba: u32, row: u32, x_addr: bool, t: i64) {
        if !self.init_gate(InitUse::Operating) {
            return;
        }
        let i = ba as usize;
        if x_addr {
            self.report(Rule::x_cmd, Some(ba), "ACTIVE with X/Z bank or row address".into());
        }
        let mut st_bad = false;
        match self.bank_state_at(i, t) {
            BankState::Idle => {}
            BankState::Precharging => {
                let lim = lps("tRP", self.tm.trp);
                let pt = self.banks[i].ap_start.or(self.banks[i].pre_t).unwrap_or(t);
                if t - pt < lim {
                    self.report(Rule::tRP, Some(ba), format!("ACTIVE {} ps after the precharge < tRP {lim} ps", t - pt));
                }
            }
            _ => {
                st_bad = true;
                self.report(Rule::state, Some(ba), "ACTIVE to a bank that is open or whose auto precharge has not begun".into());
            }
        }
        if let Some(d) = self.banks[i].dal_t {
            let d = lps("tDAL", d);
            if t < d {
                self.report(Rule::tDAL, Some(ba), format!("ACTIVE {} ps before tDAL ends", d - t));
            }
        }
        if let Some(la) = self.banks[i].last_act_t {
            let lim = lps("tRC", self.tm.trc);
            if t - la < lim {
                self.report(Rule::tRC, Some(ba), format!("ACTIVE {} ps after the previous ACTIVE of the bank < tRC {lim} ps", t - la));
            }
        }
        // tRRD: against the latest ACTIVE of any other bank
        let lim = lps("tRRD", self.tm.trrd);
        let mut worst: Option<(i64, usize)> = None;
        for j in 0..4usize {
            if j != i
                && let Some(la) = self.banks[j].last_act_t
                && worst.is_none_or(|w| la > w.0)
            {
                worst = Some((la, j));
            }
        }
        if let Some((la, j)) = worst
            && t - la < lim
        {
            self.report(Rule::tRRD, Some(ba), format!("ACTIVE {} ps after the ACTIVE of bank {j} < tRRD {lim} ps", t - la));
        }
        if !st_bad {
            let rowm = row & ((1u32 << self.cfg.geometry().row_bits) - 1);
            let b = &mut self.banks[i];
            b.open = if x_addr { Some(u32::MAX) } else { Some(rowm) };
            b.act_t = t;
            b.pre_t = None;
            b.ap_start = None;
            b.dal_t = None;
            b.ras_max_reported = false;
        }
        self.banks[i].last_act_t = Some(t);
        self.last_act_any = Some((t, ba));
        self.tr(|| format!("ACTIVE ba {ba} row {row}"));
    }

    fn cl(&self) -> u32 {
        self.mr.cl().unwrap_or(3)
    }

    fn ap_access_check(&mut self, ba: u32, t: i64) {
        if !self.cfg.options.ap_access_check {
            return;
        }
        for j in 0..4usize {
            if j as u32 != ba
                && let Some(a) = self.banks[j].ap_start
                && t < a
            {
                self.report(Rule::ap_access, Some(ba), format!("READ/WRITE to another bank while bank {j} is in the access period of an auto precharge (ends {a} ps)"));
                return;
            }
        }
    }

    fn col_burst(&self, a: u32) -> (u32, u32) {
        let g = self.cfg.geometry();
        (g.col_of(a), self.mr.bl().unwrap_or(4))
    }

    fn cmd_read(&mut self, ba: u32, a: u32, ap: bool, x_addr: bool, t: i64) {
        let i = ba as usize;
        let cyc = self.cycle();
        // status register read: a READ to any bank/page after the SRR (§3.2.3)
        if self.srr_pending.take().is_some() {
            self.srr_read(t, cyc);
            return;
        }
        if !self.init_gate(InitUse::Operating) {
            return;
        }
        let mut bad = x_addr;
        if x_addr {
            self.report(Rule::x_cmd, Some(ba), "READ with X/Z bank or A10/column address".into());
        }
        bad |= self.cas_state_check(i, ba, "READ", t);
        self.ap_access_check(ba, t);
        // tWTR: against the last write data of any bank
        self.after_done(AfterKind::Read, t, cyc, None);
        for w in self.writes.iter_mut() {
            w.after.push((AfterKind::Read, t, None, cyc));
        }
        let (col, bl) = self.col_burst(a);
        let cl = self.cl();
        let pairs = bl / 2;
        // truncate the earlier read burst: the new READ X cycles after a read cuts it to X pairs (§5.5.1)
        self.truncate_read(cyc, None);
        // the data
        let row = self.banks[i].open;
        let inter = self.mr.interleave();
        let ord = order(bl, col & (bl - 1), inter);
        let mut data = [Bits::x(self.cfg.width.dq_bits()); 16];
        if !bad && let Some(row) = row.filter(|&r| r != u32::MAX) {
            for (k, off) in ord.iter().enumerate() {
                data[k] = self.mem.read(ba, row, (col & !(bl - 1)) | off);
            }
        }
        let h0 = 2 * (cyc + cl as u64 - 1);
        let pre_h = if cl == 2 { 1 } else { 2 };
        let end_t = t + (cl as i64 - 1 + pairs as i64) * self.tck;
        self.reads.push(ReadBurst { t0: t, h0, nbeats: bl, data, pre_h, end_t });
        self.last_rd = Some(LastRead { cycle: cyc, bank: ba, out_pairs: pairs, cl });
        self.last_cas = Some(LastCas::Read { cycle: cyc, ap, pairs });
        if ap && !bad {
            let start = (t + pairs as i64 * self.tck).max(self.banks[i].act_t + self.tm.tras);
            self.banks[i].ap_start = Some(start);
            self.banks[i].dal_t = None;
        }
        self.tr(|| format!("READ ba {ba} col {col} ap {ap} bl {bl} cl {cl}"));
    }

    /// Common READ/WRITE state check: the bank must be active with tRCD met. Returns true when the access is invalid.
    fn cas_state_check(&mut self, i: usize, ba: u32, what: &str, t: i64) -> bool {
        match self.bank_state_at(i, t) {
            BankState::Active => false,
            BankState::Activating => {
                let lim = lps("tRCD", self.tm.trcd);
                let d = format!("{what} {} ps after ACTIVE < tRCD {lim} ps", t - self.banks[i].act_t);
                self.report(Rule::tRCD, Some(ba), d);
                true
            }
            _ => {
                self.report(Rule::state, Some(ba), format!("{what} to a bank with no open row"));
                true
            }
        }
    }

    fn srr_read(&mut self, t: i64, cyc: u64) {
        let cl = self.cl();
        let (v, _) = mr::srr_word(&self.cfg, mr::srr_rate_code(self.temp_c));
        let w = self.cfg.width.dq_bits();
        let mask = if w >= 32 { u32::MAX } else { (1u32 << w) - 1 };
        let known = 0xffffu32 & mask;
        let mut data = [Bits::x(w); 16];
        data[0] = Bits::new(v & known, mask & !known);
        let h0 = 2 * (cyc + cl as u64 - 1);
        let pre_h = if cl == 2 { 1 } else { 2 };
        let end_t = t + (cl as i64) * self.tck;
        self.truncate_read(cyc, None);
        self.reads.push(ReadBurst { t0: t, h0, nbeats: 2, data, pre_h, end_t });
        self.last_rd = Some(LastRead { cycle: cyc, bank: 0, out_pairs: 1, cl });
        self.last_cas = None;
        self.srr_until = t + (cl as i64 + 1) * self.tck;
        self.srr_cycle = cyc + lclk("tSRC", cl as i64 + 1) as u64;
        self.tr(|| "SRR READ".into());
    }

    fn cmd_write(&mut self, ba: u32, a: u32, ap: bool, x_addr: bool, t: i64) {
        if !self.init_gate(InitUse::Operating) {
            return;
        }
        let i = ba as usize;
        let cyc = self.cycle();
        let mut bad = x_addr;
        if x_addr {
            self.report(Rule::x_cmd, Some(ba), "WRITE with X/Z bank or A10/column address".into());
        }
        bad |= self.cas_state_check(i, ba, "WRITE", t);
        self.ap_access_check(ba, t);
        // RD -> WR: the read must be completed or truncated (defined here: WRITE at or after the edge following the last data-out edge)
        if let Some(lr) = self.last_rd {
            let end_cycle = lr.cycle + lr.cl as u64 - 1 + lr.out_pairs as u64;
            let need = lclk("RD->WR", (end_cycle + 1) as i64);
            if (cyc as i64) < need {
                self.report(Rule::tRTW, Some(ba), format!("WRITE at cycle {cyc}, the read data end at cycle {end_cycle} (WRITE needs cycle {need})"));
            }
        }
        let (col, bl) = self.col_burst(a);
        // a new WRITE X cycles after a write cuts it to X pairs (§5.6.1)
        for w in self.writes.iter_mut() {
            let x = (cyc - w.cmd_cycle) as u32;
            if 2 * x < w.nbeats {
                w.nbeats = 2 * x;
            }
        }
        let row = self.banks[i].open.filter(|&r| r != u32::MAX);
        let nb = bl;
        let w = WriteBurst {
            cmd_cycle: cyc,
            t0: t,
            bank: ba,
            row,
            col,
            interleave: self.mr.interleave(),
            bl,
            nbeats: nb,
            beats: [[None; 16]; 4],
            poisoned: bad,
            after: Vec::new(),
            deadline: t + (nb as i64 / 2 + 2) * self.tck,
            last_pair: None,
        };
        self.writes.push(w);
        self.last_cas = Some(LastCas::Write);
        // a WRITE ends the read-burst bookkeeping for BURST TERMINATE
        if ap && !bad {
            let end = t + (1 + bl as i64 / 2) * self.tck;
            self.banks[i].ap_start = Some((end + self.tm.twr).max(self.banks[i].act_t + self.tm.tras));
            self.banks[i].dal_t = Some(end + self.tm.tdal_clk * self.tck);
        }
        self.tr(|| format!("WRITE ba {ba} col {col} ap {ap} bl {bl}"));
    }

    /// A command at cycle `cyc` cuts the last read burst to X = cyc - READ cycle pairs (§5.5.1 READ, §5.5.2 BURST TERMINATE, §5.5.4 PRECHARGE of its bank).
    fn truncate_read(&mut self, cyc: u64, bank: Option<u32>) {
        let tck = self.tck;
        let Some(lr) = self.last_rd.as_mut() else { return };
        if bank.is_some_and(|b| b != lr.bank) || cyc <= lr.cycle {
            return;
        }
        let x = (cyc - lr.cycle) as u32;
        if x >= lr.out_pairs {
            return;
        }
        lr.out_pairs = x;
        let h_first = 2 * (lr.cycle + lr.cl as u64 - 1);
        let cl = lr.cl as i64;
        if let Some(r) = self.reads.iter_mut().find(|r| r.h0 == h_first) {
            r.nbeats = r.nbeats.min(2 * x);
            r.end_t = r.t0 + (cl - 1 + x as i64) * tck;
        }
    }

    fn cmd_bst(&mut self, t: i64) {
        let _ = t;
        if !self.init_gate(InitUse::Operating) {
            return;
        }
        let cyc = self.cycle();
        match self.last_cas {
            Some(LastCas::Read { cycle, ap: false, pairs }) if cyc > cycle && (cyc - cycle) as u32 <= lclk("BST", pairs as i64) as u32 => {
                self.truncate_read(cyc, None);
            }
            _ => {
                self.report(Rule::bst_use, None, "BURST TERMINATE without a read burst without auto precharge in progress".into());
            }
        }
    }

    fn cmd_pre(&mut self, ba: Option<u32>, x_addr: bool, t: i64) {
        let all = ba.is_none();
        if !self.init.done && !all {
            let _ = self.init_gate(InitUse::SinglePre);
        }
        if x_addr {
            self.report(Rule::x_cmd, ba, "PRECHARGE with X/Z bank address or A10".into());
            return;
        }
        let cyc = self.cycle();
        let targets: Vec<usize> = match ba {
            Some(b) => vec![b as usize],
            None => (0..4).collect(),
        };
        for &i in &targets {
            let bank = i as u32;
            match self.bank_state_at(i, t) {
                BankState::Active | BankState::Activating => {
                    let ras = lps("tRAS", self.tm.tras);
                    let g = t - self.banks[i].act_t;
                    if g < ras {
                        self.report(Rule::tRAS, Some(bank), format!("PRECHARGE {g} ps after ACTIVE < tRAS {ras} ps"));
                    }
                    let rmax = lps("tRAS(max)", self.tm.tras_max);
                    if g > rmax && !self.banks[i].ras_max_reported {
                        self.banks[i].ras_max_reported = true;
                        self.report(Rule::tRAS_max, Some(bank), format!("row open for {g} ps > tRAS(max) {rmax} ps"));
                    }
                    self.after_done(AfterKind::Pre, t, cyc, Some(bank));
                    let b = &mut self.banks[i];
                    b.open = None;
                    b.pre_t = Some(t);
                    b.ap_start = None;
                    b.dal_t = None;
                }
                BankState::ApPending if !all => {
                    self.report(Rule::state, Some(bank), "PRECHARGE to a bank whose auto precharge is pending".into());
                }
                // Idle / Precharging: NOP (§5.7)
                _ => {}
            }
            // a read of the bank is truncated: X pairs after the READ (§5.5.4)
            self.truncate_read(cyc, Some(bank));
        }
        for w in self.writes.iter_mut() {
            if all || ba == Some(w.bank) {
                w.after.push((AfterKind::Pre, t, ba, 0));
            }
        }
        self.tr(|| format!("PRECHARGE {:?}", ba));
    }

    fn cmd_ref(&mut self, t: i64) {
        if !self.init.done {
            let _ = self.init_gate(InitUse::Sequence);
        }
        self.all_banks_state_check(t, "AUTO REFRESH", Rule::state);
        // refresh interval (Table 14 note 30)
        if let Some(last) = self.last_ref_t {
            let lim = self.refresh_limit();
            if t - last > lim && !self.ref_reported {
                self.report(Rule::tREFI_max, None, format!("{} ps since the last refresh > limit {lim} ps: array contents lost", t - last));
                self.mem.destroy();
            }
        }
        self.ref_reported = false;
        self.last_ref_t = Some(t);
        self.ref_until = t + lps("tRFC", self.tm.trfc);
        self.tr(|| "AUTO REFRESH".into());
    }

    fn cmd_mrs(&mut self, ba: u32, op: u32, x_addr: bool, t: i64) {
        if !self.init.done {
            let _ = self.init_gate(InitUse::Sequence);
        }
        if x_addr {
            self.report(Rule::x_cmd, Some(ba), "MODE REGISTER SET with X/Z bank or op-code".into());
            return;
        }
        self.all_banks_state_check(t, "MODE REGISTER SET", Rule::state);
        if self.first_mrs_t.is_none() {
            self.first_mrs_t = Some(t);
        }
        self.mrs_until = t + self.tm.tmrd_clk * self.tck;
        self.mrs_cycle = self.cycle() + lclk("tMRD", self.tm.tmrd_clk) as u64;
        match ba {
            0b00 => self.write_mr(op),
            0b10 => self.write_emr(op),
            0b01 => {
                if !self.cfg.options.opt_srr {
                    self.report(Rule::opt_feature, None, "status register read (SRR) is not implemented by this part".into());
                }
                if op != 0 {
                    self.report(Rule::mr_reserved, None, format!("SRR register select {op:#x}: only register 0 is defined"));
                }
                self.srr_pending = Some((t, self.cycle()));
            }
            _ => self.report(Rule::cmd_illegal, None, "MODE REGISTER SET with BA1:BA0 = 11 (reserved)".into()),
        }
        self.tr(|| format!("MRS ba {ba} op {op:#x}"));
    }

    fn write_mr(&mut self, op: u32) {
        let cfg = self.cfg.clone();
        if op & mr::mr_rfu_mask(&cfg) != 0 {
            self.report(Rule::mr_reserved, None, format!("mode register RFU bits set (op-code {op:#x})"));
        }
        let (bl, st) = mr::bl_code(op);
        if st == Status::Reserved {
            self.report(Rule::mr_reserved, None, format!("burst length code {} is reserved", op & 7));
        } else if bl == Some(16) && !cfg.options.opt_bl16 {
            self.report(Rule::opt_feature, None, "burst length 16 is not implemented by this part".into());
        }
        let (cl, st) = mr::cl_code(op >> 4);
        match (cl, st) {
            (None, _) => self.report(Rule::mr_reserved, None, format!("CAS latency code {} is reserved", op >> 4 & 7)),
            (Some(n), _) => {
                if cfg.cl_row(n).is_none() {
                    self.report(Rule::mr_cl, None, format!("CL = {n} has no clock window in Table 14 for {}", cfg.grade.name()));
                } else if !cfg.cl_legal(n) {
                    self.report(Rule::opt_feature, None, format!("CL = {n} is not implemented by this part"));
                } else if (cfg.tck_ps as i64) < self.tm.tck_min_for(Some(n)) {
                    self.report(Rule::tCK, None, format!("CL = {n} needs tCK >= {} ps, the clock is {} ps", self.tm.tck_min_for(Some(n)), cfg.tck_ps));
                }
            }
        }
        self.mr.mr = Some(op);
        if self.init.pre_all || self.init.done {
            self.init.mr = true;
        }
    }

    fn write_emr(&mut self, op: u32) {
        let cfg = self.cfg.clone();
        if op & mr::emr_rfu_mask(&cfg) != 0 {
            self.report(Rule::mr_reserved, None, format!("extended mode register RFU bits set (op-code {op:#x})"));
        }
        let (p, st) = mr::pasr_code(op);
        if st == Status::Reserved {
            self.report(Rule::mr_reserved, None, format!("PASR code {} is reserved", op & 7));
        } else if (matches!(p, Some((1, 2)) | Some((1, 4))) && !cfg.options.opt_pasr) || (matches!(p, Some((1, 8)) | Some((1, 16))) && !cfg.options.opt_pasr_fine) {
            self.report(Rule::opt_feature, None, "this PASR setting is not implemented by this part".into());
        }
        if (op >> 3 & 3) != 0 && !cfg.options.opt_tcsr {
            // 00 = 70 degC is also the "no TCSR" setting: only the other codes are an optional feature use
            self.report(Rule::opt_feature, None, "TCSR is not implemented by this part".into());
        }
        let (d, st) = mr::ds_code(op >> 5, cfg.options.io_1v2);
        match (d, st) {
            (None, _) => self.report(Rule::mr_reserved, None, format!("drive strength code {} is reserved", op >> 5 & 7)),
            (Some("quarter" | "octant"), _) if !cfg.options.opt_ds_small => self.report(Rule::opt_feature, None, "quarter/octant drive strength is not implemented by this part".into()),
            (Some("three-quarters"), _) if !cfg.options.opt_ds_34 && !cfg.options.io_1v2 => {
                self.report(Rule::opt_feature, None, "three-quarters drive strength is not implemented by this part".into())
            }
            _ => {}
        }
        self.mr.emr = Some(op);
        if self.init.pre_all || self.init.done {
            self.init.emr = true;
        }
    }

    // ------------------------------------------------------------------------------------------------ outputs (read bursts)
    /// The outputs at half-edge `h` (2 x rising edge index, +1 on the falling edge).
    fn drive(&mut self, h: u64) {
        let was_driving = self.out.dqs_oe != 0;
        let w = self.cfg.width.dq_bits();
        let wm = if w >= 32 { u32::MAX } else { (1u32 << w) - 1 };
        let mut dq: Option<Bits> = None;
        let mut dqs_level: Option<bool> = None;
        for r in &self.reads {
            if h >= r.h0 && h < r.h0 + r.nbeats as u64 {
                let k = (h - r.h0) as usize;
                dq = Some(r.data[k]);
                dqs_level = Some(k.is_multiple_of(2));
            } else if dqs_level.is_none() && h + r.pre_h >= r.h0 && h < r.h0 {
                dqs_level = Some(false);
            }
        }
        self.reads.retain(|r| h < r.h0 + r.nbeats as u64);
        let nl = self.lanes.len() as u32;
        let lane_mask = (1u32 << nl) - 1;
        let mut o = PinsOut::default();
        if let Some(l) = dqs_level {
            o.dqs_oe = lane_mask;
            o.dqs = Bits::known(if l { lane_mask } else { 0 });
        }
        if let Some(d) = dq {
            o.dq_oe = wm;
            o.dq = d;
        }
        self.out = o;
        if was_driving && o.dqs_oe == 0 {
            self.ignore_until = self.t + self.cfg.options.out_delay_ps as i64;
            for l in self.lanes.iter_mut() {
                l.state = None;
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ write strobes and data
    fn track_dqs(&mut self, prev: &PinsIn) {
        let t = self.t;
        let _ = prev;
        if self.out.dqs_oe != 0 || t < self.ignore_until {
            return;
        }
        let p = self.pins;
        for l in 0..self.lanes.len() {
            let st = p.dqs.get(l as u32);
            let old = self.lanes[l].state;
            if st == old {
                continue;
            }
            // postamble: DQS must stay low for tWPST after the last data edge of a burst
            if let Some(fall_t) = self.lanes[l].post_watch.take() {
                let gap = t - fall_t;
                let lim = lps("tWPST", self.frac(self.tm.twpst_min));
                if gap < lim {
                    self.report(Rule::tWPST, None, format!("write postamble {gap} ps < tWPST {lim} ps (lane {l})"));
                    if let Some(w) = self.writes.last_mut() {
                        w.poisoned |= false;
                    }
                }
            }
            if old.is_none() {
                self.lanes[l].driven_since = t;
            }
            self.lanes[l].state = st;
            if let (Some(o), Some(n)) = (old, st)
                && o != n
            {
                self.capture_dqs(l, n);
            } else if old.is_none() && st == Some(true) {
                // DQS undriven -> high: a rising edge without a preamble
                self.capture_dqs(l, true);
            }
        }
    }

    fn capture_dqs(&mut self, l: usize, rising: bool) {
        let t = self.t;
        let tck = self.tck;
        self.lanes[l].last_edge_t = Some(t);
        self.lanes[l].last_capture = None;
        let on = matches!(self.life, Life::Up);
        let mut found: Option<(usize, usize)> = None;
        let mut best = i64::MAX;
        for (wi, w) in self.writes.iter().enumerate() {
            let d = t - w.t0;
            let (p, b) = if rising {
                let p = (d + tck / 2).div_euclid(tck) - 1;
                (p, 2 * p)
            } else {
                let p = d.div_euclid(tck) - 1;
                (p, 2 * p + 1)
            };
            if p < 0 || b < 0 || b >= w.nbeats as i64 || w.beats[l][b as usize].is_some() {
                continue;
            }
            let nominal = w.t0 + (p + 1) * tck + if rising { 0 } else { tck / 2 };
            let dist = (t - nominal).abs();
            if dist < best {
                best = dist;
                found = Some((wi, b as usize));
            }
        }
        let Some((wi, b)) = found else {
            if on {
                self.report(Rule::wr_strobe, None, format!("DQS lane {l} {} edge with no write burst expecting it", if rising { "rising" } else { "falling" }));
            }
            return;
        };
        // setup: DQ/DM stable for tDS before the DQS edge
        let tds = lps("tDS", self.tm.tds);
        let mut bad = false;
        if let Some(c) = self.lanes[l].last_dq_change
            && t - c < tds
        {
            bad = true;
            self.report(Rule::tDS, None, format!("DQ/DM lane {l} changed {} ps before its DQS edge (tDS {tds} ps)", t - c));
        }
        let dq = self.pins.dq.masked(self.lane_dq_mask(l));
        let dm = self.pins.dm.get(l as u32);
        let id = self.writes[wi].cmd_cycle;
        let nbeats = self.writes[wi].nbeats as usize;
        self.writes[wi].beats[l][b] = Some(Beat { dq, dm, t, bad });
        if b == 0 {
            // fresh preamble: the lane was undriven since the last burst
            let fresh = self.lanes[l].last_burst_edge_t.is_none_or(|e| self.lanes[l].driven_since > e);
            if fresh {
                let pre = t - self.lanes[l].driven_since;
                let lim = lps("tWPRE", self.frac(self.tm.twpre));
                if pre < lim {
                    self.report(Rule::tWPRE, None, format!("write preamble {pre} ps < tWPRE {lim} ps (lane {l})"));
                }
                let first_edge = self.ck_time(self.writes[wi].cmd_cycle + 1);
                let setup = lps("tWPRES", self.tm.twpres);
                if self.lanes[l].driven_since > first_edge - setup {
                    self.report(Rule::tWPRES, None, format!("DQS lane {l} driven {} ps after the CK edge of the first data pair (tWPRES {setup} ps)", self.lanes[l].driven_since - first_edge));
                }
            }
        }
        if b + 1 == nbeats {
            self.lanes[l].post_watch = Some(t);
        }
        self.lanes[l].last_capture = Some((id, b, t));
        self.lanes[l].last_burst_edge_t = Some(t);
        self.lanes[l].captured_since_change = true;
    }

    /// A PRECHARGE / READ against the finished writes: the data pairs whose recovery (tWR from the clock edge after the pair, tWTR clocks) is not met
    /// are reported and stored as X (the pairs after the command must be masked, §5.6.2, §5.6.3).
    fn after_done(&mut self, kind: AfterKind, t: i64, cyc: u64, bank: Option<u32>) {
        let twr = lps("tWR", self.tm.twr);
        let twtr = lclk("tWTR", self.tm.twtr_clk);
        let mut found: Vec<(usize, Rule, u32, String, Vec<bool>)> = Vec::new();
        for (wi, w) in self.done_writes.iter().enumerate() {
            let Some(lp) = w.last_pair else { continue };
            if kind == AfterKind::Pre && bank.is_some_and(|b| b != w.bank) {
                continue;
            }
            let ec = w.cmd_cycle + 2 + lp;
            let (viol, rule, detail) = match kind {
                AfterKind::Pre => {
                    let e = self.ck_time(ec);
                    (t < e + twr, Rule::tWR, format!("PRECHARGE {} ps after the last unmasked write data < tWR {twr} ps (the pairs after the PRECHARGE must be masked)", t - e))
                }
                AfterKind::Read => (
                    (cyc as i64) < ec as i64 + twtr,
                    Rule::tWTR,
                    format!("READ {} clocks after the last unmasked write data < tWTR {twtr} clocks (the pairs after the READ must be masked)", cyc as i64 - ec as i64),
                ),
            };
            if viol {
                let pb: Vec<bool> = (0..w.nbeats as usize / 2 + 1)
                    .map(|p| match kind {
                        AfterKind::Pre => self.ck_time(w.cmd_cycle + 2 + p as u64) + twr > t,
                        AfterKind::Read => (w.cmd_cycle + 2 + p as u64) as i64 + twtr > cyc as i64,
                    })
                    .collect();
                found.push((wi, rule, w.bank, detail, pb));
            }
        }
        for (wi, rule, b, d, pb) in found {
            let saved = self.cur_cmd;
            self.report(rule, Some(b), d);
            self.cur_cmd = saved;
            let w = self.done_writes[wi].clone();
            let n = w.nbeats as usize;
            self.commit_write(&w, &vec![false; n], &pb, true);
        }
    }

    /// Finalize the writes whose data window has ended.
    fn finalize_due(&mut self, now: i64) {
        let mut i = 0;
        while i < self.writes.len() {
            if self.writes[i].deadline <= now {
                let w = self.writes.remove(i);
                self.finalize_write(w);
            } else {
                i += 1;
            }
        }
    }

    fn finalize_write(&mut self, mut w: WriteBurst) {
        let tck = self.tck;
        let n = w.nbeats as usize;
        let bank = Some(w.bank);
        let saved = self.cur_cmd;
        self.cur_cmd = Some("WRITE");
        let dqss_min = lps("tDQSS.min", self.frac(self.tm.tdqss_min));
        let dqss_max = lps("tDQSS.max", self.frac(self.tm.tdqss_max));
        let dsh = lps("tDSH", self.frac(self.tm.tdsh));
        let dss = lps("tDSS", self.frac(self.tm.tdss));
        let dqsh = lps("tDQSH", self.frac(self.tm.tdqsh_min));
        let dqsl = lps("tDQSL", self.frac(self.tm.tdqsl_min));
        let mut errs: Vec<(Rule, String)> = Vec::new();
        let mut bad = vec![false; n];
        for l in 0..self.lanes.len() {
            let missing: Vec<usize> = (0..n).filter(|&i| w.beats[l][i].is_none()).collect();
            if !missing.is_empty() {
                errs.push((Rule::wr_strobe, format!("lane {l}: no DQS edge for beats {missing:?}")));
                for &m in &missing {
                    bad[m] = true;
                }
            }
            for (i, slot) in w.beats[l].iter().enumerate().take(n) {
                let Some(b) = *slot else { continue };
                if b.bad {
                    bad[i] = true;
                }
                let te = b.t;
                let pair = i as u64 / 2;
                if i % 2 == 0 {
                    let ck = self.ck_time(w.cmd_cycle + 1 + pair);
                    let d = te - ck;
                    if d < dqss_min - tck || d > dqss_max - tck {
                        errs.push((Rule::tDQSS, format!("lane {l} pair {pair}: DQS {} ps after the CK edge of the data (tDQSS window [{}, {}] ps after the WRITE edge+1)", d, dqss_min - tck, dqss_max - tck)));
                        bad[i] = true;
                    }
                    if i > 0
                        && let Some(pb) = w.beats[l][i - 1]
                    {
                        let low = te - pb.t;
                        if low < dqsl {
                            errs.push((Rule::tDQSL, format!("lane {l}: DQS low {low} ps before beat {i} < tDQSL {dqsl} ps")));
                            bad[i] = true;
                        }
                    }
                } else {
                    let prev_ck = self.ck_time(w.cmd_cycle + 1 + pair);
                    let next_ck = self.ck_time(w.cmd_cycle + 2 + pair);
                    if te - prev_ck < dsh {
                        errs.push((Rule::tDSH, format!("lane {l} beat {i}: DQS falling {} ps after CK < tDSH {dsh} ps", te - prev_ck)));
                        bad[i] = true;
                    }
                    if next_ck - te < dss {
                        errs.push((Rule::tDSS, format!("lane {l} beat {i}: DQS falling {} ps before CK < tDSS {dss} ps", next_ck - te)));
                        bad[i] = true;
                    }
                    if let Some(pb) = w.beats[l][i - 1] {
                        let high = te - pb.t;
                        if high < dqsh {
                            errs.push((Rule::tDQSH, format!("lane {l}: DQS high {high} ps at beat {i} < tDQSH {dqsh} ps")));
                            bad[i] = true;
                        }
                    }
                }
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for (r, d) in errs {
            if seen.insert((r, d.clone())) {
                self.report(r, bank, d);
            }
        }
        // unmasked data and X on DQ / DM
        let mut xs = false;
        for l in 0..self.lanes.len() {
            for i in 0..n {
                if let Some(b) = w.beats[l][i] {
                    match b.dm {
                        None => xs = true,
                        Some(false) if b.dq.unk != 0 => xs = true,
                        _ => {}
                    }
                }
            }
        }
        if xs {
            self.report(Rule::x_data, bank, "X/Z on DQ of an unmasked beat or on DM in a write burst".into());
        }
        // last written (unmasked) pair: tWR / tWTR are measured from the clock edge after it
        let mut last_pair: Option<u64> = None;
        for i in 0..n {
            let any = (0..self.lanes.len()).any(|l| w.beats[l][i].is_some_and(|b| b.dm != Some(true)));
            if any {
                last_pair = Some(i as u64 / 2);
            }
        }
        // deferred truncation checks (a PRECHARGE / READ issued while the data was still arriving)
        let mut pair_bad = vec![false; n.div_ceil(2) + 1];
        if let Some(lp) = last_pair {
            let e = self.ck_time(w.cmd_cycle + 2 + lp);
            let twr = lps("tWR", self.tm.twr);
            let twtr = lclk("tWTR", self.tm.twtr_clk);
            let ec = w.cmd_cycle + 2 + lp;
            for (kind, tc, tb, cc) in &w.after {
                match kind {
                    AfterKind::Pre => {
                        if (tb.is_none() || *tb == Some(w.bank)) && *tc < e + twr {
                            self.report(Rule::tWR, bank, format!("PRECHARGE {} ps after the last unmasked write data < tWR {twr} ps (the pairs after the PRECHARGE must be masked)", tc - e));
                            for (p, v) in pair_bad.iter_mut().enumerate() {
                                if self.ck_time(w.cmd_cycle + 2 + p as u64) + twr > *tc {
                                    *v = true;
                                }
                            }
                        }
                    }
                    AfterKind::Read => {
                        if (*cc as i64) < ec as i64 + twtr {
                            self.report(Rule::tWTR, bank, format!("READ {} clocks after the last unmasked write data < tWTR {twtr} clocks (the pairs after the READ must be masked)", *cc as i64 - ec as i64));
                            for (p, v) in pair_bad.iter_mut().enumerate() {
                                if (w.cmd_cycle + 2 + p as u64) as i64 + twtr > *cc as i64 {
                                    *v = true;
                                }
                            }
                        }
                    }
                }
            }
        }
        self.commit_write(&w, &bad, &pair_bad, false);
        w.last_pair = last_pair;
        self.done_writes.push_back(w);
        if self.done_writes.len() > 16 {
            self.done_writes.pop_front();
        }
        self.cur_cmd = saved;
    }

    /// Store the data of a finished write; `only_pairs`: write X for the pairs flagged in `pair_bad` and leave the rest alone.
    fn commit_write(&mut self, w: &WriteBurst, bad: &[bool], pair_bad: &[bool], only_pairs: bool) {
        let Some(row) = w.row else { return };
        let bl = w.bl;
        let ord = order(bl, w.col & (bl - 1), w.interleave);
        let base = w.col & !(bl - 1);
        for (i, off) in ord.iter().enumerate().take((w.nbeats as usize).min(16)) {
            if only_pairs && !pair_bad.get(i / 2).copied().unwrap_or(false) {
                continue;
            }
            let mut word = Bits::default();
            let mut mask = 0u32;
            for l in 0..self.lanes.len() {
                let m = self.lane_dq_mask(l);
                match w.beats[l][i] {
                    None => {
                        word.unk |= m;
                        mask |= m;
                    }
                    Some(b) => {
                        let masked = b.dm == Some(true);
                        if masked {
                            continue;
                        }
                        let mut d = b.dq.masked(m);
                        if b.dm.is_none() || w.poisoned || bad[i] || b.bad || pair_bad.get(i / 2).copied().unwrap_or(false) {
                            d = Bits { val: 0, unk: m };
                        }
                        word.val |= d.val & m;
                        word.unk |= d.unk & m;
                        mask |= m;
                    }
                }
            }
            if mask != 0 {
                self.mem.write(w.bank, row, base | off, word, mask);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum InitUse {
    Operating,
    Sequence,
    SinglePre,
}

fn ck_state(p: &PinsIn) -> Option<bool> {
    match (p.ck.level(), p.ck_n.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}

/// Width helper for callers.
pub fn dq_width(w: Width) -> u32 {
    w.dq_bits()
}
