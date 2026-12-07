// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR1 device model core (JESD79F): pin sampling, clock, bank state machines, the command checks, initialization, refresh, power down and
//! self refresh, mode registers, OCD and ODT. The data path (write capture, read drive) lives in `data.rs`.

use crate::command::{self, Command};
use crate::config::{CheckMode, Config, Geometry, Width};
use crate::data::{Lane, ReadBurst, WriteBurst};
use crate::memory::Memory;
use crate::mr::{self, ModeRegisters};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::{Latency, Timings, nck_ceil};
use std::collections::VecDeque;

pub(crate) const B_CKE: u32 = 0;
pub(crate) const B_CS: u32 = 1;
pub(crate) const B_RAS: u32 = 2;
pub(crate) const B_CAS: u32 = 3;
pub(crate) const B_WE: u32 = 4;
pub(crate) const B_BA0: u32 = 5;
pub(crate) const B_A0: u32 = 8; // A0..A15 -> 8..23
pub(crate) const NCA: usize = 24;

fn pack_ca(p: &PinsIn) -> (u64, u64) {
    let (mut v, mut u) = (0u64, 0u64);
    let mut put = |bit: u32, b: Bits, n: u32| {
        v |= (b.val as u64 & ((1u64 << n) - 1)) << bit;
        u |= (b.unk as u64 & ((1u64 << n) - 1)) << bit;
    };
    put(B_CKE, p.cke, 1);
    put(B_CS, p.cs_n, 1);
    put(B_RAS, p.ras_n, 1);
    put(B_CAS, p.cas_n, 1);
    put(B_WE, p.we_n, 1);
    put(B_BA0, p.ba, 3);
    put(B_A0, p.a, 16);
    (v, u)
}

pub(crate) fn ca_name(bit: u32) -> String {
    match bit {
        B_CKE => "CKE".into(),
        B_CS => "CS#".into(),
        B_RAS => "RAS#".into(),
        B_CAS => "CAS#".into(),
        B_WE => "WE#".into(),
        5..=7 => format!("BA{}", bit - B_BA0),
        8..=23 => format!("A{}", bit - B_A0),
        _ => "A15".into(),
    }
}

/// State of one bank (JESD79F §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    /// ACT registered, tRCD not yet elapsed.
    Activating,
    Active,
    Reading,
    Writing,
    /// RDA / WRA registered: the internal precharge has not begun yet.
    AutoPrecharge,
    Precharging,
}

/// State of the rank (JESD79F §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankState {
    PowerOn,
    /// CKE high, initialization sequence in progress (§3.3.1 steps d-l).
    Initialization,
    Idle,
    BanksActive,
    Refreshing,
    PrechargePowerDown,
    ActivePowerDown,
    SelfRefresh,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Bank {
    pub row: Option<u32>,
    pub act: Option<u64>,
    /// Cycle the (last) precharge begins (future for a pending auto precharge).
    pub pre: Option<u64>,
    /// nRP that applies after `pre`.
    pub pre_n: i64,
    /// The pending precharge is the auto precharge of a WRA (tDAL) rather than of an RDA.
    pub pre_from_wra: bool,
    /// Cycle of the end of the last write data (tWR reference): cmd + WL + BL/2.
    pub last_wr_end: Option<u64>,
    pub last_wr: Option<(u32, u32, u32)>,
    pub rd_busy_until: u64,
    pub wr_busy_until: u64,
    pub tras_max_reported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rank {
    PowerOn,
    Init,
    Active,
    PowerDown { entry: u64, active: bool },
    SelfRefresh { entry: u64 },
}

/// Initialization tracking (Functional Description, Initialization).
#[derive(Clone, Debug, Default)]
pub(crate) struct InitTrack {
    pub cke_high_t: u64,
    pub cke_high_cycle: u64,
    /// Bitmask of the registers written between the first and the second PRECHARGE ALL: 1 = EMRS DLL enable, 2 = MRS with DLL reset.
    pub p1: u32,
    pub pall1: bool,
    pub pall2: bool,
    pub refs: u32,
    pub mrs_final: bool,
    pub complete: bool,
}

/// A literal limit of the checker; with the `mutation` feature `DDR1_MUTATE=lit:<key>:+-1` offsets it by one.
#[inline(always)]
pub(crate) fn lit(key: &str, v: i64) -> i64 {
    v + crate::mutation::lit_delta(key)
}

/// The DDR1 device model. `Clone` gives snapshots.
#[derive(Clone)]
pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) geo: Geometry,
    pub(crate) tm: Timings,
    pub(crate) tm_true: Timings,
    pub(crate) mr: ModeRegisters,
    pub(crate) lat: Latency,
    pub(crate) mem: Memory,
    pub(crate) banks: Vec<Bank>,
    pub(crate) rank: Rank,
    pub(crate) init: InitTrack,
    // time and pins
    pub(crate) t: u64,
    pub(crate) t0: u64,
    pub(crate) started: bool,
    pub(crate) pins: PinsIn,
    pub(crate) ca_val: u64,
    pub(crate) ca_unk: u64,
    pub(crate) ca_change: [u64; NCA],
    pub(crate) ca_changed_ever: u64,
    pub(crate) ca_relevant_t: [u64; NCA],
    pub(crate) ca_relevant_mask: u64,
    // clock
    pub(crate) ck: Option<bool>,
    pub(crate) cyc: u64,
    pub(crate) tck_ps: i64,
    pub(crate) rise_t: Option<u64>,
    pub(crate) fall_t: Option<u64>,
    pub(crate) rises: VecDeque<(u64, u64)>,
    pub(crate) stable: u64,
    pub(crate) stable_since_t: u64,
    pub(crate) ck_x_reported: bool,
    // CKE
    pub(crate) cke_prev: bool,
    pub(crate) cke_edge: u64,
    /// Cycle at which CKE last was registered high (PDX / SRX / init) and low (PDE / SRE).
    pub(crate) cke_hi_cycle: Option<u64>,
    pub(crate) cke_lo_cycle: Option<u64>,
    // history
    pub(crate) last_mrs: Option<u64>,
    /// Cycle of the last READ command and the end cycle (whole clocks) of its burst after truncation.
    pub(crate) last_rd: Option<(u64, u64)>,
    pub(crate) last_wr: Option<(u64, u32)>,
    pub(crate) last_act: Option<u64>,
    pub(crate) last_ref_cycle: Option<u64>,
    pub(crate) ref_until: u64,
    pub(crate) srx: Option<u64>,
    pub(crate) pdx: Option<u64>,
    /// Cycle of the last MRS with a DLL reset (A8 = 1).
    pub(crate) dll_rst: Option<u64>,
    pub(crate) last_ref_t: Option<u64>,
    pub(crate) refresh_reported: bool,
    // data path
    pub(crate) reads: Vec<ReadBurst>,
    pub(crate) writes: Vec<WriteBurst>,
    pub(crate) lanes: Vec<Lane>,
    pub(crate) driving: bool,
    pub(crate) cur_half: u64,
    pub(crate) out: PinsOut,
    // checker
    pub(crate) viol: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) cmd_viol: Vec<Rule>,
    pub(crate) cur_cmd: Option<&'static str>,
    pub(crate) trace: Option<Vec<String>>,
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let geo = cfg.geometry();
        let tm_true = Timings::resolve(&cfg);
        let tm = Timings::resolve_checker(&cfg);
        let lanes = cfg.width.lanes();
        let mem = Memory::new(1 << geo.col_bits, cfg.width.dq_bits(), cfg.options.uninit);
        let tck = cfg.tck_ps as i64;
        let mut d = Device {
            geo,
            tm,
            tm_true,
            mr: ModeRegisters::default(),
            lat: Latency::default(),
            mem,
            banks: vec![Bank::default(); geo.banks as usize],
            rank: Rank::PowerOn,
            init: InitTrack::default(),
            t: 0,
            t0: 0,
            started: false,
            pins: PinsIn::default(),
            ca_val: 0,
            ca_unk: 0,
            ca_change: [0; NCA],
            ca_changed_ever: 0,
            ca_relevant_t: [u64::MAX; NCA],
            ca_relevant_mask: 0,
            ck: None,
            cyc: 0,
            tck_ps: tck,
            rise_t: None,
            fall_t: None,
            rises: VecDeque::new(),
            stable: 0,
            stable_since_t: 0,
            ck_x_reported: false,
            cke_prev: false,
            cke_edge: 0,
            cke_hi_cycle: None,
            cke_lo_cycle: None,
            last_mrs: None,
            last_rd: None,
            last_wr: None,
            last_act: None,
            last_ref_cycle: None,
            ref_until: 0,
            srx: None,
            pdx: None,
            dll_rst: None,
            last_ref_t: None,
            refresh_reported: false,
            reads: Vec::new(),
            writes: Vec::new(),
            lanes: vec![Lane::default(); lanes],
            driving: false,
            cur_half: 0,
            out: PinsOut::default(),
            viol: Vec::new(),
            fatal: None,
            cmd_viol: Vec::new(),
            cur_cmd: None,
            trace: None,
            cfg,
        };
        d.recompute_latency();
        d
    }

    pub fn enable_trace(&mut self) {
        self.trace = Some(Vec::new());
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }
    pub(crate) fn trace_line(&mut self, f: impl FnOnce() -> String) {
        if let Some(t) = &mut self.trace {
            t.push(format!("@{} ps cyc {}: {}", self.t, self.cyc, f()));
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    /// The pristine timings (a mutated limit lives only inside the checker).
    pub fn timings(&self) -> &Timings {
        &self.tm_true
    }
    pub fn latency(&self) -> &Latency {
        &self.lat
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
        self.cyc
    }
    pub fn tck_ps(&self) -> u32 {
        self.tck_ps as u32
    }
    pub fn init_complete(&self) -> bool {
        self.init.complete
    }
    pub fn bank_state(&self, ba: u32) -> BankState {
        let b = &self.banks[ba as usize];
        let now = self.cyc;
        if b.row.is_some() {
            if b.rd_busy_until > now {
                return BankState::Reading;
            }
            if b.wr_busy_until > now {
                return BankState::Writing;
            }
            return match b.act {
                Some(a) if (now as i64) < a as i64 + self.nrcd() => BankState::Activating,
                _ => BankState::Active,
            };
        }
        match b.pre {
            Some(p) if p > now => BankState::AutoPrecharge,
            Some(p) if (now as i64) < p as i64 + b.pre_n => BankState::Precharging,
            _ => BankState::Idle,
        }
    }

    pub fn rank_state(&self) -> RankState {
        match self.rank {
            Rank::PowerOn => RankState::PowerOn,
            Rank::Init => RankState::Initialization,
            Rank::PowerDown { active, .. } => {
                if active { RankState::ActivePowerDown } else { RankState::PrechargePowerDown }
            }
            Rank::SelfRefresh { .. } => RankState::SelfRefresh,
            Rank::Active => {
                if self.cyc < self.ref_until {
                    RankState::Refreshing
                } else if self.banks.iter().all(|b| b.row.is_none()) {
                    RankState::Idle
                } else {
                    RankState::BanksActive
                }
            }
        }
    }

    // ------------------------------------------------------------------ reporting

    pub(crate) fn report(&mut self, rule: Rule, bank: Option<u32>, detail: String) {
        let v = Violation { rule, t_ps: self.t, cycle: self.cyc, command: self.cur_cmd, bank, detail, src: rule.src() };
        self.cmd_viol.push(rule);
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

    /// `now >= since + nck` for the rule (with the mutation hook on the final limit); reports otherwise. `None` since = never happened.
    pub(crate) fn need(&mut self, rule: Rule, since: Option<u64>, nck: i64, bank: Option<u32>, what: &str) -> bool {
        let nck = nck + crate::mutation::rule_delta(rule.name());
        match since {
            Some(s) if (self.cyc as i64) < s as i64 + nck => {
                let d = format!("{what}: {} nCK after the reference (need {nck})", self.cyc as i64 - s as i64);
                self.report(rule, bank, d);
                false
            }
            _ => true,
        }
    }

    pub(crate) fn tck(&self) -> i64 {
        self.tck_ps
    }

    /// Time of CK rising edge number `cycle` (extrapolated past the last one).
    pub(crate) fn ck_time(&self, cycle: u64) -> i64 {
        if let Some(&(c, t)) = self.rises.back() {
            if cycle >= c {
                return t as i64 + (cycle - c) as i64 * self.tck_ps;
            }
            if let Some(&(_, tt)) = self.rises.iter().rev().find(|(cc, _)| *cc == cycle) {
                return tt as i64;
            }
            if let Some(&(c0, t0)) = self.rises.front() {
                return t0 as i64 - (c0 - cycle) as i64 * self.tck_ps;
            }
            return t as i64 - (c - cycle) as i64 * self.tck_ps;
        }
        self.t as i64 + cycle as i64 * self.tck_ps
    }

    pub(crate) fn nrcd(&self) -> i64 {
        nck_ceil(self.tm.trcd_ps, self.tck_ps)
    }
    pub(crate) fn nrp(&self) -> i64 {
        nck_ceil(self.tm.trp_ps, self.tck_ps)
    }
    pub(crate) fn nck(&self, name: &str) -> i64 {
        self.tm.t(name).nck
    }
    pub(crate) fn nrfc(&self) -> i64 {
        nck_ceil(self.tm.trfc_ps, self.tck_ps)
    }
    pub(crate) fn bl(&self) -> i64 {
        self.mr.bl().unwrap_or(4) as i64
    }

    pub(crate) fn lane_dq_mask(&self, lane: usize) -> u32 {
        match self.cfg.width {
            Width::X16 => 0xff << (8 * lane),
            w => (1 << w.dq_bits()) - 1,
        }
    }
    pub(crate) fn dq_mask(&self) -> u32 {
        (1u32 << self.cfg.width.dq_bits()) - 1
    }

    pub(crate) fn recompute_latency(&mut self) {
        let cl_x2 = self.mr.cl_x2().map_or(self.lat.cl_x2, |c| c as i64);
        let bl = self.mr.bl().map_or(self.lat.bl, |b| b as i64);
        self.lat = Latency { cl_x2, bl };
    }

    // ------------------------------------------------------------------ eval

    /// Evaluate at time `t_ps` with the current input pins (DD2): call on every input change. Idempotent for repeated calls with the same time and
    /// pins. Returns the outputs (they change only at CK crossings).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if self.started && t_ps < self.t {
            panic!("ddr1: time went backwards ({} -> {t_ps})", self.t);
        }
        self.t = t_ps;
        self.cur_cmd = None;
        if !self.started {
            self.started = true;
            self.t0 = t_ps;
            self.pins = *p;
            (self.ca_val, self.ca_unk) = pack_ca(p);
            self.ck = ck_state(p);
            self.cke_edge = t_ps;
        }
        self.track_ca(t_ps, p);
        self.track_dq(t_ps, p);
        let old_ck = self.ck;
        let prev_pins = self.pins;
        self.pins = *p;
        match (p.ck_t.level(), p.ck_c.level()) {
            (Some(a), Some(b)) if a != b => {
                self.ck = Some(a);
                self.ck_x_reported = false;
            }
            (Some(_), Some(_)) => {}
            _ => {
                if !self.ck_x_reported && self.cke_prev && matches!(self.rank, Rank::Active | Rank::Init) {
                    self.ck_x_reported = true;
                    self.report(Rule::x_clock, None, "CK/CK# X/Z while CKE is high".into());
                }
            }
        }
        match (old_ck, self.ck) {
            (Some(false), Some(true)) => self.ck_rise(),
            (Some(true), Some(false)) => self.ck_fall(),
            _ => {}
        }
        self.track_dqs(p, &prev_pins);
        self.out
    }

    fn track_ca(&mut self, t: u64, p: &PinsIn) {
        let (v, u) = pack_ca(p);
        let changed = (v ^ self.ca_val) | (u ^ self.ca_unk);
        self.ca_val = v;
        self.ca_unk = u;
        if changed == 0 {
            return;
        }
        let receivers_on = matches!(self.rank, Rank::Active | Rank::Init | Rank::PowerDown { .. } | Rank::SelfRefresh { .. });
        let tih = self.tm.t("tIH(base)").ps as u64;
        let tipw = self.tm.t("tIPW").ps as u64;
        let mut hold_bad: Option<u32> = None;
        let mut pw_bad: Option<u32> = None;
        for bit in 0..NCA as u32 {
            if (changed >> bit) & 1 == 0 {
                continue;
            }
            let rel = (self.ca_relevant_mask >> bit) & 1 == 1;
            if receivers_on
                && rel
                && let Some(rt) = self.rise_t
                && t - rt < tih
                && self.ca_relevant_t[bit as usize] == rt
            {
                hold_bad.get_or_insert(bit);
            }
            let last = self.ca_change[bit as usize];
            let sampled_between = self.ca_relevant_t[bit as usize] != u64::MAX && self.ca_relevant_t[bit as usize] > last;
            if receivers_on
                && (self.ca_changed_ever >> bit) & 1 == 1
                && t - last < tipw
                && (bit == B_CKE || bit == B_CS || sampled_between)
            {
                pw_bad.get_or_insert(bit);
            }
            self.ca_change[bit as usize] = t;
        }
        self.ca_changed_ever |= changed;
        if let Some(bit) = hold_bad {
            let rt = self.rise_t.unwrap_or(0);
            self.report(Rule::tIH, None, format!("{} changed {} ps after CK (tIH {tih} ps)", ca_name(bit), t - rt));
        }
        if let Some(bit) = pw_bad {
            self.report(Rule::tIPW, None, format!("{} pulse narrower than tIPW {tipw} ps", ca_name(bit)));
        }
    }

    // ------------------------------------------------------------------ clock

    fn period_good(&self, period: i64) -> bool {
        let (jmin, jmax) = self.tm.jit;
        period >= self.tck() + jmin && period <= self.tck() + jmax
    }

    fn ck_fall(&mut self) {
        let t = self.t;
        self.fall_t = Some(t);
        // CK high pulse width (tCH)
        if let Some(rt) = self.rise_t {
            let high = (t - rt) as i64;
            self.check_pulse(high, "tCH", Rule::tCH_abs, true);
        }
        self.update_outputs(2 * self.cyc + 1);
    }

    fn check_pulse(&mut self, w: i64, row: &str, rule: Rule, high: bool) {
        if !matches!(self.rank, Rank::Active | Rank::Init) || self.stable == 0 {
            return;
        }
        let (mn, mx) = self.tm.frac(row);
        let tck = self.tck_ps as i128;
        let bad_lo = mn.is_some_and(|m| (w as i128) * 1_000_000 < m as i128 * tck);
        let bad_hi = mx.is_some_and(|m| (w as i128) * 1_000_000 > m as i128 * tck);
        if bad_lo || bad_hi {
            let what = if high { "CK high" } else { "CK low" };
            self.report(rule, None, format!("{what} pulse {w} ps outside [{:?}, {:?}] x tCK", mn, mx));
        }
    }

    fn ck_rise(&mut self) {
        let t = self.t;
        self.cyc += 1;
        let prev = self.rise_t;
        self.rise_t = Some(t);
        self.rises.push_back((self.cyc, t));
        if self.rises.len() > 64 {
            self.rises.pop_front();
        }
        let mut good = false;
        if let Some(pr) = prev {
            let period = (t - pr) as i64;
            good = self.period_good(period);
            let checked = matches!(self.rank, Rank::Active | Rank::Init) && self.stable > 0;
            if !good && checked {
                self.report(Rule::tCK_abs, None, format!("clock period {period} ps outside tCK {} + [{}, {}] ps", self.tck(), self.tm.jit.0, self.tm.jit.1));
            }
            if let Some(ft) = self.fall_t
                && ft > pr
            {
                self.check_pulse((t - ft) as i64, "tCL", Rule::tCL_abs, false);
            }
        }
        if good {
            if self.stable == 0 {
                self.stable_since_t = prev.unwrap_or(t);
            }
            self.stable += 1;
        } else {
            self.stable = 0;
        }
        self.ca_relevant_mask = 0;
        self.sample_edge();
        self.update_outputs(2 * self.cyc);
    }

    // ------------------------------------------------------------------ sampling at CK rise

    fn level(b: Bits) -> Option<bool> {
        b.level()
    }

    fn sample_edge(&mut self) {
        let p = self.pins;
        let t = self.t;
        let n = self.cyc;
        let cke = Self::level(p.cke);
        // CKE X
        let cke_hi = match cke {
            Some(v) => v,
            None => {
                if matches!(self.rank, Rank::Active | Rank::Init | Rank::PowerDown { .. } | Rank::SelfRefresh { .. }) {
                    self.report(Rule::x_cmd, None, "CKE is X/Z".into());
                }
                self.cke_prev
            }
        };
        let rt = t;
        // setup of the always-relevant pins
        self.ca_relevant_mask |= (1 << B_CKE) | (1 << B_CS);
        self.ca_relevant_t[B_CKE as usize] = rt;
        self.ca_relevant_t[B_CS as usize] = rt;
        let cmd_present = p.cs_n.level() != Some(true);
        if cmd_present {
            for bit in [B_RAS, B_CAS, B_WE] {
                self.ca_relevant_mask |= 1 << bit;
                self.ca_relevant_t[bit as usize] = rt;
            }
        }
        let dec = command::decode(p.cs_n, p.ras_n, p.cas_n, p.we_n, p.ba, p.a);
        if cmd_present && !dec.x_ctl {
            for bit in B_BA0..B_BA0 + 3 {
                self.ca_relevant_mask |= 1 << bit;
                self.ca_relevant_t[bit as usize] = rt;
            }
            for bit in B_A0..B_A0 + 16 {
                self.ca_relevant_mask |= 1 << bit;
                self.ca_relevant_t[bit as usize] = rt;
            }
        }
        // tIS: a relevant pin that changed within tIS before the edge
        let tis = self.tm.t("tIS(base)").ps as u64;
        let receivers_on = matches!(self.rank, Rank::Active | Rank::Init | Rank::PowerDown { .. } | Rank::SelfRefresh { .. } | Rank::PowerOn);
        if receivers_on && self.ca_changed_ever != 0 {
            let mut worst: Option<u32> = None;
            for bit in 0..NCA as u32 {
                if (self.ca_relevant_mask >> bit) & 1 == 1 && (self.ca_changed_ever >> bit) & 1 == 1 && t - self.ca_change[bit as usize] < tis {
                    worst.get_or_insert(bit);
                }
            }
            if let Some(bit) = worst
                && !matches!(self.rank, Rank::PowerOn)
            {
                self.report(Rule::tIS, None, format!("{} changed {} ps before CK (tIS {tis} ps)", ca_name(bit), t - self.ca_change[bit as usize]));
            }
        }
        let cke_was = self.cke_prev;
        self.refresh_watch();
        self.cur_cmd = Some(dec.cmd.abbr());
        self.cmd_viol.clear();
        if dec.x_ctl {
            self.report(Rule::x_cmd, None, "CS#/RAS#/CAS#/WE# is X/Z".into());
        } else if dec.x_addr && cke_hi && cke_was {
            self.report(Rule::x_cmd, None, "BA/A is X/Z where the command needs a defined level".into());
        }
        let cmd = if dec.x_ctl { Command::Illegal } else { dec.cmd };
        self.cke_step(n, cke_was, cke_hi, cmd);
        self.cke_prev = cke_hi;
        self.cur_cmd = None;
    }

    fn cke_step(&mut self, n: u64, was: bool, now: bool, cmd: Command) {
        match self.rank {
            Rank::PowerOn => {
                if now {
                    self.begin_init(n, cmd);
                } else {
                    // clock must run; nothing else to do
                }
            }
            Rank::Init | Rank::Active => {
                if was && now {
                    self.exec(n, cmd);
                } else if was && !now {
                    self.cke_fall(n, cmd);
                } else if !was && now {
                    // CKE was low in Init/Active without a power-down entry (init_cke already reported)
                    self.exec(n, cmd);
                }
            }
            Rank::PowerDown { entry, active } => {
                if now {
                    self.pdx_step(n, cmd, entry, active);
                }
            }
            Rank::SelfRefresh { entry } => {
                if now {
                    self.srx_step(n, cmd, entry);
                }
            }
        }
    }

    // ------------------------------------------------------------------ initialization (§3.3.1)

    fn begin_init(&mut self, n: u64, cmd: Command) {
        let t = self.t;
        let need_ps = lit("init.clock_ps", self.cfg.options.init_clock_ps as i64);
        let stable_for = if self.stable > 0 { t as i64 - self.stable_since_t as i64 } else { 0 };
        if stable_for < need_ps {
            self.report(Rule::init_clock, None, format!("CKE high after {stable_for} ps of stable clock (need {need_ps} ps)"));
        }
        if !matches!(cmd, Command::Nop | Command::Des) {
            self.report(Rule::init_clock, None, "the command at the CKE rising edge is not NOP / DES".into());
        }
        self.rank = Rank::Init;
        self.init.cke_high_t = t;
        self.init.cke_high_cycle = n;
        self.cke_hi_cycle = Some(n);
    }

    fn exec_init(&mut self, n: u64, cmd: Command) -> bool {
        // returns true when the command is handled by the init logic and must not be executed normally
        if self.init.complete {
            return false;
        }
        match cmd {
            Command::Nop | Command::Des => true,
            Command::Mrs { .. } => false,
            _ => {
                if !self.init.pall1 {
                    if cmd == Command::PreAll {
                        self.init.pall1 = true;
                        self.mark_pre_all(n);
                        return true;
                    }
                    self.report(Rule::init_order, None, format!("{} before the first PRECHARGE ALL", cmd.abbr()));
                    return true;
                }
                false
            }
        }
    }

    fn init_mrs(&mut self, sel: u32, op: u32) {
        let i = &mut self.init;
        let mut msg: Option<(Rule, String)> = None;
        if !i.pall1 {
            msg = Some((Rule::init_order, "MRS / EMRS before the first PRECHARGE ALL".into()));
        } else if !i.pall2 {
            match sel {
                1 => {
                    if op & 1 == 0 {
                        i.p1 |= 1;
                    } else {
                        msg = Some((Rule::init_order, "the EMRS before the second PRECHARGE ALL must enable the DLL (A0 = 0)".into()));
                    }
                }
                0 => {
                    if op & 0x100 != 0 {
                        if i.p1 & 1 == 0 {
                            msg = Some((Rule::init_order, "DLL reset before the DLL is enabled".into()));
                        }
                        i.p1 |= 2;
                    } else {
                        msg = Some((Rule::init_order, "MRS without DLL reset before the second PRECHARGE ALL".into()));
                    }
                }
                _ => {}
            }
        } else if !i.mrs_final {
            if sel == 0 {
                if op & 0x100 != 0 {
                    msg = Some((Rule::init_order, "the MRS after the refreshes must have A8 = 0 (no DLL reset)".into()));
                } else {
                    if i.refs < 2 {
                        msg = Some((Rule::init_refresh, format!("MRS after {} AUTO REFRESH (need 2 or more)", i.refs)));
                    }
                    i.mrs_final = true;
                }
            } else {
                msg = Some((Rule::init_order, "EMRS before the final MRS".into()));
            }
        }
        if let Some((r, m)) = msg {
            self.report(r, None, m);
        }
    }

    pub(crate) fn mark_pre_all(&mut self, n: u64) {
        let nrp = self.nrp();
        for b in self.banks.iter_mut() {
            b.row = None;
            b.pre = Some(n);
            b.pre_n = nrp;
            b.pre_from_wra = false;
        }
    }

    fn init_check_done(&mut self) {
        let i = &mut self.init;
        if i.pall1 && i.pall2 && i.mrs_final && i.p1 == 3 && !i.complete {
            i.complete = true;
            // the refresh interval counts from the last REF of the initialization (cmd_ref)
            self.rank = Rank::Active;
        }
    }

    // ------------------------------------------------------------------ command execution

    pub(crate) fn all_idle(&self) -> bool {
        self.banks.iter().all(|b| b.row.is_none())
    }

    fn exec(&mut self, n: u64, cmd: Command) {
        if matches!(cmd, Command::Nop | Command::Des) {
            return;
        }
        if matches!(self.rank, Rank::Init) && self.exec_init(n, cmd) {
            return;
        }
        // tMRD: no command within tMRD after an MRS
        if let Some(m) = self.last_mrs {
            let nmrd = self.nck("tMRD");
            self.need(Rule::tMRD, Some(m), nmrd, None, "MRS to command");
        }
        if !matches!(cmd, Command::Illegal) {
            let since = self.last_ref_cycle;
            let nrfc = self.nrfc();
            self.need(Rule::tRFC, since, nrfc, None, "REF to command");
        }
        if let Some(sx) = self.srx {
            self.check_after_srx(cmd, sx);
        }
        if let Some(px) = self.pdx {
            let nxp = self.nck("tXP");
            self.need(Rule::tXP, Some(px), nxp, None, "PDX to command");
        }
        // 200 clocks after a DLL reset before any executable command
        {
            let since = self.dll_rst;
            let nck = lit("tDLLK", self.nck("tDLLK"));
            if since.is_some_and(|d| d != n) {
                self.need(Rule::dll_lock, since, nck, None, "DLL reset to command");
            }
        }
        if !self.init.complete && matches!(self.rank, Rank::Init) && matches!(cmd, Command::Act { .. } | Command::Rd { .. } | Command::Wr { .. } | Command::Ref | Command::Pre { .. } | Command::Bst) {
            // REF is a defined init step (after the second PRECHARGE ALL); PRE / ACT / RD / WR / BST are not
            if !(matches!(cmd, Command::Ref) && self.init.pall2) {
                let r = if matches!(cmd, Command::Ref | Command::Pre { .. }) { Rule::init_order } else { Rule::init_incomplete };
                self.report(r, None, format!("{} before initialization completes", cmd.abbr()));
                return;
            }
        }
        if matches!(self.rank, Rank::Init) && cmd == Command::PreAll && self.init.pall1 && !self.init.pall2 {
            if self.init.p1 != 3 {
                let p1 = self.init.p1;
                self.report(Rule::init_order, None, format!("second PRECHARGE ALL before the EMRS DLL enable and the MRS DLL reset (mask {p1:#x})"));
            }
            self.init.pall2 = true;
        }
        match cmd {
            Command::Act { ba, row } => self.cmd_act(n, ba, row),
            Command::Pre { ba } => self.cmd_pre(n, Some(ba)),
            Command::PreAll => self.cmd_pre(n, None),
            Command::Rd { ba, col, ap } => self.cmd_rd(n, ba, col, ap),
            Command::Wr { ba, col, ap } => self.cmd_wr(n, ba, col, ap),
            Command::Bst => self.cmd_bst(n),
            Command::Ref => self.cmd_ref(n),
            Command::Mrs { sel, op, .. } => self.cmd_mrs(n, sel, op),
            Command::Illegal => self.report(Rule::cmd_illegal, None, "RAS# / CAS# / WE# encoding is not a DDR command".into()),
            Command::Nop | Command::Des => {}
        }
        self.init_check_done();
    }

    fn check_bank_addr(&mut self, ba: u32) -> bool {
        if ba >= self.geo.banks {
            self.report(Rule::cmd_illegal, Some(ba), format!("bank address {ba} does not exist ({} banks)", self.geo.banks));
            return false;
        }
        true
    }

    fn cmd_act(&mut self, n: u64, ba: u32, row: u32) {
        if !self.check_bank_addr(ba) {
            return;
        }
        if row >= (1 << self.geo.row_bits) {
            self.report(Rule::cmd_illegal, Some(ba), format!("row {row} outside {} row bits", self.geo.row_bits));
            return;
        }
        let b = self.banks[ba as usize].clone();
        if b.row.is_some() {
            self.report(Rule::state, Some(ba), "ACT to a bank with an open row".into());
            return;
        }
        if let Some(p) = b.pre {
            let rule = if b.pre_from_wra { Rule::tDAL } else { Rule::tRP };
            if p > n {
                self.report(rule, Some(ba), format!("ACT {} nCK before the auto precharge begins", p - n));
            } else {
                self.need(rule, Some(p), b.pre_n, Some(ba), "PRE to ACT");
            }
        }
        // tRC from the previous ACT of the bank, tRRD from the previous ACT of any bank
        let nrc = nck_ceil(self.tm.trc_ps, self.tck_ps);
        self.need(Rule::tRC, b.act, nrc, Some(ba), "ACT to ACT (same bank)");
        let nrrd = self.nck("tRRD");
        self.need(Rule::tRRD, self.last_act, nrrd, Some(ba), "ACT to ACT (any bank)");
        self.last_act = Some(n);
        self.trace_line(|| format!("ACT ba{ba} row {row}"));
        let bk = &mut self.banks[ba as usize];
        bk.row = Some(row);
        bk.act = Some(n);
        bk.pre = None;
        bk.pre_from_wra = false;
        bk.last_wr_end = None;
        bk.last_wr = None;
        bk.tras_max_reported = false;
    }

    fn cmd_pre(&mut self, n: u64, ba: Option<u32>) {
        match ba {
            Some(b) => {
                if !self.check_bank_addr(b) {
                    return;
                }
                self.pre_bank(n, b);
            }
            None => {
                for b in 0..self.geo.banks {
                    self.pre_bank(n, b);
                }
            }
        }
    }

    fn pre_bank(&mut self, n: u64, ba: u32) {
        let b = self.banks[ba as usize].clone();
        self.trace_line(|| format!("PRE ba{ba} row {:?} pre {:?}", b.row, b.pre));
        if b.row.is_some() {
            let nras = nck_ceil(self.tm.tras_ps, self.tck_ps);
            self.need(Rule::tRAS, b.act, nras, Some(ba), "ACT to PRE");
            if let Some(we) = b.last_wr_end {
                let nwr = self.nck("tWR");
                let ok = self.need(Rule::tWR, Some(we), nwr, Some(ba), "end of write data to PRE");
                if !ok && let Some((_, row, _)) = b.last_wr {
                    self.mem.poison_row(ba, row);
                }
            }
            // a read burst of this bank is truncated by the PRECHARGE (issued X cycles after the READ: X pairs)
            self.truncate_read(n, Some(ba));
            let nrp = self.nrp();
            let bk = &mut self.banks[ba as usize];
            bk.row = None;
            bk.pre = Some(n);
            bk.pre_n = nrp;
            bk.pre_from_wra = false;
        } else if let Some(p) = b.pre
            && p > n
        {
            // PRE to a bank in auto precharge: legal, nothing changes
        } else {
            let nrp = self.nrp();
            let bk = &mut self.banks[ba as usize];
            bk.pre = Some(n);
            bk.pre_n = nrp;
        }
    }

    fn cmd_ref(&mut self, n: u64) {
        if !self.all_idle() {
            self.report(Rule::state, None, "REF with a bank active".into());
            return;
        }
        self.check_banks_precharged(n, "REF");
        self.last_ref_cycle = Some(n);
        self.last_ref_t = Some(self.t);
        self.refresh_reported = false;
        self.ref_until = n + self.nrfc() as u64;
        if self.init.pall2 && !self.init.mrs_final {
            self.init.refs += 1;
        }
        self.trace_line(|| "REF".into());
    }

    /// Every bank's precharge (or auto precharge) is complete: tRP after the PRE, the auto precharge already begun.
    fn check_banks_precharged(&mut self, n: u64, what: &str) {
        let banks: Vec<(u32, Option<u64>, i64)> = self.banks.iter().enumerate().map(|(i, b)| (i as u32, b.pre, b.pre_n)).collect();
        for (i, pre, pn) in banks {
            if let Some(p) = pre {
                if p > n {
                    self.report(Rule::tRP, Some(i), format!("{what} during an auto precharge"));
                } else {
                    self.need(Rule::tRP, Some(p), pn, Some(i), &format!("PRE to {what}"));
                }
            }
        }
    }

    fn cmd_mrs(&mut self, n: u64, sel: u32, op: u32) {
        // all banks must be idle, tRP elapsed, no burst in progress
        if !self.all_idle() {
            self.report(Rule::state, None, "MRS / EMRS with a bank active".into());
            return;
        }
        self.check_banks_precharged(n, "MRS");
        if self.reads.iter().any(|r| r.end_cycle > n) || self.writes.iter().any(|w| w.active_until(n)) {
            self.report(Rule::state, None, "MRS during a read or write burst".into());
        }
        if matches!(self.rank, Rank::Init) && !self.init.complete {
            self.init_mrs(sel, op);
        }
        let bin = self.cfg.bin;
        let tck = self.tck_ps;
        if let Err(e) = mr::check_mrs(sel, op, &|c| crate::timing::cl_legal(bin, c, tck)) {
            let (rule, msg) = match e {
                mr::MrsError::Reserved(w) => (Rule::mr_reserved, format!("reserved {w}")),
                mr::MrsError::Cl => (Rule::mr_cl, format!("CL code {} not legal for {bin} at tCK {tck} ps", (op >> 4) & 7)),
            };
            self.report(rule, None, msg);
            self.last_mrs = Some(n);
            return;
        }
        let mut new = self.mr;
        match sel {
            0 => {
                new.mr = op;
                new.written[0] = true;
            }
            _ => {
                new.emr = op;
                new.written[1] = true;
            }
        }
        if sel == 0 && op & 0x100 != 0 {
            self.dll_rst = Some(n);
        }
        self.mr = new;
        self.last_mrs = Some(n);
        self.recompute_latency();
        self.trace_line(|| format!("MRS sel {sel} op {op:#x}"));
    }

    // ------------------------------------------------------------------ CKE transitions

    fn pd_busy_check(&mut self, n: u64, what: &str) {
        let mut busy = false;
        if let Some(m) = self.last_mrs {
            let nmrd = self.nck("tMRD") as u64;
            if n < m + nmrd {
                busy = true;
            }
        }
        if self.reads.iter().any(|r| r.end_cycle > n) || self.writes.iter().any(|w| w.active_until(n)) {
            busy = true;
        }
        if busy {
            self.report(Rule::pd_busy, None, format!("{what} during an MRS or a read / write burst"));
        }
    }

    fn cke_fall(&mut self, n: u64, cmd: Command) {
        if !self.init.complete {
            self.report(Rule::init_cke, None, "CKE low before initialization completes".into());
            self.cke_lo_cycle = Some(n);
            self.rank = Rank::PowerDown { entry: n, active: false };
            return;
        }
        match cmd {
            Command::Ref => {
                // self refresh entry
                self.cur_cmd = Some("SRE");
                if !self.all_idle() {
                    self.report(Rule::sr_idle, None, "self refresh entry with a bank active".into());
                }
                self.check_banks_precharged(n, "SRE");
                {
                    let (since, nrfc) = (self.last_ref_cycle, self.nrfc());
                    self.need(Rule::tRFC, since, nrfc, None, "REF to SRE");
                }
                if let Some(m) = self.last_mrs {
                    let nmrd = self.nck("tMRD");
                    self.need(Rule::tMRD, Some(m), nmrd, None, "MRS to SRE");
                }
                self.pd_busy_check(n, "self refresh entry");
                if let Some(sx) = self.srx {
                    let nxsnr = self.tm.t("tXSNR").nck;
                    self.need(Rule::tXSNR, Some(sx), nxsnr, None, "SRX to SRE");
                }
                self.rank = Rank::SelfRefresh { entry: n };
                self.cke_lo_cycle = Some(n);
                self.cke_hi_cycle = None;
            }
            Command::Nop | Command::Des => {
                self.cur_cmd = Some("PDE");
                self.pd_busy_check(n, "power down entry");
                if let Some(sx) = self.srx {
                    let nxsnr = self.tm.t("tXSNR").nck;
                    self.need(Rule::tXSNR, Some(sx), nxsnr, None, "SRX to PDE");
                }
                let active = !self.all_idle();
                self.rank = Rank::PowerDown { entry: n, active };
                self.cke_lo_cycle = Some(n);
                self.cke_hi_cycle = None;
                self.trace_line(|| format!("PDE active {active}"));
            }
            _ => {
                self.report(Rule::state, None, format!("{} at the CKE falling edge (only NOP / DES / REF are valid)", cmd.abbr()));
                self.rank = Rank::PowerDown { entry: n, active: !self.all_idle() };
                self.cke_lo_cycle = Some(n);
            }
        }
    }

    fn pdx_step(&mut self, n: u64, cmd: Command, _entry: u64, _active: bool) {
        self.cur_cmd = Some("PDX");
        if !matches!(cmd, Command::Nop | Command::Des) {
            self.report(Rule::state, None, format!("{} at the power down exit edge (only NOP / DES)", cmd.abbr()));
        }
        self.rank = Rank::Active;
        self.cke_hi_cycle = Some(n);
        self.pdx = Some(n);
        self.trace_line(|| "PDX".into());
    }

    fn srx_step(&mut self, n: u64, cmd: Command, _entry: u64) {
        self.cur_cmd = Some("SRX");
        if !matches!(cmd, Command::Nop | Command::Des) {
            self.report(Rule::state, None, format!("{} at the self refresh exit edge (only NOP / DES)", cmd.abbr()));
        }
        self.rank = Rank::Active;
        self.srx = Some(n);
        self.cke_hi_cycle = Some(n);
        self.last_ref_t = Some(self.t);
        self.refresh_reported = false;
        self.trace_line(|| "SRX".into());
    }

    fn check_after_srx(&mut self, cmd: Command, sx: u64) {
        let nxsnr = self.tm.t("tXSNR").nck;
        let nxsrd = self.tm.t("tXSRD").nck;
        if matches!(cmd, Command::Rd { .. }) {
            self.need(Rule::tXSRD, Some(sx), nxsrd, None, "SRX to READ");
        } else {
            self.need(Rule::tXSNR, Some(sx), nxsnr, None, "SRX to command");
        }
    }

    // ------------------------------------------------------------------ refresh watch

    fn refresh_watch(&mut self) {
        if !self.init.complete {
            return;
        }
        // tRAS(max): a row open longer than 70 us (Table 41)
        let nmax = (nck_ceil(self.tm.tras_max_ps, self.tck_ps) + crate::mutation::rule_delta("tRAS(max)")) as u64;
        let n = self.cyc;
        for i in 0..self.banks.len() {
            let b = &self.banks[i];
            if b.row.is_some()
                && !b.tras_max_reported
                && let Some(a) = b.act
                && n > a + nmax
            {
                self.banks[i].tras_max_reported = true;
                self.report(Rule::tRAS_max, Some(i as u32), format!("row open {} nCK (tRAS max {nmax} nCK)", n - a));
            }
        }
        if self.refresh_reported {
            return;
        }
        if matches!(self.rank, Rank::SelfRefresh { .. }) {
            return;
        }
        let Some(lr) = self.last_ref_t else { return };
        let lim = lit("tREFI(postpone)", 9) * self.tm.trefi_ps;
        if (self.t as i64 - lr as i64) > lim {
            self.refresh_reported = true;
            let pd = matches!(self.rank, Rank::PowerDown { .. });
            let rule = if pd { Rule::tPD_max } else { Rule::tREFI_postpone };
            self.report(rule, None, format!("{} ps since the last REF (9 x tREFI = {lim} ps)", self.t as i64 - lr as i64));
        }
    }

}

pub(crate) fn ck_state(p: &PinsIn) -> Option<bool> {
    match (p.ck_t.level(), p.ck_c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}
