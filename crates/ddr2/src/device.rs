// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR2 device model core (JESD79-2F): pin sampling, clock, bank state machines, the command checks, initialization, refresh, power down and
//! self refresh, mode registers, OCD and ODT. The data path (write capture, read drive) lives in `data.rs`.

use crate::command::{self, Command};
use crate::config::{CheckMode, Config, Geometry, Width};
use crate::data::{Lane, ReadBurst, WriteBurst};
use crate::memory::Memory;
use crate::mr::{self, ModeRegisters, Ocd};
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
pub(crate) const B_ODT: u32 = 24;
pub(crate) const NCA: usize = 25;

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
    put(B_ODT, p.odt, 1);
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
        _ => "ODT".into(),
    }
}

/// State of one bank (JESD79-2F §3.1).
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

/// State of the rank (JESD79-2F §3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankState {
    PowerOn,
    /// CKE high, initialization sequence in progress (§3.3.1 steps d-l).
    Initialization,
    /// OCD calibration mode (EMR(1) A9:A7 != 000).
    OcdCalibration,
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
    /// nRP (or nRPA after PRECHARGE ALL) that applies after `pre`.
    pub pre_n: i64,
    pub pre_all: bool,
    /// The pending precharge is the auto precharge of a WRA (tDAL) rather than of an RDA.
    pub pre_from_wra: bool,
    pub last_rd: Option<(u64, u32)>,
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
    PowerDown { entry: u64, active: bool, slow: bool },
    SelfRefresh { entry: u64 },
}

/// Initialization tracking (§3.3.1).
#[derive(Clone, Debug, Default)]
pub(crate) struct InitTrack {
    pub cke_high_t: u64,
    pub cke_high_cycle: u64,
    /// Bitmask of the registers written in phase 1: 1 = EMR(2), 2 = EMR(3), 4 = EMR(1) DLL enable, 8 = MRS DLL reset.
    pub p1: u32,
    pub pall1: bool,
    pub pall2: bool,
    pub refs: u32,
    pub mrs_final: bool,
    pub dll_reset_cycle: Option<u64>,
    pub ocd_default: bool,
    pub ocd_exit: bool,
    pub complete: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OdtState {
    /// Sampled ODT level at the last CK rising edge.
    pub sampled: bool,
    /// Cycle of the last ODT level change registered.
    pub change_cycle: Option<u64>,
    /// Cycle since which ODT has been sampled low (None = high now).
    pub low_since: Option<u64>,
    /// Effective termination on.
    pub eff: bool,
    /// Pending synchronous transitions (half index, target) and asynchronous ones in power down (ps, target).
    pub sync_q: VecDeque<(i64, bool)>,
    pub async_q: VecDeque<(i64, bool)>,
    pub pdx_cycle: Option<u64>,
    /// ODT was sampled high within the window of an EMRS Rtt update / self refresh exit.
    pub mod_until: Option<u64>,
    pub xsrd_until: Option<u64>,
    pub last_pin: Option<(u64, bool)>,
}

/// A literal limit of the checker; with the `mutation` feature `DDR2_MUTATE=lit:<key>:+-1` offsets it by one.
#[inline(always)]
pub(crate) fn lit(key: &str, v: i64) -> i64 {
    v + crate::mutation::lit_delta(key)
}

/// The DDR2 device model. `Clone` gives snapshots.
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
    pub(crate) faw: VecDeque<u64>,
    pub(crate) last_rd: Option<(u64, u32, bool)>,
    pub(crate) last_wr: Option<(u64, u32, bool)>,
    pub(crate) last_act: Option<u64>,
    pub(crate) last_ref_cycle: Option<u64>,
    pub(crate) ref_until: u64,
    pub(crate) srx: Option<u64>,
    pub(crate) need_extra_ref: bool,
    pub(crate) pdx: Option<(u64, bool, bool)>,
    pub(crate) dll_lock: Option<u64>,
    pub(crate) last_ref_t: Option<u64>,
    pub(crate) refresh_reported: bool,
    pub(crate) ocd_mode: bool,
    pub(crate) ocd_drive: Option<(u64, Option<Ocd>)>,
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
    pub(crate) odt: OdtState,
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
            faw: VecDeque::new(),
            last_rd: None,
            last_wr: None,
            last_act: None,
            last_ref_cycle: None,
            ref_until: 0,
            srx: None,
            need_extra_ref: false,
            pdx: None,
            dll_lock: None,
            last_ref_t: None,
            refresh_reported: false,
            ocd_mode: false,
            ocd_drive: None,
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
            odt: OdtState::default(),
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
    pub fn odt_on(&self) -> bool {
        self.odt.eff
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
                if self.ocd_mode {
                    RankState::OcdCalibration
                } else if self.cyc < self.ref_until {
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
        let cl = self.mr.cl().map_or(self.lat.cl, |c| c as i64);
        let al = self.mr.al().map_or(self.lat.al, |a| a as i64);
        let wr = self.mr.wr().map_or(self.lat.wr, |w| w as i64);
        let bl = self.mr.bl().map_or(self.lat.bl, |b| b as i64);
        self.lat = Latency { cl, al, wr, bl };
    }

    // ------------------------------------------------------------------ eval

    /// Evaluate at time `t_ps` with the current input pins (DD2): call on every input change. Idempotent for repeated calls with the same time and
    /// pins. Returns the outputs (they change only at CK crossings).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if self.started && t_ps < self.t {
            panic!("ddr2: time went backwards ({} -> {t_ps})", self.t);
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
            self.odt.sampled = p.odt.level() == Some(true);
            self.odt.last_pin = Some((t_ps, self.odt.sampled));
        }
        self.track_ca(t_ps, p);
        self.track_odt_pin(t_ps, p);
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
        let tipw = self.tm.frac("tIPW").0.map_or(0, |f| (f * self.tck_ps / 1_000_000) as u64);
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
        self.ca_relevant_mask |= (1 << B_CKE) | (1 << B_CS) | (1 << B_ODT);
        self.ca_relevant_t[B_CKE as usize] = rt;
        self.ca_relevant_t[B_CS as usize] = rt;
        self.ca_relevant_t[B_ODT as usize] = rt;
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
        self.sample_odt(n, p.odt);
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
            Rank::PowerDown { entry, active, slow } => {
                if !now {
                    // maintain
                } else {
                    self.pdx_step(n, cmd, entry, active, slow);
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
        let t = self.t;
        if self.init.complete {
            return false;
        }
        match cmd {
            Command::Nop | Command::Des => true,
            Command::Mrs { .. } => false,
            _ => {
                if !self.init.pall1 {
                    let need_ps = lit("init.pall_ps", self.cfg.options.init_pall_ps as i64);
                    let el = t as i64 - self.init.cke_high_t as i64;
                    if cmd == Command::PreAll {
                        if el < need_ps {
                            self.report(Rule::init_pall, None, format!("PRECHARGE ALL {el} ps after CKE high (need {need_ps} ps)"));
                        }
                        self.init.pall1 = true;
                        self.mark_pre_all(n);
                        return true;
                    }
                    if el < need_ps {
                        self.report(Rule::init_pall, None, format!("{} {el} ps after CKE high (need {need_ps} ps of NOP / DES)", cmd.abbr()));
                    } else {
                        self.report(Rule::init_order, None, format!("{} before the first PRECHARGE ALL", cmd.abbr()));
                    }
                    return true;
                }
                false
            }
        }
    }

    fn init_mrs(&mut self, n: u64, sel: u32, op: u32) {
        let i = &mut self.init;
        let mut msg: Option<(Rule, String)> = None;
        if !i.pall1 {
            msg = Some((Rule::init_order, "MRS / EMRS before the first PRECHARGE ALL".into()));
        } else if !i.pall2 {
            match sel {
                2 => i.p1 |= 1,
                3 => i.p1 |= 2,
                1 => {
                    if op & 1 == 0 && (op >> 7) & 7 == 0 {
                        i.p1 |= 4;
                    } else {
                        msg = Some((Rule::init_order, "EMR(1) before the second PRECHARGE ALL must enable the DLL with A9:A7 = 000".into()));
                    }
                }
                _ => {
                    if op & 0x100 != 0 {
                        if i.p1 & 4 == 0 {
                            msg = Some((Rule::init_order, "DLL reset before the DLL is enabled".into()));
                        }
                        i.p1 |= 8;
                        i.dll_reset_cycle = Some(n);
                    } else {
                        msg = Some((Rule::init_order, "MRS without DLL reset before the second PRECHARGE ALL".into()));
                    }
                }
            }
        } else if !i.mrs_final {
            if sel == 0 {
                if op & 0x100 != 0 {
                    msg = Some((Rule::init_order, "the MRS after the refreshes must have A8 = 0 (no DLL reset)".into()));
                } else if i.refs < 2 {
                    msg = Some((Rule::init_refresh, format!("MRS after {} REF (need 2 or more)", i.refs)));
                    i.mrs_final = true;
                } else {
                    i.mrs_final = true;
                }
            } else {
                msg = Some((Rule::init_order, "EMRS before the final MRS".into()));
            }
        } else if sel == 1 {
            let ocd = (op >> 7) & 7;
            let dll_at = i.dll_reset_cycle.unwrap_or(0);
            if ocd == 7 {
                i.ocd_default = true;
            } else if ocd == 0 {
                if !i.ocd_default {
                    msg = Some((Rule::init_order, "OCD exit without OCD calibration default".into()));
                } else {
                    i.ocd_exit = true;
                }
            }
            let need = lit("init.ocd_clocks", self.tm.t("tINIT_OCD").nck);
            if (ocd == 7 || ocd == 0) && (n as i64) < dll_at as i64 + need {
                msg = Some((Rule::init_ocd, format!("OCD step {} nCK after the DLL reset (need {need})", n as i64 - dll_at as i64)));
            }
        }
        if let Some((r, m)) = msg {
            self.report(r, None, m);
        }
        let i = &mut self.init;
        if i.p1 == 15 && sel == 1 && false {
            i.p1 = 15;
        }
    }

    pub(crate) fn mark_pre_all(&mut self, n: u64) {
        let nrpa = self.tm.nrpa();
        for b in self.banks.iter_mut() {
            b.row = None;
            b.pre = Some(n);
            b.pre_n = nrpa;
            b.pre_all = true;
            b.pre_from_wra = false;
        }
        let _ = nrpa;
    }

    fn init_check_done(&mut self) {
        let i = &mut self.init;
        if i.pall1 && i.pall2 && i.mrs_final && i.ocd_exit && i.p1 == 15 && !i.complete {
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
            self.after_cmd_gap_checks(n, cmd);
            return;
        }
        if matches!(self.rank, Rank::Init) && self.exec_init(n, cmd) {
            return;
        }
        // tMRD: no command within tMRD after an MRS
        let trfc_busy = n < self.ref_until;
        if let Some(m) = self.last_mrs {
            let nmrd = self.nck("tMRD");
            self.need(Rule::tMRD, Some(m), nmrd, None, "MRS to command");
        }
        if trfc_busy && !matches!(cmd, Command::Illegal) {
            let since = self.last_ref_cycle;
            let nrfc = self.nrfc();
            self.need(Rule::tRFC, since, nrfc, None, "REF to command");
        }
        if let Some(sx) = self.srx {
            self.check_after_srx(n, cmd, sx);
        }
        if let Some((px, active, slow)) = self.pdx {
            self.check_after_pdx(n, cmd, px, active, slow);
        }
        if self.ocd_mode && !matches!(cmd, Command::Mrs { .. }) {
            self.report(Rule::ocd_usage, None, format!("{} in OCD calibration mode", cmd.abbr()));
            return;
        }
        if !self.init.complete && matches!(self.rank, Rank::Init) && matches!(cmd, Command::Act { .. } | Command::Rd { .. } | Command::Wr { .. } | Command::Ref | Command::Pre { .. }) {
            // REF is a defined init step (after the second PRECHARGE ALL); PRE / ACT / RD / WR are not
            if !(matches!(cmd, Command::Ref) && self.init.pall2) {
                let r = if matches!(cmd, Command::Ref) || matches!(cmd, Command::Pre { .. }) { Rule::init_order } else { Rule::init_incomplete };
                self.report(r, None, format!("{} before initialization completes", cmd.abbr()));
                return;
            }
        }
        if matches!(self.rank, Rank::Init) && cmd == Command::PreAll && self.init.pall1 && !self.init.pall2 {
            if self.init.p1 != 15 {
                let p1 = self.init.p1;
                self.report(Rule::init_order, None, format!("second PRECHARGE ALL before EMR(2), EMR(3), DLL enable and DLL reset were all issued (mask {p1:#x})"));
            }
            self.init.pall2 = true;
        }
        match cmd {
            Command::Act { ba, row } => self.cmd_act(n, ba, row),
            Command::Pre { ba } => self.cmd_pre(n, Some(ba)),
            Command::PreAll => self.cmd_pre(n, None),
            Command::Rd { ba, col, ap } => self.cmd_rd(n, ba, col, ap),
            Command::Wr { ba, col, ap } => self.cmd_wr(n, ba, col, ap),
            Command::Ref => self.cmd_ref(n),
            Command::Mrs { sel, ba2, op } => self.cmd_mrs(n, sel, ba2, op),
            Command::Illegal => self.report(Rule::cmd_illegal, None, "RAS#/CAS#/WE# encoding is not a DDR2 command".into()),
            Command::Nop | Command::Des => {}
        }
        self.init_check_done();
        self.after_cmd_gap_checks(n, cmd);
    }

    fn after_cmd_gap_checks(&mut self, _n: u64, _cmd: Command) {}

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
        // precharge completion
        if let Some(p) = b.pre {
            if b.pre_from_wra {
                let n_dal = self.tm.eval("tDAL", &self.lat).nck;
                // tDAL is measured from the end of the write data: WR (clocks) + tnRP after (WL + BL/2)
                let _ = n_dal;
            }
            let rule = if b.pre_from_wra { Rule::tDAL } else if b.pre_all { Rule::tRPA } else { Rule::tRP };
            let need = if b.pre_all { self.tm.nrpa() } else { self.nrp() };
            if p > n {
                self.report(rule, Some(ba), format!("ACT {} nCK before the auto precharge begins", p - n));
            } else {
                self.need(rule, Some(p), need, Some(ba), "PRE to ACT");
            }
            if rule == Rule::tRPA {
                // PRECHARGE ALL also needs plain tRP: tRPA >= tRP, covered
            }
        }
        // tRC from the previous ACT of the bank
        let nrc = nck_ceil(self.tm.trc_ps, self.tck_ps);
        self.need(Rule::tRC, b.act, nrc, Some(ba), "ACT to ACT (same bank)");
        // tRRD / tFAW
        let nrrd = self.nck("tRRD");
        self.need(Rule::tRRD, self.last_act, nrrd, Some(ba), "ACT to ACT (any bank)");
        let nfaw = self.nck("tFAW");
        if self.faw.len() >= 4 {
            let first = self.faw[self.faw.len() - 4];
            self.need(Rule::tFAW, Some(first), nfaw, Some(ba), "fifth ACT inside tFAW");
        }
        self.faw.push_back(n);
        if self.faw.len() > 8 {
            self.faw.pop_front();
        }
        self.last_act = Some(n);
        self.trace_line(|| format!("ACT ba{ba} row {row}"));
        let bk = &mut self.banks[ba as usize];
        bk.row = Some(row);
        bk.act = Some(n);
        bk.pre = None;
        bk.pre_all = false;
        bk.pre_from_wra = false;
        bk.last_rd = None;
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
                self.pre_bank(n, b, false);
            }
            None => {
                for b in 0..self.geo.banks {
                    self.pre_bank(n, b, true);
                }
                // banks precharged by this command (an auto precharge already pending keeps its own tRP)
                let nrpa = self.tm.nrpa();
                for bk in self.banks.iter_mut() {
                    if bk.pre == Some(n) {
                        bk.pre_all = true;
                        bk.pre_n = nrpa;
                    }
                }
            }
        }
    }

    fn pre_bank(&mut self, n: u64, ba: u32, all: bool) {
        let b = self.banks[ba as usize].clone();
        self.trace_line(|| format!("PRE ba{ba} all {all} row {:?} pre {:?}", b.row, b.pre));
        if b.row.is_some() {
            let nras = nck_ceil(self.tm.tras_ps, self.tck_ps);
            let ok_ras = self.need(Rule::tRAS, b.act, nras, Some(ba), "ACT to PRE");
            let mut ok = ok_ras;
            if let Some((rc, bl)) = b.last_rd {
                let nrtp = self.nck("tRTP").max(2);
                let gap = self.lat.al + (bl as i64) / 2 + nrtp - 2;
                ok &= self.need(Rule::tRTP, Some(rc), gap, Some(ba), "RD to PRE");
            }
            if let Some(we) = b.last_wr_end {
                let nwr = self.nck("tWR");
                let ok_w = self.need(Rule::tWR, Some(we), nwr, Some(ba), "end of write data to PRE");
                if !ok_w && let Some((_, row, _)) = b.last_wr {
                    self.mem.poison_row(ba, row);
                }
                ok &= ok_w;
            }
            let _ = ok;
            let nrp = if all { self.tm.nrpa() } else { self.nrp() };
            let bk = &mut self.banks[ba as usize];
            bk.row = None;
            bk.pre = Some(n);
            bk.pre_n = nrp;
            bk.pre_all = false;
            bk.pre_from_wra = false;
            bk.rd_busy_until = bk.rd_busy_until.min(n);
        } else if let Some(p) = b.pre
            && p > n
        {
            // PRE to a bank in auto precharge: legal, nothing changes
        } else {
            let nrp = if all { self.tm.nrpa() } else { self.nrp() };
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
        let banks: Vec<(u32, Option<u64>, i64, bool)> = self.banks.iter().enumerate().map(|(i, b)| (i as u32, b.pre, b.pre_n, b.pre_all)).collect();
        for (i, pre, pn, all) in banks {
            if let Some(p) = pre {
                let rule = if all { Rule::tRPA } else { Rule::tRP };
                if p > n {
                    self.report(rule, Some(i), "REF during an auto precharge".into());
                } else {
                    self.need(rule, Some(p), pn, Some(i), "PRE to REF");
                }
            }
        }
        // tRC (ACT to REF) is covered by the precharge; the previous REF is tRFC (checked in exec)
        self.last_ref_cycle = Some(n);
        self.last_ref_t = Some(self.t);
        self.refresh_reported = false;
        self.ref_until = n + self.nrfc() as u64;
        if self.init.pall2 && !self.init.mrs_final {
            self.init.refs += 1;
        }
        self.need_extra_ref = false;
        self.trace_line(|| "REF".into());
    }

    fn cmd_mrs(&mut self, n: u64, sel: u32, ba2: bool, op: u32) {
        // all banks must be idle, tRP elapsed
        if !self.all_idle() {
            self.report(Rule::state, None, "MRS / EMRS with a bank active".into());
            return;
        }
        let banks: Vec<(u32, Option<u64>, i64, bool)> = self.banks.iter().enumerate().map(|(i, b)| (i as u32, b.pre, b.pre_n, b.pre_all)).collect();
        for (i, pre, pn, all) in banks {
            if let Some(p) = pre {
                let rule = if all { Rule::tRPA } else { Rule::tRP };
                if p > n {
                    self.report(rule, Some(i), "MRS during an auto precharge".into());
                } else {
                    self.need(rule, Some(p), pn, Some(i), "PRE to MRS");
                }
            }
        }
        // read / write bursts in flight
        if self.reads.iter().any(|r| r.end_cycle > n) || self.writes.iter().any(|w| w.active_until(n)) {
            self.report(Rule::state, None, "MRS during a read or write burst".into());
        }
        let bin = self.cfg.bin;
        let tck = self.tck_ps;
        let nwr = self.nck("tWR") as u32;
        let width3 = match self.cfg.width {
            Width::X4 => mr::Width3::X4,
            Width::X8 => mr::Width3::X8,
            Width::X16 => mr::Width3::X16,
        };
        if matches!(self.rank, Rank::Init) && !self.init.complete {
            self.init_mrs(n, sel, op);
        }
        let res = mr::check_mrs(sel, ba2, op, width3, &|c| crate::timing::cl_legal(bin, c, tck), nwr);
        if let Err(e) = res {
            let (rule, msg) = match e {
                mr::MrsError::Reserved(w) => (Rule::mr_reserved, format!("reserved {w}")),
                mr::MrsError::Cl => (Rule::mr_cl, format!("CL {} not legal for {bin} at tCK {tck} ps", (op >> 4) & 7)),
                mr::MrsError::Wr => (Rule::mr_wr, format!("WR {} < RU(tWR / tCK) = {nwr}", ((op >> 9) & 7) + 1)),
                mr::MrsError::Al => (Rule::mr_al, format!("AL code {}", (op >> 3) & 7)),
                mr::MrsError::Combination(w) => (Rule::mr_combination, w.to_string()),
            };
            self.report(rule, None, msg);
            self.last_mrs = Some(n);
            return;
        }
        let old = self.mr;
        let mut new = old;
        let (ocd_new, mut ocd_enter) = (if sel == 1 { ModeRegisters { emr1: op, ..Default::default() }.ocd() } else { None }, false);
        match sel {
            0 => {
                new.mr = op;
                new.written[0] = true;
            }
            1 => {
                new.emr1 = op;
                new.written[1] = true;
            }
            2 => {
                new.emr2 = op;
                new.written[2] = true;
            }
            _ => {
                new.emr3 = op;
                new.written[3] = true;
            }
        }
        // OCD adjust needs BL4
        if let Some(Ocd::Adjust) = ocd_new
            && new.bl() != Some(4)
        {
            self.report(Rule::ocd_adjust, None, "OCD adjust mode with BL != 4".into());
        }
        // ODT update: Rtt change needs ODT low tAOFD before and until tMOD,max
        if sel == 1 && old.rtt_ohm() != new.rtt_ohm() && old.written[1] {
            if let Some(ls) = self.odt.low_since {
                if (n as i64) - (ls as i64) < 3 && old.rtt_ohm() != 0 {
                    self.report(Rule::odt_mrs, None, "ODT not low tAOFD before the EMRS that changes Rtt".into());
                }
            } else if old.rtt_ohm() != 0 {
                self.report(Rule::odt_mrs, None, "ODT high at the EMRS that changes Rtt".into());
            }
            let tmod = self.tm.tmax("tMOD").map_or(0, |t| t.nck);
            self.odt.mod_until = Some(n + tmod as u64);
        }
        // OCD calibration mode bookkeeping
        if let Some(o) = ocd_new {
            match o {
                Ocd::Exit => {
                    if self.ocd_mode {
                        self.ocd_mode = false;
                        if let Some((_, Some(_))) = self.ocd_drive {
                            self.ocd_drive = Some((n, None));
                        }
                    }
                }
                _ => {
                    if !self.ocd_mode {
                        ocd_enter = true;
                    }
                    self.ocd_mode = true;
                    if matches!(o, Ocd::Drive0 | Ocd::Drive1) {
                        self.ocd_drive = Some((n, Some(o)));
                    } else {
                        self.ocd_drive = None;
                    }
                }
            }
        }
        let _ = ocd_enter;
        // DLL enable / reset start the 200-clock lock
        if sel == 0 && op & 0x100 != 0 {
            self.dll_lock = Some(n + lit("tDLLK", self.tm.t("tDLLK").nck) as u64);
        }
        if sel == 1 && !old.dll_enable() && new.dll_enable() {
            self.dll_lock = Some(n + lit("tDLLK", self.tm.t("tDLLK").nck) as u64);
        }
        if sel == 1 && !new.dll_enable() {
            self.dll_lock = None;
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
        // tCKE: CKE must have been high for tCKE
        let ncke = self.nck("tCKE");
        let hi = self.cke_hi_cycle;
        self.need(Rule::tCKE, hi, ncke, None, "CKE high pulse");
        if self.ocd_mode {
            self.report(Rule::ocd_usage, None, "CKE low in OCD calibration mode".into());
        }
        if !self.init.complete {
            self.report(Rule::init_cke, None, "CKE low before initialization completes".into());
            self.cke_lo_cycle = Some(n);
            self.rank = Rank::PowerDown { entry: n, active: false, slow: true };
            return;
        }
        match cmd {
            Command::Ref => {
                // self refresh entry
                self.cur_cmd = Some("SRE");
                if !self.all_idle() {
                    self.report(Rule::sr_idle, None, "self refresh entry with a bank active".into());
                }
                let banks: Vec<(u32, Option<u64>, i64, bool)> = self.banks.iter().enumerate().map(|(i, b)| (i as u32, b.pre, b.pre_n, b.pre_all)).collect();
                for (i, pre, pn, all) in banks {
                    if let Some(p) = pre {
                        let rule = if all { Rule::tRPA } else { Rule::tRP };
                        if p > n {
                            self.report(rule, Some(i), "self refresh entry during an auto precharge".into());
                        } else {
                            self.need(rule, Some(p), pn, Some(i), "PRE to SRE");
                        }
                    }
                }
                if n < self.ref_until {
                    let (since, nrfc) = (self.last_ref_cycle, self.nrfc());
                    self.need(Rule::tRFC, since, nrfc, None, "REF to SRE");
                }
                if let Some(m) = self.last_mrs {
                    let nmrd = self.nck("tMRD");
                    self.need(Rule::tMRD, Some(m), nmrd, None, "MRS to SRE");
                }
                self.pd_busy_check(n, "self refresh entry");
                if self.need_extra_ref {
                    self.report(Rule::srx_extra_ref, None, "self refresh re-entry without a REF after the last exit".into());
                }
                if let Some(sx) = self.srx {
                    let nxsnr = self.tm.t("tXSNR").nck;
                    self.need(Rule::tXSNR, Some(sx), nxsnr, None, "SRX to SRE");
                }
                // ODT must be off tAOFD before entry
                if self.mr.rtt_ohm() != 0 {
                    let ok = self.odt.low_since.is_some_and(|ls| (n as i64) - (ls as i64) >= 3);
                    if !ok {
                        self.report(Rule::odt_sr, None, "ODT not low tAOFD before self refresh entry".into());
                    }
                }
                self.rank = Rank::SelfRefresh { entry: n };
                self.cke_lo_cycle = Some(n);
                self.cke_hi_cycle = None;
                self.dll_lock = None;
                self.odt.eff = false;
                { self.odt.sync_q.clear(); self.odt.async_q.clear(); }
                self.update_rtt();
            }
            Command::Nop | Command::Des => {
                self.cur_cmd = Some("PDE");
                self.pd_busy_check(n, "power down entry");
                if let Some(sx) = self.srx {
                    let nxsnr = self.tm.t("tXSNR").nck;
                    self.need(Rule::tXSNR, Some(sx), nxsnr, None, "SRX to PDE");
                }
                // tANPD: ODT must not have changed within tANPD before entry
                let nanpd = self.nck("tANPD");
                if self.mr.rtt_ohm() != 0
                    && let Some(oc) = self.odt.change_cycle
                {
                    self.need(Rule::tANPD, Some(oc), nanpd, None, "ODT change to power down entry");
                }
                let active = !self.all_idle();
                let slow = !active || self.mr.pd_slow();
                self.rank = Rank::PowerDown { entry: n, active, slow };
                self.cke_lo_cycle = Some(n);
                self.cke_hi_cycle = None;
                self.trace_line(|| format!("PDE active {active} slow {slow}"));
            }
            _ => {
                self.report(Rule::state, None, format!("{} at the CKE falling edge (only NOP / DES / REF are valid)", cmd.abbr()));
                self.rank = Rank::PowerDown { entry: n, active: !self.all_idle(), slow: true };
                self.cke_lo_cycle = Some(n);
            }
        }
    }

    fn pdx_step(&mut self, n: u64, cmd: Command, entry: u64, active: bool, slow: bool) {
        self.cur_cmd = Some("PDX");
        let ncke = self.nck("tCKE");
        self.need(Rule::tCKE, Some(entry), ncke, None, "CKE low pulse");
        if !matches!(cmd, Command::Nop | Command::Des) {
            self.report(Rule::state, None, format!("{} at the power down exit edge (only NOP / DES)", cmd.abbr()));
        }
        self.rank = Rank::Active;
        self.cke_hi_cycle = Some(n);
        self.pdx = Some((n, active, slow));
        self.odt.pdx_cycle = Some(n);
        { self.odt.sync_q.clear(); self.odt.async_q.clear(); }
        // async ODT settles: take the current pin level
        if self.mr.rtt_ohm() != 0 {
            self.odt.eff = self.odt.sampled;
        }
        // DLL after slow exit: reads only after tXARDS (checked at the READ)
        self.trace_line(|| "PDX".into());
        if self.init.complete {
            // refresh clock restarts from the exit
        }
    }

    fn srx_step(&mut self, n: u64, cmd: Command, entry: u64) {
        self.cur_cmd = Some("SRX");
        let ncke = self.nck("tCKE");
        self.need(Rule::tCKE, Some(entry), ncke, None, "self refresh minimum time");
        if !matches!(cmd, Command::Nop | Command::Des) {
            self.report(Rule::state, None, format!("{} at the self refresh exit edge (only NOP / DES)", cmd.abbr()));
        }
        self.rank = Rank::Active;
        self.srx = Some(n);
        self.need_extra_ref = true;
        self.cke_hi_cycle = Some(n);
        self.last_ref_t = Some(self.t);
        self.refresh_reported = false;
        self.dll_lock = Some(n + lit("tXSRD", self.tm.t("tXSRD").nck) as u64);
        self.odt.xsrd_until = Some(n + self.tm.t("tXSRD").nck as u64);
        self.trace_line(|| "SRX".into());
    }

    fn check_after_srx(&mut self, n: u64, cmd: Command, sx: u64) {
        let nxsnr = self.tm.t("tXSNR").nck;
        let nxsrd = self.tm.t("tXSRD").nck;
        let is_read = matches!(cmd, Command::Rd { .. });
        if is_read {
            self.need(Rule::tXSRD, Some(sx), nxsrd, None, "SRX to READ");
        } else {
            self.need(Rule::tXSNR, Some(sx), nxsnr, None, "SRX to command");
        }
        let _ = n;
    }

    fn check_after_pdx(&mut self, n: u64, cmd: Command, px: u64, active: bool, slow: bool) {
        let nxp = self.nck("tXP");
        let is_read = matches!(cmd, Command::Rd { .. });
        let _ = n;
        if is_read && active {
            if slow {
                let nxards = self.tm.eval("tXARDS", &self.lat).nck;
                self.need(Rule::tXARDS, Some(px), nxards, None, "PDX to READ (slow exit)");
            } else {
                let nxard = self.nck("tXARD");
                self.need(Rule::tXARD, Some(px), nxard, None, "PDX to READ (fast exit)");
            }
        } else {
            self.need(Rule::tXP, Some(px), nxp, None, "PDX to command");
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
        let lim = lit("tREFI(postpone)", 9) as i64 * self.tm.trefi_ps;
        if (self.t as i64 - lr as i64) > lim {
            self.refresh_reported = true;
            let pd = matches!(self.rank, Rank::PowerDown { .. });
            let rule = if pd { Rule::tPD_max } else { Rule::tREFI_postpone };
            self.report(rule, None, format!("{} ps since the last REF (9 x tREFI = {lim} ps)", self.t as i64 - lr as i64));
        }
    }

    // ------------------------------------------------------------------ ODT (§3.4.4, §3.4.5)

    fn track_odt_pin(&mut self, t: u64, p: &PinsIn) {
        let lvl = p.odt.level();
        // asynchronous ODT in power down: the pin is evaluated on every change
        if let Rank::PowerDown { slow: true, .. } = self.rank
            && let Some(v) = lvl
            && let Some((_, last)) = self.odt.last_pin
            && v != last
            && self.mr.rtt_ohm() != 0
        {
            let (row, add) = if v { ("tAONPD", 0) } else { ("tAOFPD", 0) };
            let ps = self.tm.t(row).ps + add;
            self.odt.async_q.push_back((t as i64 + ps, v));
            self.odt.sampled = v;
        }
        if let Some(v) = lvl {
            self.odt.last_pin = Some((t, v));
        }
    }

    fn sample_odt(&mut self, n: u64, odt: Bits) {
        let Some(v) = odt.level() else {
            if matches!(self.rank, Rank::Active | Rank::Init | Rank::PowerDown { .. }) && self.mr.rtt_ohm() != 0 {
                self.report(Rule::x_cmd, None, "ODT is X/Z".into());
            }
            return;
        };
        let prev = self.odt.sampled;
        if matches!(self.rank, Rank::PowerDown { slow: true, .. }) {
            self.odt.sampled = v;
        } else if v != prev || self.odt.change_cycle.is_none() && v {
            if v != prev {
                self.odt.change_cycle = Some(n);
                if let Some(px) = self.odt.pdx_cycle {
                    let naxpd = self.nck("tAXPD");
                    if self.rank == Rank::Active && self.mr.rtt_ohm() != 0 {
                        self.need(Rule::tAXPD, Some(px), naxpd, None, "power down exit to ODT change");
                    }
                }
                // tMOD window: ODT must remain low until tMOD,max after an Rtt update
                if let Some(mu) = self.odt.mod_until
                    && v
                    && n < mu
                {
                    self.report(Rule::tMOD, None, "ODT high inside the tMOD window of an Rtt update".into());
                }
                // ODT must stay low during tXSRD after a self refresh exit
                if let Some(xu) = self.odt.xsrd_until
                    && v
                    && n < xu
                    && self.mr.rtt_ohm() != 0
                {
                    self.report(Rule::odt_sr, None, "ODT high during tXSRD after self refresh exit".into());
                }
                // synchronous transition: tAOND (on) after 2 clocks, tAOFD (off) after 2.5 clocks
                if !matches!(self.rank, Rank::SelfRefresh { .. }) {
                    let h = 2 * n as i64 + if v { 2 * self.nck("tAOND") } else { self.tm.half_cycles("tAOFD") };
                    self.odt.sync_q.push_back((h, v));
                }
            }
            self.odt.sampled = v;
        }
        if v {
            self.odt.low_since = None;
        } else if self.odt.low_since.is_none() {
            self.odt.low_since = Some(n);
        }
        // track the first sample
        let _ = prev;
    }

    /// Apply the pending ODT transitions due at half index `cur_half` (synchronous) or time `t` (asynchronous), then publish the termination.
    pub(crate) fn update_rtt(&mut self) {
        let h = self.cur_half as i64;
        let t = self.t as i64;
        while let Some(&(when, v)) = self.odt.sync_q.front() {
            if when <= h {
                self.odt.eff = v;
                self.odt.sync_q.pop_front();
            } else {
                break;
            }
        }
        while let Some(&(when, v)) = self.odt.async_q.front() {
            if when <= t {
                self.odt.eff = v;
                self.odt.async_q.pop_front();
            } else {
                break;
            }
        }
        let on = self.odt.eff && self.mr.rtt_ohm() != 0 && !matches!(self.rank, Rank::SelfRefresh { .. });
        let ohm = if on && !self.driving { self.mr.rtt_ohm() } else { 0 };
        self.out.rtt_dq = [ohm; 2];
        self.out.rtt_dqs = [ohm; 2];
    }
}

pub(crate) fn ck_state(p: &PinsIn) -> Option<bool> {
    match (p.ck_t.level(), p.ck_c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}
