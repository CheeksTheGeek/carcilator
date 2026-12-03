// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR3 device model core (JESD79-3F): pin sampling, clock, bank state machines and the command checks. The data path lives in `data.rs`,
//! initialization / refresh / power down / self refresh / mode registers in `modes.rs`, ODT / write leveling / MPR in `features.rs`.

use crate::command::{self, CaFrame, Command, DecodeCtx};
use crate::config::{CheckMode, Config, Geometry};
use crate::datapath::WriteBurst;
use crate::eye::EyeCfg;
use crate::features::{MprState, OdtState, WlState};
use crate::memory::Memory;
use crate::mr::{BurstMode, ModeRegisters};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::{Latency, Timings};
use std::collections::{BTreeMap, VecDeque};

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
    let mut v: u64 = 0;
    let mut u: u64 = 0;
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

/// State of one bank (JESD79-3F §3.1 Figure 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    /// ACT registered, tRCD not yet elapsed.
    Activating,
    /// Row open, no burst in progress.
    Active,
    /// Row open, a read burst of this bank is in progress.
    Reading,
    /// Row open, a write burst of this bank is in progress.
    Writing,
    /// RDA/WRA registered: the internal precharge has not begun yet.
    AutoPrecharge,
    /// Precharge begun, tRP not yet elapsed.
    Precharging,
}

/// State of the rank (JESD79-3F §3.1 Figure 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankState {
    /// Before the first RESET# assertion.
    PowerOn,
    /// RESET# low.
    Reset,
    /// RESET# high, CKE not yet registered high (§3.3.1 steps 2-4).
    ResetReleased,
    /// CKE high, mode-register / ZQCL initialization (§3.3.1 steps 5-11).
    Initialization,
    Idle,
    BanksActive,
    /// MR3 A2 = 1: MPR access mode (§4.10).
    Mpr,
    /// MR1 A7 = 1: write leveling (§4.8).
    WriteLeveling,
    Refreshing,
    ZqCalibration,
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
    pub pre_from_wra: bool,
    pub poisoned: bool,
    pub last_rd: Option<u64>,
    /// tWR reference edge of the last write (WL + 4 / WL + 2).
    pub last_wr_end: Option<u64>,
    /// (row, col, bc4) of the last write burst (made X when a PRE violates tWR).
    pub last_wr: Option<(u32, u32, bool)>,
    pub last_read_h: Option<(u64, u32)>,
    pub tras_max_reported: bool,
    pub rd_busy_until: u64,
    pub wr_busy_until: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rank {
    PowerOn,
    Reset {
        since_t: u64,
    },
    WaitCke {
        release_t: u64,
    },
    Init,
    Active,
    PowerDown {
        entry_cycle: u64,
        entry_t: u64,
        active: bool,
        slow: bool,
        max_reported: bool,
    },
    SelfRefresh {
        entry_cycle: u64,
        entry_t: u64,
    },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct InitTrack {
    pub cke_high_cycle: u64,
    /// Position in the MRS order (MR2, MR3, MR1, MR0) of the last MRS; -1 = none yet.
    pub order_pos: i32,
    pub zqcl: Option<u64>,
}

pub(crate) const INIT_ORDER: [u32; 4] = [2, 3, 1, 0];

#[derive(Clone, Debug, Default)]
pub(crate) struct Refresh {
    pub accrue: bool,
    /// Accrued refresh debt in ps (time elapsed minus tREFI credited per REF).
    pub balance: i64,
    pub last_t: u64,
    pub postpone_reported: bool,
    pub window: VecDeque<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RdRec {
    pub cycle: u64,
    pub bc4: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WrRec {
    pub cycle: u64,
    /// Cycle of the end of the write data (tWTR / tWR reference).
    pub end: u64,
    pub bc4_fixed: bool,
    pub ap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    Data { dq: Bits },
    Pre,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Lane {
    /// Differential state: Some(true) = DQS high, None = undriven/unknown.
    pub state: Option<bool>,
    pub driven_since: u64,
    pub last_edge_t: Option<u64>,
    pub last_capture: Option<(u64, usize)>,
    pub last_dq_change: Option<u64>,
    pub last_burst_edge_t: Option<u64>,
    /// (burst cmd cycle, time of the last beat's falling edge) awaiting the postamble end.
    pub post_watch: Option<(u64, u64)>,
    pub x_reported: bool,
    /// Per-bit last DQ change time (data eye) and the one before it (pulse width).
    pub bit_change: [Option<u64>; 8],
    pub bit_prev: [Option<u64>; 8],
    pub dm_change: Option<u64>,
    pub dm_prev: Option<u64>,
    /// Recent captured beats (burst id, beat index, DQS edge time) the hold window is checked against.
    pub edges: VecDeque<(u64, usize, u64)>,
}

/// A literal limit of the checker; with the `mutation` feature `DDR3_MUTATE=lit:<key>:+-1` offsets it by one.
#[inline(always)]
pub(crate) fn lit(key: &str, v: i64) -> i64 {
    v + crate::mutation::lit_delta(key)
}

/// The DDR3 device model. `Clone` gives snapshots (e.g. a post-initialization state per test).
#[derive(Clone)]
pub struct Device {
    pub(crate) cfg: Config,
    pub(crate) geo: Geometry,
    pub(crate) tm: Timings,
    /// The pristine timings `timings()` hands to tests while `tm` carries a mutated limit.
    pub(crate) tm_true: Timings,
    pub(crate) mr: ModeRegisters,
    pub(crate) lat: Latency,
    pub(crate) mem: Memory,
    pub(crate) banks: Vec<Bank>,
    pub(crate) rank: Rank,
    pub(crate) init: InitTrack,
    pub(crate) resets: u32,
    // time and pins
    pub(crate) t: u64,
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
    pub(crate) last_cross_t: Option<u64>,
    pub(crate) rises: VecDeque<(u64, u64)>,
    pub(crate) stable: u64,
    pub(crate) stable_since: u64,
    pub(crate) ck_x_reported: bool,
    // CKE
    pub(crate) cke_prev: bool,
    pub(crate) cke_pin_t: u64,
    /// Edge at which CKE last went high (PDX, SRX, initialization), for tCKE.
    pub(crate) cke_high_from: Option<u64>,
    // history
    pub(crate) last_mrs: Option<u64>,
    pub(crate) faw: VecDeque<u64>,
    pub(crate) last_rd: Option<RdRec>,
    pub(crate) last_wr: Option<WrRec>,
    pub(crate) last_act: Option<u64>,
    pub(crate) last_pre: Option<u64>,
    pub(crate) last_ref: Option<u64>,
    pub(crate) ref_until: u64,
    pub(crate) zq: Option<(u64, Rule)>,
    pub(crate) zqcl_done: bool,
    pub(crate) srx: Option<u64>,
    pub(crate) need_extra_ref: bool,
    /// (cycle of the last PDX, it was a slow exit with the DLL frozen)
    pub(crate) pdx: Option<(u64, bool)>,
    /// A REF was issued after the last slow-exit PDX and before the next PDE (§4.17.3 Case 2).
    pub(crate) ref_after_slow_pdx: bool,
    pub(crate) cpded_from: Option<u64>,
    /// DLL locked from this cycle (None = never reset since it was enabled).
    pub(crate) dll_lock: Option<u64>,
    pub(crate) refresh: Refresh,
    // data path
    pub(crate) slots: BTreeMap<u64, Slot>,
    pub(crate) driving: bool,
    pub(crate) writes: Vec<WriteBurst>,
    pub(crate) lanes: Vec<Lane>,
    pub(crate) bus_busy_until: u64,
    pub(crate) out: PinsOut,
    // checker
    pub(crate) viol: Vec<Violation>,
    pub(crate) fatal: Option<Violation>,
    pub(crate) cmd_viol: Vec<Rule>,
    pub(crate) cur_cmd: Option<&'static str>,
    // features
    pub(crate) odt: OdtState,
    pub(crate) wl: WlState,
    pub(crate) mpr: MprState,
    pub(crate) eye: Option<EyeCfg>,
    pub(crate) eye_total: (i64, i64),
    /// Debug trace of decoded commands (`enable_trace`).
    pub(crate) trace: Option<Vec<String>>,
    /// Addendum state (`crate::addenda`): the supply voltage, the specification version that applies at it, the addendum violations.
    pub(crate) supply_mv: Option<i64>,
    pub(crate) active_std: crate::addenda::Standard,
    pub(crate) add_viol: Vec<crate::addenda::AddViolation>,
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
            banks: vec![Bank::default(); 8],
            rank: Rank::PowerOn,
            init: InitTrack {
                order_pos: -1,
                ..InitTrack::default()
            },
            resets: 0,
            t: 0,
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
            last_cross_t: None,
            rises: VecDeque::new(),
            stable: 0,
            stable_since: 0,
            ck_x_reported: false,
            cke_prev: false,
            cke_pin_t: 0,
            cke_high_from: None,
            last_mrs: None,
            faw: VecDeque::new(),
            last_rd: None,
            last_wr: None,
            last_act: None,
            last_pre: None,
            last_ref: None,
            ref_until: 0,
            zq: None,
            zqcl_done: false,
            srx: None,
            need_extra_ref: false,
            pdx: None,
            ref_after_slow_pdx: false,
            cpded_from: None,
            dll_lock: None,
            refresh: Refresh::default(),
            slots: BTreeMap::new(),
            driving: false,
            writes: Vec::new(),
            lanes: vec![Lane::default(); lanes],
            bus_busy_until: 0,
            out: PinsOut::default(),
            viol: Vec::new(),
            fatal: None,
            cmd_viol: Vec::new(),
            cur_cmd: None,
            odt: OdtState::default(),
            wl: WlState::default(),
            mpr: MprState::default(),
            eye: None,
            eye_total: (0, 0),
            trace: None,
            supply_mv: None,
            active_std: cfg.options.standard,
            add_viol: Vec::new(),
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
    pub fn refresh_debt_ps(&self) -> i64 {
        self.refresh.balance
    }
    pub fn odt_state(&self) -> &OdtState {
        &self.odt
    }
    pub fn wl_state(&self) -> &WlState {
        &self.wl
    }
    pub fn mpr_state(&self) -> &MprState {
        &self.mpr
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
                Some(a) if (now as i64) < a as i64 + self.tm.t("tRCD").nck => BankState::Activating,
                _ => BankState::Active,
            };
        }
        match b.pre {
            Some(p) if p > now => BankState::AutoPrecharge,
            Some(p) if (now as i64) < p as i64 + self.tm.t("tRP").nck => BankState::Precharging,
            _ => BankState::Idle,
        }
    }

    pub fn rank_state(&self) -> RankState {
        match self.rank {
            Rank::PowerOn => RankState::PowerOn,
            Rank::Reset { .. } => RankState::Reset,
            Rank::WaitCke { .. } => RankState::ResetReleased,
            Rank::Init => RankState::Initialization,
            Rank::PowerDown { active, .. } => {
                if active {
                    RankState::ActivePowerDown
                } else {
                    RankState::PrechargePowerDown
                }
            }
            Rank::SelfRefresh { .. } => RankState::SelfRefresh,
            Rank::Active => {
                if self.mr.mpr() {
                    RankState::Mpr
                } else if self.mr.write_leveling() {
                    RankState::WriteLeveling
                } else if self.cyc < self.ref_until {
                    RankState::Refreshing
                } else if self.zq.is_some_and(|(e, _)| self.cyc < e) {
                    RankState::ZqCalibration
                } else if (0..8).all(|i| self.bank_state(i) == BankState::Idle) {
                    RankState::Idle
                } else {
                    RankState::BanksActive
                }
            }
        }
    }

    // ------------------------------------------------------------------ reporting

    pub(crate) fn report(&mut self, rule: Rule, bank: Option<u32>, detail: String) {
        let v = Violation {
            rule,
            t_ps: self.t,
            cycle: self.cyc,
            command: self.cur_cmd,
            bank,
            detail,
            src: rule.src(),
        };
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
    pub(crate) fn need(
        &mut self,
        rule: Rule,
        since: Option<u64>,
        nck: i64,
        bank: Option<u32>,
        what: &str,
    ) -> bool {
        let nck = nck + crate::mutation::rule_delta(rule.name());
        match since {
            Some(s) if (self.cyc as i64) < s as i64 + nck => {
                let d = format!(
                    "{what}: {} nCK after the reference (need {nck})",
                    self.cyc as i64 - s as i64
                );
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

    pub(crate) fn frac_ge(&self, ps: i64, micro: i64) -> bool {
        (ps as i128) * 1_000_000 >= micro as i128 * self.tck_ps as i128
    }
    pub(crate) fn frac_le(&self, ps: i64, micro: i64) -> bool {
        (ps as i128) * 1_000_000 <= micro as i128 * self.tck_ps as i128
    }

    pub(crate) fn lane_dq_mask(&self, lane: usize) -> u32 {
        match self.cfg.width {
            crate::config::Width::X16 => 0xff << (8 * lane),
            w => (1 << w.dq_bits()) - 1,
        }
    }
    pub(crate) fn dm_lane_mask(&self, lane: usize) -> u32 {
        1 << lane
    }
    pub(crate) fn dq_mask(&self) -> u32 {
        (1u32 << self.cfg.width.dq_bits()) - 1
    }

    /// Recompute RL/WL terms from the mode registers (illegal codes keep the previous value).
    pub(crate) fn recompute_latency(&mut self) {
        let cl = self.mr.cl().map_or(self.lat.cl, |c| c as i64);
        let al = self.mr.al().unwrap_or(0);
        let wr = self.mr.wr() as i64;
        self.lat = Latency {
            cl,
            cwl: self.mr.cwl() as i64,
            al,
            wr,
            dll_off: !self.mr.dll_enable(),
        };
    }

    pub(crate) fn burst_is_bc4(&self, burst: command::BurstSel) -> bool {
        match burst {
            command::BurstSel::Bc4 => true,
            command::BurstSel::Bl8 => false,
            command::BurstSel::Fixed => self.mr.burst_mode() == BurstMode::Fixed4,
        }
    }

    // ------------------------------------------------------------------ eval

    /// Evaluate at time `t_ps` with the current input pins (DD2): call on every input change. Idempotent for repeated calls with the same
    /// time and pins. Returns the outputs (they change only at CK crossings, plus the write-leveling feedback at DQS crossings).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if self.started && t_ps < self.t {
            panic!("ddr3: time went backwards ({} -> {t_ps})", self.t);
        }
        self.t = t_ps;
        self.cur_cmd = None;
        if !self.started {
            self.started = true;
            self.pins = *p;
            (self.ca_val, self.ca_unk) = pack_ca(p);
            self.ck = ck_state(p);
            self.cke_pin_t = t_ps;
        }
        // RESET# (asynchronous).
        match p.reset_n.level() {
            None => {
                if !matches!(self.rank, Rank::PowerOn) && self.pins.reset_n.level().is_some() {
                    self.report(Rule::x_clock, None, "RESET# is X/Z".into());
                }
            }
            Some(false) => {
                if !matches!(self.rank, Rank::Reset { .. }) {
                    self.enter_reset(t_ps);
                }
            }
            Some(true) => {
                if let Rank::Reset { since_t } = self.rank {
                    self.release_reset(t_ps, since_t, p);
                }
            }
        }
        if p.cke.diff(&self.pins.cke, 1) != 0 {
            self.cke_pin_t = t_ps;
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
                if !self.ck_x_reported
                    && self.cke_prev
                    && matches!(self.rank, Rank::Active | Rank::Init)
                {
                    self.ck_x_reported = true;
                    self.report(Rule::x_clock, None, "CK/CK# X/Z while CKE is high".into());
                }
            }
        }
        if matches!(self.rank, Rank::Reset { .. } | Rank::PowerOn) {
            if (old_ck, self.ck) == (Some(false), Some(true)) {
                // Count edges and clock stability while in reset (§3.3.1 step 3 needs a stable clock before CKE).
                self.clock_edge_only();
                if matches!(self.rank, Rank::PowerOn) && p.cke.level() == Some(true) {
                    self.report(
                        Rule::init_no_reset,
                        None,
                        "CKE high before any RESET# assertion".into(),
                    );
                }
            }
            self.out = PinsOut::default();
            return self.out;
        }
        match (old_ck, self.ck) {
            (Some(false), Some(true)) => self.ck_rise(),
            (Some(true), Some(false)) => self.ck_fall(),
            _ => {}
        }
        self.track_dqs(p, &prev_pins);
        self.update_rtt_out();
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
        let receivers_on = matches!(
            self.rank,
            Rank::Active | Rank::Init | Rank::PowerDown { .. } | Rank::SelfRefresh { .. }
        );
        let tih = self.tm.t("tIH").ps as u64;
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
            let was_sampled_between = self.ca_relevant_t[bit as usize] != u64::MAX
                && self.ca_relevant_t[bit as usize] > last;
            if receivers_on
                && (self.ca_changed_ever >> bit) & 1 == 1
                && t - last < tipw
                && (bit == B_CKE || bit == B_CS || was_sampled_between)
            {
                pw_bad.get_or_insert(bit);
            }
            self.ca_change[bit as usize] = t;
        }
        self.ca_changed_ever |= changed;
        if let Some(bit) = hold_bad {
            let rt = self.rise_t.unwrap_or(0);
            self.report(
                Rule::tIH,
                None,
                format!(
                    "{} changed {} ps after CK (tIH {tih} ps)",
                    ca_name(bit),
                    t - rt
                ),
            );
        }
        if let Some(bit) = pw_bad {
            self.report(
                Rule::tIPW,
                None,
                format!("{} pulse narrower than tIPW {tipw} ps", ca_name(bit)),
            );
        }
    }

    // ------------------------------------------------------------------ clock

    fn period_good(&self, period: i64) -> bool {
        let (jmin, jmax) = self.tm.jit;
        period >= self.tck() + jmin && period <= self.tck() + jmax
    }

    pub(crate) fn clock_edge_only(&mut self) {
        let t = self.t;
        self.cyc += 1;
        let prev = self.rise_t.replace(t);
        self.last_cross_t = Some(t);
        self.rises.push_back((self.cyc, t));
        if self.rises.len() > 64 {
            self.rises.pop_front();
        }
        let good = prev.is_some_and(|p| self.period_good((t - p) as i64));
        if good {
            if self.stable == 0 {
                self.stable_since = prev.unwrap_or(t);
            }
            self.stable += 1;
        } else {
            self.stable = 0;
        }
    }

    fn ck_rise(&mut self) {
        let t = self.t;
        self.cyc += 1;
        let tck = self.tck();
        let prev = self.rise_t;
        self.rise_t = Some(t);
        self.last_cross_t = Some(t);
        self.rises.push_back((self.cyc, t));
        if self.rises.len() > 64 {
            self.rises.pop_front();
        }
        // write-leveling feedback: a CK crossing shortly after a DQS rising edge violates tWLH
        self.wl_ck_crossing(true);
        let (jmin, jmax) = self.tm.jit;
        let mut good = false;
        if let Some(pr) = prev {
            let period = (t - pr) as i64;
            good = self.period_good(period);
            let checked = matches!(self.rank, Rank::Active | Rank::Init) && self.stable > 0;
            if !good && let Rank::PowerDown { active, .. } = self.rank {
                // §4.7: the clock may change only in self refresh or precharge power down, with ODT low.
                if active {
                    self.report(
                        Rule::freq_change,
                        None,
                        "clock frequency changed in active power down".into(),
                    );
                } else if self.pins.odt.level() != Some(false) {
                    self.report(
                        Rule::freq_change,
                        None,
                        "clock frequency changed in precharge power down with ODT not low".into(),
                    );
                }
            }
            if !good && checked {
                self.report(
                    Rule::tCK_abs,
                    None,
                    format!(
                        "CK period {period} ps outside tCK(abs) [{}, {}] ps",
                        tck + jmin,
                        tck + jmax
                    ),
                );
            }
            if let (Some(f), true) = (self.fall_t, checked)
                && f > pr
            {
                let low = (t - f) as i64;
                if let (Some(m), _) = self.tm.frac("tCL(abs)")
                    && !self.frac_ge(low, m)
                {
                    self.report(Rule::tCL_abs, None, format!("CK low {low} ps < tCL(abs)"));
                }
            }
            if let Rank::SelfRefresh { entry_cycle, .. } = self.rank
                && (self.cyc as i64 - entry_cycle as i64) <= self.tm.t("tCKSRE").nck
                && !good
            {
                self.report(
                    Rule::tCKSRE,
                    None,
                    format!(
                        "clock changed/stopped {} nCK after SRE",
                        self.cyc - entry_cycle
                    ),
                );
            }
        }
        if good {
            if self.stable == 0 {
                self.stable_since = prev.unwrap_or(t);
            }
            self.stable += 1;
        } else {
            self.stable = 0;
        }
        self.slot_edge(2 * self.cyc);
        self.refresh_tick(t);
        // Finalize write bursts due at this edge (before the command of this edge).
        let due: Vec<usize> = (0..self.writes.len())
            .filter(|&i| self.writes[i].finalize_cycle() <= self.cyc)
            .collect();
        for i in due.into_iter().rev() {
            let w = self.writes.remove(i);
            self.finalize_write(w);
        }
        self.check_lazy();
        let frame = CaFrame::sample(t, self.cyc, &self.pins);
        let cke_prev = self.cke_prev;
        self.setup_check(cke_prev, &frame);
        let cke = frame.cke.level();
        match self.rank {
            Rank::WaitCke { release_t } => {
                if cke == Some(true) {
                    self.cke_first_high(release_t, &frame);
                    self.cke_prev = true;
                }
                return;
            }
            Rank::PowerOn | Rank::Reset { .. } => return,
            _ => {}
        }
        self.odt_edge(&frame);
        let ctx = DecodeCtx {
            cke_prev,
            otf: self.mr.burst_mode() == BurstMode::Otf,
        };
        let cmd = command::decode(&frame, ctx);
        self.command(&frame, cmd);
        if let Some(c) = cke {
            self.cke_prev = c;
        }
    }

    fn ck_fall(&mut self) {
        let t = self.t;
        if let Some(r) = self.rise_t
            && matches!(
                self.rank,
                Rank::Active | Rank::Init | Rank::PowerDown { .. }
            )
            && self.stable > 0
        {
            let high = (t - r) as i64;
            if let (Some(m), _) = self.tm.frac("tCH(abs)")
                && !self.frac_ge(high, m)
            {
                self.report(Rule::tCH_abs, None, format!("CK high {high} ps < tCH(abs)"));
            }
        }
        self.fall_t = Some(t);
        self.last_cross_t = Some(t);
        self.wl_ck_crossing(false);
        if matches!(self.rank, Rank::PowerOn | Rank::Reset { .. }) {
            return;
        }
        self.slot_edge(2 * self.cyc + 1);
        self.odt_fall();
    }

    /// Command/address setup (tIS) at this rising edge, and record which bits were sampled (for tIH / tIPW).
    fn setup_check(&mut self, cke_prev: bool, f: &CaFrame) {
        let mut mask: u64 = 1 << B_CKE;
        let active = matches!(
            self.rank,
            Rank::Active | Rank::Init | Rank::PowerDown { .. } | Rank::SelfRefresh { .. }
        );
        if !active {
            self.ca_relevant_mask = 0;
            return;
        }
        let cke = f.cke.level().unwrap_or(false);
        if cke_prev || cke {
            mask |= 1 << B_CS;
            if f.cs_n.level() == Some(false) && cke_prev {
                mask |= 1 << B_RAS | 1 << B_CAS | 1 << B_WE;
                mask |= 0xffffu64 << B_A0;
                mask |= 7 << B_BA0;
            }
        }
        // ODT is sampled (tIS/tIH) whenever on-die termination is enabled; with RTT disabled the receiver is not specified.
        if self.mr.rtt_nom().unwrap_or(0) != 0 || self.mr.rtt_wr().unwrap_or(0) != 0 {
            mask |= 1 << B_ODT;
        }
        let t = self.t;
        let tis = self.tm.t("tIS").ps as u64;
        let mut bad: Option<u32> = None;
        for bit in 0..NCA as u32 {
            if (mask >> bit) & 1 == 0 {
                continue;
            }
            self.ca_relevant_t[bit as usize] = t;
            if (self.ca_changed_ever >> bit) & 1 == 1 && t - self.ca_change[bit as usize] < tis {
                bad.get_or_insert(bit);
            }
        }
        self.ca_relevant_mask = mask;
        if let Some(bit) = bad {
            let s = t - self.ca_change[bit as usize];
            self.report(
                Rule::tIS,
                None,
                format!("{} set up {s} ps before CK (tIS {tis} ps)", ca_name(bit)),
            );
        }
    }

    // ------------------------------------------------------------------ lazily checked durations

    fn check_lazy(&mut self) {
        let now = self.cyc;
        // tRAS(max).
        let tras_max = self.tm.tmax("tRAS(max)").map_or(i64::MAX / 4, |t| t.nck) as u64;
        for i in 0..self.banks.len() {
            let b = &self.banks[i];
            if b.row.is_some() && !b.tras_max_reported && b.act.is_some_and(|a| now > a + tras_max)
            {
                self.banks[i].tras_max_reported = true;
                self.report(
                    Rule::tRAS_max,
                    Some(i as u32),
                    "row open longer than 9 x tREFI".into(),
                );
            }
        }
        // tPD(max).
        if let Rank::PowerDown {
            entry_t,
            max_reported: false,
            entry_cycle,
            active,
            slow,
        } = self.rank
        {
            let max = lit("tPD_max", 9 * self.tm.trefi.ps) as u64;
            if self.t - entry_t > max {
                self.rank = Rank::PowerDown {
                    entry_t,
                    max_reported: true,
                    entry_cycle,
                    active,
                    slow,
                };
                self.report(
                    Rule::tPD_max,
                    None,
                    format!("power-down for {} ps > 9 x tREFI", self.t - entry_t),
                );
            }
        }
        // Initialization completes (§3.3.1 steps 10-12).
        if self.rank == Rank::Init
            && let Some(z) = self.init.zqcl
            && now as i64 >= z as i64 + self.tm.t("tZQinit").nck
            && self.dll_lock.is_some_and(|d| now >= d)
        {
            self.rank = Rank::Active;
            self.refresh = Refresh {
                accrue: true,
                last_t: self.t,
                ..Refresh::default()
            };
        }
    }

    fn refresh_tick(&mut self, t: u64) {
        let accrue =
            self.refresh.accrue && matches!(self.rank, Rank::Active | Rank::PowerDown { .. });
        if accrue {
            self.refresh.balance += (t - self.refresh.last_t) as i64;
        }
        self.refresh.last_t = t;
        let trefi = self.tm.trefi.ps;
        if self.refresh.balance > lit("tREFI_postpone", 9 * trefi) {
            if !self.refresh.postpone_reported {
                self.refresh.postpone_reported = true;
                self.report(
                    Rule::tREFI_postpone,
                    None,
                    "more than 8 refreshes postponed (9 x tREFI without REF)".into(),
                );
            }
        } else {
            self.refresh.postpone_reported = false;
        }
    }

    // ------------------------------------------------------------------ commands

    fn command(&mut self, f: &CaFrame, cmd: Command) {
        self.cmd_viol.clear();
        self.cur_cmd = if cmd.is_des() { None } else { Some(cmd.abbr()) };
        let now = self.cyc;
        // tCPDED: NOP/DES on the edges after CKE goes low (§4.17.1).
        if let Some(from) = self.cpded_from {
            if (now as i64 - from as i64) <= self.tm.t("tCPDED").nck
                && matches!(cmd, Command::CkeLow)
            {
                if f.cs_n.level() != Some(true) && f.ras_n.level() != Some(true) {
                    // CKE low with a NOP on the bus is the legal power-down entry form; any other command is flagged below by decode.
                }
            } else {
                self.cpded_from = None;
            }
        }
        match cmd {
            Command::Unknown { pin } => {
                self.report(
                    Rule::x_cmd,
                    None,
                    format!("{pin} is X/Z at a CK rising edge"),
                );
                return;
            }
            Command::Illegal { why } => {
                self.report(Rule::cmd_illegal, None, why.into());
                return;
            }
            _ => {}
        }
        match self.rank {
            Rank::PowerDown { .. } => {
                match cmd {
                    Command::CkeLow => {
                        if self.cpded_from.is_some()
                            && f.cs_n.level() == Some(false)
                            && f.ras_n.level() == Some(false)
                        {
                            self.report(
                                Rule::tCPDED,
                                None,
                                "command registered while CKE is low (power down)".into(),
                            );
                        }
                    }
                    Command::Pdx => self.cmd_pdx(),
                    Command::Srx { .. } => self.cmd_pdx(),
                    _ => self.report(
                        Rule::state,
                        None,
                        format!("{} while in power-down", cmd.abbr()),
                    ),
                }
                return;
            }
            Rank::SelfRefresh { .. } => {
                match cmd {
                    Command::CkeLow => {}
                    Command::Srx { nop } => self.cmd_srx(nop),
                    Command::Pdx => self.cmd_srx(true),
                    _ => self.report(
                        Rule::state,
                        None,
                        format!("{} while in self refresh", cmd.abbr()),
                    ),
                }
                return;
            }
            #[allow(clippy::collapsible_match)]
            // init_command needs `&mut self`, which a match guard cannot take
            Rank::Init => {
                if self.init_command(&cmd) {
                    return;
                }
            }
            _ => {}
        }
        if self.cpded_from.is_some() && !cmd.is_des() {
            // CKE just rose / fell: handled by the PDE/PDX paths.
        }
        if cmd.is_des() && !matches!(cmd, Command::CkeLow) {
            self.cpded_none_check(f);
            return;
        }
        if cmd != Command::Pde {
            self.common_checks(&cmd);
        }
        let trace_cmd = cmd;
        self.trace_line(|| format!("{trace_cmd:?}"));
        match cmd {
            Command::Act { ba, row } => self.cmd_act(ba, row, !f.a.is_known(0xffff)),
            Command::Rd { ba, col, ap, burst } => {
                self.cmd_rd(ba, col, ap, burst, !f.a.is_known(0x3ff | 1 << 11 | 1 << 13))
            }
            Command::Wr { ba, col, ap, burst } => {
                self.cmd_wr(ba, col, ap, burst, !f.a.is_known(0x3ff | 1 << 11 | 1 << 13))
            }
            Command::Pre { ba } => self.cmd_pre(Some(ba)),
            Command::Prea => self.cmd_pre(None),
            Command::Ref => self.cmd_ref(),
            Command::Mrs { mr, op } => self.cmd_mrs(mr, op),
            Command::Zqcl => self.cmd_zq(true),
            Command::Zqcs => self.cmd_zq(false),
            Command::Sre => self.cmd_sre(),
            Command::Pde => self.cmd_pde(),
            Command::Srx { .. } | Command::Pdx => {
                self.report(
                    Rule::state,
                    None,
                    format!("{} while not in power-down / self refresh", cmd.abbr()),
                );
            }
            _ => {}
        }
        let _ = now;
    }

    fn cpded_none_check(&mut self, _f: &CaFrame) {}

    /// Checks that apply to every real command (not NOP/DES): refresh, MRS, ZQ, SR/PD exit windows, MPR and write leveling restrictions.
    fn common_checks(&mut self, cmd: &Command) {
        let now = self.cyc;
        // tRFC
        {
            let since = self.last_ref;
            let n = self.tm.t("tRFC(min)").nck;
            self.need(Rule::tRFC, since, n, None, "command inside tRFC");
        }
        // tMOD / tMRD
        if let Some(m) = self.last_mrs {
            if matches!(cmd, Command::Mrs { .. }) {
                let n = self.tm.t("tMRD").nck;
                self.need(Rule::tMRD, Some(m), n, None, "MRS to MRS");
            } else {
                let n = self.tm.t("tMOD").nck;
                self.need(Rule::tMOD, Some(m), n, None, "MRS to non-MRS command");
            }
        }
        // ZQ calibration: only NOP/DES until done
        if let Some((end, rule)) = self.zq
            && now < end
        {
            let d = format!("{} inside ZQ calibration", cmd.abbr());
            self.report(rule, None, d);
        }
        // exit from self refresh
        if let Some(s) = self.srx {
            let txs = self.tm.t("tXS").nck;
            let ok = self.need(Rule::tXS, Some(s), txs, None, "command after SRX");
            let _ = ok;
            if matches!(cmd, Command::Rd { .. }) {
                let n = self.tm.t("tXSDLL").nck;
                self.need(Rule::tXSDLL, Some(s), n, None, "RD after SRX");
            }
        }
        // exit from power down
        if let Some((p, slow)) = self.pdx {
            let n = self.tm.t("tXP").nck;
            self.need(Rule::tXP, Some(p), n, None, "command after PDX");
            if slow && matches!(cmd, Command::Rd { .. }) {
                let n = self.tm.t("tXPDLL").nck;
                self.need(Rule::tXPDLL, Some(p), n, None, "RD after slow-exit PDX");
            }
        }
        // write leveling / MPR restrictions
        if self.mr.write_leveling() && !matches!(cmd, Command::Mrs { .. }) {
            self.report(
                Rule::wl_usage,
                None,
                format!(
                    "{} in write leveling mode (only NOP/DES and MRS)",
                    cmd.abbr()
                ),
            );
        }
        if self.mr.mpr() && !matches!(cmd, Command::Rd { .. } | Command::Mrs { .. }) {
            self.report(
                Rule::mpr_usage,
                None,
                format!("{} in MPR mode (only RD/RDA and MRS)", cmd.abbr()),
            );
        }
        // DLL on: a command that needs it
        if matches!(cmd, Command::Rd { .. }) {
            self.dll_check();
        }
    }

    pub(crate) fn dll_check(&mut self) {
        if !self.mr.dll_enable() {
            return;
        }
        match self.dll_lock {
            Some(l) if self.cyc >= l => {}
            _ => {
                let d = match self.dll_lock {
                    Some(l) => format!("RD {} nCK before the DLL is locked", l - self.cyc),
                    None => "RD with the DLL enabled but never reset (not locked)".to_string(),
                };
                self.report(Rule::tDLLK, None, d);
            }
        }
    }

    /// All banks precharged with tRP met, no burst in progress (MRS, REF, ZQ, SRE, MPR entry need it).
    pub(crate) fn all_banks_idle_check(&mut self, what: &str) {
        let now = self.cyc;
        let trp = self.tm.t("tRP").nck;
        for i in 0..8usize {
            let (row, pre, busy) = {
                let b = &self.banks[i];
                (b.row, b.pre, b.rd_busy_until.max(b.wr_busy_until))
            };
            if row.is_some() {
                self.report(
                    Rule::state,
                    Some(i as u32),
                    format!("{what} with bank {i} open"),
                );
            } else if let Some(p) = pre {
                if p > now {
                    self.report(
                        Rule::state,
                        Some(i as u32),
                        format!("{what} before the auto precharge of bank {i} begins"),
                    );
                } else {
                    self.need(Rule::tRP, Some(p), trp, Some(i as u32), what);
                }
            }
            if busy > now {
                self.report(
                    Rule::state,
                    Some(i as u32),
                    format!("{what} while a burst of bank {i} is in progress"),
                );
            }
        }
        if self.bus_busy_until > now {
            self.report(
                Rule::state,
                None,
                format!("{what} while a data burst is in progress"),
            );
        }
    }

    // ------------------------------------------------------------------ bank commands

    fn cmd_act(&mut self, ba: u32, row: u32, x_addr: bool) {
        let i = ba as usize;
        let now = self.cyc;
        if self.mr.mpr() {
            // reported by common_checks
        }
        if self.banks[i].row.is_some() {
            self.report(
                Rule::state,
                Some(ba),
                "ACT to a bank with an open row".into(),
            );
        } else if let Some(p) = self.banks[i].pre {
            if p > now {
                self.report(
                    Rule::state,
                    Some(ba),
                    "ACT before the auto precharge of the bank begins".into(),
                );
            } else if self.banks[i].pre_from_wra {
                // tDAL = WR + RU(tRP / tCK) from the end of the write data (Table 68; the precharge begin is WR after it, tRAS permitting).
                let n = self.lat.wr + self.tm.t("tRP").nck;
                let e = self.banks[i].last_wr_end;
                self.need(
                    Rule::tDAL,
                    e,
                    n,
                    Some(ba),
                    "end of write data to ACT after WRA",
                );
            } else {
                let n = self.tm.t("tRP").nck;
                self.need(Rule::tRP, Some(p), n, Some(ba), "PRE to ACT");
            }
        }
        let trc = self.tm.t("tRC").nck;
        let act = self.banks[i].act;
        self.need(Rule::tRC, act, trc, Some(ba), "ACT to ACT of the bank");
        let trrd = self.tm.t("tRRD").nck;
        let la = self.last_act;
        self.need(Rule::tRRD, la, trrd, Some(ba), "ACT to ACT");
        let tfaw = self.tm.t("tFAW").nck;
        if self.faw.len() >= 4 {
            let first = self.faw[self.faw.len() - 4];
            self.need(Rule::tFAW, Some(first), tfaw, Some(ba), "fifth ACT in tFAW");
        }
        let b = &mut self.banks[i];
        b.row = Some(row & ((1u32 << self.geo.row_bits) - 1));
        b.act = Some(now);
        b.pre = None;
        b.pre_from_wra = false;
        b.tras_max_reported = false;
        b.last_rd = None;
        b.last_wr_end = None;
        b.last_wr = None;
        b.last_read_h = None;
        b.poisoned = x_addr || !self.cmd_viol.is_empty();
        self.last_act = Some(now);
        self.faw.push_back(now);
        while self.faw.len() > 4 {
            self.faw.pop_front();
        }
    }

    /// Checks shared by RD/WR on the addressed bank; returns whether the row is open.
    fn rw_bank_checks(&mut self, i: usize, write: bool) -> bool {
        let ba = i as u32;
        let what = if write { "WR" } else { "RD" };
        if self.banks[i].row.is_none() {
            self.report(
                Rule::state,
                Some(ba),
                format!("{what} to a bank without an open row"),
            );
            return false;
        }
        let trcd = self.tm.t("tRCD").nck - self.lat.al;
        let act = self.banks[i].act;
        self.need(
            Rule::tRCD,
            act,
            trcd.max(1),
            Some(ba),
            &format!("ACT to {what}"),
        );
        true
    }

    fn cas_checks(&mut self, ba: u32, write: bool) {
        let tccd = self.tm.t("tCCD").nck;
        let lr = self.last_rd;
        let lw = self.last_wr;
        let rl = self.lat.rl();
        let wl = self.lat.wl();
        if let Some(r) = lr {
            if write {
                let ccd = if r.bc4 { tccd / 2 } else { tccd };
                self.need(
                    Rule::tRTW,
                    Some(r.cycle),
                    rl + ccd + 2 - wl,
                    Some(ba),
                    "RD to WR",
                );
            } else {
                self.need(Rule::tCCD, Some(r.cycle), tccd, Some(ba), "RD to RD");
            }
        }
        if let Some(w) = lw {
            if write {
                self.need(Rule::tCCD, Some(w.cycle), tccd, Some(ba), "WR to WR");
            } else {
                let twtr = self.tm.t("tWTR").nck;
                self.need(
                    Rule::tWTR,
                    Some(w.end),
                    twtr,
                    Some(ba),
                    "end of write data to RD",
                );
            }
        }
    }

    fn cmd_pre(&mut self, which: Option<u32>) {
        let idx: Vec<usize> = match which {
            Some(ba) => vec![ba as usize],
            None => (0..8).collect(),
        };
        let now = self.cyc;
        for i in idx {
            let bank = Some(i as u32);
            if self.banks[i].row.is_none() {
                continue;
            }
            let (act, last_rd, last_wr_end) = {
                let b = &self.banks[i];
                (b.act, b.last_rd, b.last_wr_end)
            };
            let tras = self.tm.t("tRAS").nck;
            let mut bad = false;
            let before = self.cmd_viol.len();
            self.need(Rule::tRAS, act, tras, bank, "ACT to PRE");
            if self.cmd_viol.len() > before {
                bad = true;
                self.mem_poison_row(i);
            }
            if let Some(r) = last_rd {
                let n = self.tm.t("tRTP").nck + self.lat.al;
                let before = self.cmd_viol.len();
                self.need(Rule::tRTP, Some(r), n, bank, "RD to PRE");
                if self.cmd_viol.len() > before {
                    self.poison_pending_read(i);
                }
            }
            if let Some(e) = last_wr_end {
                let n = self.tm.t("tWR").nck;
                let before = self.cmd_viol.len();
                self.need(Rule::tWR, Some(e), n, bank, "end of write data to PRE");
                if self.cmd_viol.len() > before
                    && let Some((row, col, bc4)) = self.banks[i].last_wr
                {
                    self.poison_last_write(i as u32, row, col, bc4);
                }
            }
            let _ = bad;
            let b = &mut self.banks[i];
            b.row = None;
            b.pre = Some(now);
            b.pre_from_wra = false;
            b.poisoned = false;
        }
        self.last_pre = Some(now);
    }

    // ---- poisoning helpers

    fn mem_poison_row(&mut self, i: usize) {
        if let Some(row) = self.banks[i].row {
            self.mem.poison_row(i as u32, row);
        }
    }

    fn poison_pending_read(&mut self, i: usize) {
        let _ = i;
        let h_now = 2 * self.cyc;
        let mask = self.dq_mask();
        for (k, s) in self.slots.iter_mut() {
            if *k >= h_now
                && let Slot::Data { dq } = s
            {
                *dq = Bits::x(16).masked(mask);
            }
        }
    }

    fn poison_last_write(&mut self, ba: u32, row: u32, col: u32, bc4: bool) {
        let order = crate::burst::write_order(col & 7, bc4);
        let base = col & !7 & ((1 << self.geo.col_bits) - 1);
        let mask = self.dq_mask() as u16;
        for off in order.iter().flatten() {
            self.mem.write(
                crate::memory::Addr {
                    ba,
                    row,
                    col: base | off,
                },
                Bits::x(16).masked(mask as u32),
                mask,
            );
        }
    }

    fn cmd_ref(&mut self) {
        let now = self.cyc;
        self.all_banks_idle_check("REF");
        // tRC: REF is "ACT to ACT or REF command period"
        let trc = self.tm.t("tRC").nck;
        for i in 0..8 {
            let a = self.banks[i].act;
            self.need(Rule::tRC, a, trc, Some(i as u32), "ACT to REF");
        }
        if self.mr.mpr() || self.mr.write_leveling() {
            // reported by common_checks
        }
        self.ref_until = now + self.tm.t("tRFC(min)").nck as u64;
        self.last_ref = Some(now);
        if self.pdx.is_some_and(|(_, slow)| slow) {
            self.ref_after_slow_pdx = true;
        }
        self.need_extra_ref = false;
        // refresh accounting (§4.15): credit tREFI, at most 8 pulled in, at most 16 REF within 2 x tREFI
        let trefi = self.tm.trefi.ps;
        self.refresh.balance -= trefi;
        let floor = -lit("tREFI_pullin", 8) * trefi;
        if self.refresh.balance < floor {
            self.refresh.balance = floor;
        }
        let t = self.t;
        self.refresh.window.push_back(t);
        while self
            .refresh
            .window
            .front()
            .is_some_and(|&w| t - w >= 2 * trefi as u64)
        {
            self.refresh.window.pop_front();
        }
        if self.refresh.window.len() as i64 > lit("tREFI_burst", 16) {
            self.report(
                Rule::tREFI_burst,
                None,
                format!(
                    "{} REF within 2 x tREFI (max 16)",
                    self.refresh.window.len()
                ),
            );
        }
    }
}

pub(crate) fn ck_state(p: &PinsIn) -> Option<bool> {
    match (p.ck_t.level(), p.ck_c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}

// The RD / WR command paths and the data capture live in `data.rs`.
impl Device {
    pub(crate) fn cmd_rd(
        &mut self,
        ba: u32,
        col: u32,
        ap: bool,
        burst: command::BurstSel,
        x_addr: bool,
    ) {
        self.do_rd(ba, col, ap, burst, x_addr);
    }
    pub(crate) fn cmd_wr(
        &mut self,
        ba: u32,
        col: u32,
        ap: bool,
        burst: command::BurstSel,
        x_addr: bool,
    ) {
        self.do_wr(ba, col, ap, burst, x_addr);
    }
    pub(crate) fn rw_checks(&mut self, ba: u32, write: bool) -> bool {
        let open = self.rw_bank_checks(ba as usize, write);
        self.cas_checks(ba, write);
        open
    }
}
