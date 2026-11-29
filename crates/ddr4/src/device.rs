// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device: event-driven pin interface (DD2/DD3), rank and bank state, command execution, data path and the
//! timing checker (DD5).

use crate::burst::{read_order, write_order};
use crate::command::{self, BurstSel, CaFrame, Command, DecodeCtx};
use crate::config::{CheckMode, Config, Geometry, Width};
use crate::datapath::{Beat, ReadBurst, WriteBurst};
use crate::eye::{EyeCfg, EyeState, Rx, Tr, dm_index};
use crate::feature::{CommandAction, Ctx, Feature, FrameAction, Request, Requests, WriteAction};
use crate::memory::{Addr, Memory};
use crate::mr::{BurstMode, Fgr, ModeRegisters};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::speedbin;
use crate::timing::{Latency, Timings};
use std::collections::{BTreeMap, VecDeque};

// ---- command/address bit layout for setup/hold/pulse-width tracking
const B_CKE: u32 = 0;
const B_CS: u32 = 1;
const B_ACT: u32 = 2;
const B_A0: u32 = 3; // A0..A17 -> 3..20
const B_BG0: u32 = 21;
const B_BA0: u32 = 23;
const B_PAR: u32 = 25;
const B_ODT: u32 = 26;
const B_C0: u32 = 27;
const NCA: usize = 30;

fn pack_ca(p: &PinsIn) -> (u64, u64) {
    let mut v = 0u64;
    let mut u = 0u64;
    let mut put = |b: Bits, at: u32, n: u32| {
        let m = (1u64 << n) - 1;
        v |= (b.val as u64 & m) << at;
        u |= (b.unk as u64 & m) << at;
    };
    put(p.cke, B_CKE, 1);
    put(p.cs_n, B_CS, 1);
    put(p.act_n, B_ACT, 1);
    put(p.a, B_A0, 18);
    put(p.bg, B_BG0, 2);
    put(p.ba, B_BA0, 2);
    put(p.par, B_PAR, 1);
    put(p.odt, B_ODT, 1);
    put(p.c, B_C0, 3);
    (v, u)
}

fn ca_name(bit: u32) -> &'static str {
    const A: [&str; 18] = [
        "A0",
        "A1",
        "A2",
        "A3",
        "A4",
        "A5",
        "A6",
        "A7",
        "A8",
        "A9",
        "A10/AP",
        "A11",
        "A12/BC_n",
        "A13",
        "WE_n/A14",
        "CAS_n/A15",
        "RAS_n/A16",
        "A17",
    ];
    match bit {
        B_CKE => "CKE",
        B_CS => "CS_n",
        B_ACT => "ACT_n",
        b if (B_A0..B_A0 + 18).contains(&b) => A[(b - B_A0) as usize],
        b if b == B_BG0 => "BG0",
        b if b == B_BG0 + 1 => "BG1",
        b if b == B_BA0 => "BA0",
        b if b == B_BA0 + 1 => "BA1",
        B_PAR => "PAR",
        B_ODT => "ODT",
        _ => "C",
    }
}

/// State of one bank (JESD79-4C §3.1 Figure 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    /// ACT registered, tRCD not yet elapsed.
    Activating,
    /// Row open, no burst in progress.
    Active,
    /// Row open, a read burst of this bank is in progress (command to last data beat).
    Reading,
    /// Row open, a write burst of this bank is in progress (command to the end of its data).
    Writing,
    /// RDA/WRA registered: the internal precharge has not begun yet.
    AutoPrecharge,
    /// Precharge begun, tRP not yet elapsed.
    Precharging,
}

/// State of the rank (JESD79-4C §3.1 Figure 6). MPR and write-leveling modes are reported from the mode registers;
/// their behaviour (and MPSM, PDA, ...) is implemented by the feature modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RankState {
    /// Before the first RESET_n assertion.
    PowerOn,
    /// RESET_n low.
    Reset,
    /// RESET_n high, CKE not yet registered high (§3.3.1 steps 2-4).
    ResetReleased,
    /// CKE high, mode-register / ZQCL initialization (§3.3.1 steps 5-14).
    Initialization,
    /// All banks idle.
    Idle,
    /// At least one bank open, activating, or precharging.
    BanksActive,
    /// MR3 A2 = 1: MPR access mode (§4.10).
    Mpr,
    /// MR1 A7 = 1: write leveling (§4.7).
    WriteLeveling,
    /// REF in progress (tRFC).
    Refreshing,
    /// ZQCL/ZQCS in progress.
    ZqCalibration,
    PrechargePowerDown,
    ActivePowerDown,
    SelfRefresh,
}

#[derive(Clone, Debug, Default)]
struct Bank {
    row: Option<u32>,
    act: Option<u64>,
    /// Cycle the (last) precharge begins (future for a pending auto precharge).
    pre: Option<u64>,
    /// The pending/last precharge came from a WRA (tDAL governs the next ACT).
    pre_from_wra: bool,
    poisoned: bool,
    last_rd: Option<u64>,
    /// tWR reference edge of the last write (WL + 4 / WL + 2).
    last_wr_end: Option<u64>,
    /// (row, col, bc4) of the last write burst (made X when a PRE violates tWR).
    last_wr: Option<(u32, u32, bool)>,
    /// (first half-cycle, beats) of the last read burst (made X when a PRE violates tRTP).
    last_read_h: Option<(u64, u32)>,
    tras_max_reported: bool,
    /// Cycle the last read / write burst of this bank ends on the bus.
    rd_busy_until: u64,
    wr_busy_until: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rank {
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
        max_reported: bool,
    },
    SelfRefresh {
        entry_cycle: u64,
        entry_t: u64,
    },
}

#[derive(Clone, Debug, Default)]
struct InitTrack {
    cke_high_cycle: u64,
    /// Position in the MRS order (MR3, MR6, MR5, MR4, MR2, MR1, MR0) of the last MRS; -1 = none yet.
    order_pos: i32,
    zqcl: Option<u64>,
}

const INIT_ORDER: [u32; 7] = [3, 6, 5, 4, 2, 1, 0];

#[derive(Clone, Debug, Default)]
struct Refresh {
    accrue: bool,
    /// Accrued refresh debt in ps (time elapsed minus tREFI credited per REF).
    balance: i64,
    last_t: u64,
    postpone_reported: bool,
    /// (time, weight in REF4x units) of recent REFs for the burst limit.
    window: VecDeque<(u64, u32)>,
    ref2x: u32,
    ref4x: u32,
}

#[derive(Clone, Copy, Debug)]
struct RdRec {
    cycle: u64,
    rbl: i64,
}

#[derive(Clone, Copy, Debug)]
struct WrRec {
    cycle: u64,
    bg: u32,
    /// WBL/2 term of Table 85 (4, or 2 for BC4 fixed).
    half: i64,
    ap: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Data {
        dq: Bits,
        dbi: Bits,
        drive_dbi: bool,
    },
    Pre {
        high: bool,
    },
}

#[derive(Clone, Debug, Default)]
struct Lane {
    /// Differential state: Some(true) = DQS_t high, None = undriven/unknown.
    state: Option<bool>,
    driven_since: u64,
    last_edge_t: Option<u64>,
    last_capture: Option<(u64, usize)>,
    last_dq_change: Option<u64>,
    /// The last captured beats of this lane (burst id, beat index, DQS edge time): the Rx mask of `crate::eye` is checked against
    /// DQ transitions that happen after the edge.
    edges: VecDeque<(u64, usize, u64)>,
    /// End time of the last captured beat of any previous burst (fresh-preamble detection).
    last_burst_edge_t: Option<u64>,
    /// (burst cmd cycle, time of the last beat's falling edge) awaiting the postamble end.
    post_watch: Option<(u64, u64)>,
    x_reported: bool,
}

/// The DDR4 device model. `Clone` gives snapshots (e.g. a post-initialization state per test).
#[derive(Clone)]
pub struct Device {
    cfg: Config,
    geo: Geometry,
    tm: Timings,
    /// Mutation hook: the pristine timings `timings()` hands to tests while `tm` carries the mutated limit.
    #[cfg(feature = "mutation")]
    tm_true: Timings,
    mr: ModeRegisters,
    lat: Latency,
    mem: Memory,
    banks: Vec<Bank>,
    rank: Rank,
    init: InitTrack,
    resets: u32,
    // time and pins
    t: u64,
    started: bool,
    pins: PinsIn,
    ca_val: u64,
    ca_unk: u64,
    ca_change: [u64; NCA],
    ca_changed_ever: u64,
    ca_relevant_t: [u64; NCA],
    ca_relevant_mask: u64,
    // clock
    ck: Option<bool>,
    cyc: u64,
    rise_t: Option<u64>,
    fall_t: Option<u64>,
    rises: VecDeque<(u64, u64)>,
    stable: u64,
    stable_since: u64,
    ck_x_reported: bool,
    // CKE
    cke_prev: bool,
    cke_level_since_cycle: u64,
    cke_pin_t: u64,
    /// Edge at which CKE last went high (PDX, SRX, initialization), for tCKE.
    cke_high_from: Option<u64>,
    // history
    last_mrs: Option<u64>,
    mrs_mod_exempt: bool,
    mrs_mrd_exempt: bool,
    last_act_bg: [Option<u64>; 4],
    faw: VecDeque<u64>,
    last_rd: Option<RdRec>,
    last_wr: Option<WrRec>,
    last_rd_bg: [Option<u64>; 4],
    last_wr_bg: [Option<u64>; 4],
    last_act: Option<u64>,
    last_pre: Option<u64>,
    last_ref: Option<u64>,
    ref_until: u64,
    ref_mode: u32,
    zq: Option<(u64, Rule)>,
    zqcl_done: bool,
    srx: Option<u64>,
    need_extra_ref: bool,
    pdx: Option<u64>,
    cpded_from: Option<u64>,
    dll_lock: Option<u64>,
    refresh: Refresh,
    // data path
    slots: BTreeMap<u64, Slot>,
    driving: bool,
    writes: Vec<WriteBurst>,
    lanes: Vec<Lane>,
    bus_busy_until: u64,
    out: PinsOut,
    // checker
    viol: Vec<Violation>,
    fatal: Option<Violation>,
    cmd_viol: Vec<Rule>,
    cur_cmd: Option<&'static str>,
    features: Vec<Box<dyn Feature>>,
    // device-feature services (see `feature::Requests`)
    temp_c: i32,
    temp_peak_c: i32,
    dormant: bool,
    /// An MRS held back by a feature (PDA): (MR, opcode, BG1, registration cycle).
    pending_mrs: Option<(u32, u32, bool, u64)>,
    /// Debug trace of decoded commands, committed writes and scheduled reads (`enable_trace`), drained by `take_trace`.
    trace: Option<Vec<String>>,
    /// The DQ data eye (`set_eye`); None = the zero-width setup / hold rule only.
    eye: Option<EyeState>,
}

/// A literal limit of the checker; with the `mutation` feature `DDR4_MUTATE=lit:<key>:+-1` offsets it by one.
#[inline(always)]
fn lit(_key: &str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    {
        v + crate::mutation::lit_delta(_key)
    }
    #[cfg(not(feature = "mutation"))]
    v
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let geo = cfg.geometry();
        let tm = Timings::resolve_checker(&cfg);
        #[cfg(feature = "mutation")]
        let tm_true = Timings::resolve(&cfg);
        let mem = Memory::new(geo.cols(), geo.dq_bits, cfg.options.uninit);
        let lanes = vec![Lane::default(); cfg.width.dqs_pairs() as usize];
        Device {
            geo,
            tm,
            #[cfg(feature = "mutation")]
            tm_true,
            mr: ModeRegisters::default(),
            lat: Latency {
                rpre: 1,
                wpre: 1,
                ..Latency::default()
            },
            mem,
            banks: vec![Bank::default(); geo.banks() as usize],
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
            ca_relevant_t: [0; NCA],
            ca_relevant_mask: 0,
            ck: None,
            cyc: 0,
            rise_t: None,
            fall_t: None,
            rises: VecDeque::new(),
            stable: 0,
            stable_since: 0,
            ck_x_reported: false,
            cke_prev: false,
            cke_level_since_cycle: 0,
            cke_pin_t: 0,
            cke_high_from: None,
            last_mrs: None,
            mrs_mod_exempt: false,
            mrs_mrd_exempt: false,
            last_act_bg: [None; 4],
            faw: VecDeque::new(),
            last_rd: None,
            last_wr: None,
            last_rd_bg: [None; 4],
            last_wr_bg: [None; 4],
            last_act: None,
            last_pre: None,
            last_ref: None,
            ref_until: 0,
            ref_mode: 1,
            zq: None,
            zqcl_done: false,
            srx: None,
            need_extra_ref: false,
            pdx: None,
            cpded_from: None,
            dll_lock: None,
            refresh: Refresh::default(),
            slots: BTreeMap::new(),
            driving: false,
            writes: Vec::new(),
            lanes,
            bus_busy_until: 0,
            out: PinsOut::default(),
            viol: Vec::new(),
            fatal: None,
            cmd_viol: Vec::new(),
            cur_cmd: None,
            features: Vec::new(),
            temp_c: if cfg.options.hot { 90 } else { 25 },
            temp_peak_c: if cfg.options.hot { 90 } else { 25 },
            dormant: false,
            pending_mrs: None,
            trace: None,
            eye: None,
            cfg,
        }
    }

    // ------------------------------------------------------------------ public accessors

    /// Start recording a debug trace (commands, committed write bursts, read bursts): a diagnosis aid, no effect on behaviour.
    pub fn enable_trace(&mut self) {
        self.trace.get_or_insert_with(Vec::new);
    }

    /// The trace lines recorded since the last call.
    pub fn take_trace(&mut self) -> Vec<String> {
        self.trace.as_mut().map(std::mem::take).unwrap_or_default()
    }

    fn trace_line(&mut self, f: impl FnOnce() -> String) {
        if self.trace.is_some() {
            let l = format!("t={} cyc={} {}", self.t, self.cyc, f());
            if let Some(t) = self.trace.as_mut() {
                t.push(l);
            }
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn timings(&self) -> &Timings {
        #[cfg(feature = "mutation")]
        return &self.tm_true;
        #[cfg(not(feature = "mutation"))]
        &self.tm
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
    /// Backdoor access to the array (DD7).
    pub fn memory_mut(&mut self) -> &mut Memory {
        &mut self.mem
    }
    /// Every violation so far.
    pub fn violations(&self) -> &[Violation] {
        &self.viol
    }
    pub fn take_violations(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    /// First violation in [`CheckMode::Strict`] (the shell stops the simulation).
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    /// Current outputs.
    pub fn outputs(&self) -> PinsOut {
        self.out
    }
    /// Refresh debt in ps: time accrued since initialization minus tREFI credited per REF (§4.26 accounting; at most
    /// 9 x tREFI, at least -8 x tREFI).
    pub fn refresh_debt_ps(&self) -> i64 {
        self.refresh.balance
    }
    /// Index of the latest CK rising edge (1 = first edge).
    pub fn cycle(&self) -> u64 {
        self.cyc
    }
    pub fn add_feature(&mut self, f: Box<dyn Feature>) {
        self.features.push(f);
    }
    /// The registered feature of concrete type `T` (the feature must implement [`Feature::as_any`]).
    pub fn feature<T: 'static>(&self) -> Option<&T> {
        self.features
            .iter()
            .find_map(|f| f.as_any().and_then(|a| a.downcast_ref::<T>()))
    }
    pub fn feature_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.features
            .iter_mut()
            .find_map(|f| f.as_any_mut().and_then(|a| a.downcast_mut::<T>()))
    }
    /// The temperature source (degrees Celsius; `Options::hot` starts it at 90, else 25). The temperature
    /// feature (`features::temperature`) derives the refresh range and the retention checks from it.
    pub fn set_temperature_c(&mut self, celsius: i32) {
        self.temp_c = celsius;
        self.temp_peak_c = self.temp_peak_c.max(celsius);
    }
    pub fn temperature_c(&self) -> i32 {
        self.temp_c
    }
    /// The clock period the timings are currently resolved for (changes with a §4.6 frequency change).
    pub fn tck_ps(&self) -> u32 {
        self.cfg.tck_ps
    }

    pub fn bank_state(&self, bg: u32, ba: u32) -> BankState {
        let b = &self.banks[self.bank_index(bg, ba)];
        let now = self.cyc;
        if b.row.is_some() {
            if b.act
                .is_some_and(|a| now < a + self.tm.core.trcd.nck as u64)
            {
                BankState::Activating
            } else if now < b.rd_busy_until {
                BankState::Reading
            } else if now < b.wr_busy_until {
                BankState::Writing
            } else {
                BankState::Active
            }
        } else if let Some(p) = b.pre {
            if now < p {
                BankState::AutoPrecharge
            } else if now < p + self.tm.core.trp.nck as u64 {
                BankState::Precharging
            } else {
                BankState::Idle
            }
        } else {
            BankState::Idle
        }
    }

    pub fn rank_state(&self) -> RankState {
        match self.rank {
            Rank::PowerOn => RankState::PowerOn,
            Rank::Reset { .. } => RankState::Reset,
            Rank::WaitCke { .. } => RankState::ResetReleased,
            Rank::Init => RankState::Initialization,
            Rank::PowerDown { active: true, .. } => RankState::ActivePowerDown,
            Rank::PowerDown { active: false, .. } => RankState::PrechargePowerDown,
            Rank::SelfRefresh { .. } => RankState::SelfRefresh,
            Rank::Active => {
                if self.mr.mpr() {
                    RankState::Mpr
                } else if self.mr.write_leveling() {
                    RankState::WriteLeveling
                } else if self.cyc < self.ref_until {
                    RankState::Refreshing
                } else if self.zq.is_some_and(|(u, _)| self.cyc < u) {
                    RankState::ZqCalibration
                } else if (0..self.geo.bank_groups)
                    .flat_map(|g| (0..4).map(move |b| (g, b)))
                    .all(|(g, b)| self.bank_state(g, b) == BankState::Idle)
                {
                    RankState::Idle
                } else {
                    RankState::BanksActive
                }
            }
        }
    }

    // ------------------------------------------------------------------ reporting

    fn report(&mut self, rule: Rule, bank: Option<(u32, u32)>, detail: String) {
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
            CheckMode::Report => {}
            CheckMode::Strict => {
                if self.fatal.is_none() {
                    self.fatal = Some(v.clone());
                }
            }
            CheckMode::Panic => panic!("{v}"),
        }
        self.viol.push(v);
    }

    /// `now - from >= need` clocks, else report.
    fn need(
        &mut self,
        rule: Rule,
        from: Option<u64>,
        need: i64,
        bank: Option<(u32, u32)>,
        what: &str,
    ) -> bool {
        let Some(from) = from else { return true };
        #[cfg(feature = "mutation")]
        let need = need + crate::mutation::rule_delta(rule.name());
        let have = self.cyc as i64 - from as i64;
        if have < need {
            self.report(rule, bank, format!("{what}: {have} nCK < {need} nCK"));
            false
        } else {
            true
        }
    }

    fn run_features<R>(&mut self, mut f: impl FnMut(&mut dyn Feature, &mut Ctx) -> R) -> Vec<R> {
        if self.features.is_empty() {
            return Vec::new();
        }
        let mut feats = std::mem::take(&mut self.features);
        let mut reports = Vec::new();
        let mut req = Requests::default();
        let mut requests = Vec::new();
        let mut out = Vec::with_capacity(feats.len());
        for ft in feats.iter_mut() {
            let mut ctx = Ctx {
                t_ps: self.t,
                cycle: self.cyc,
                cfg: &self.cfg,
                timings: &self.tm,
                latency: &self.lat,
                mr: &self.mr,
                pins: &self.pins,
                mem: &mut self.mem,
                temp_c: self.temp_c,
                temp_peak_c: self.temp_peak_c,
                reports: &mut reports,
                req: &mut req,
                requests: &mut requests,
            };
            out.push(f(ft.as_mut(), &mut ctx));
        }
        self.features = feats;
        for (rule, cmd, bank, d) in reports {
            let saved = self.cur_cmd;
            self.cur_cmd = cmd.or(saved);
            self.report(rule, bank, d);
            self.cur_cmd = saved;
        }
        self.apply_requests(req);
        for r in requests {
            self.apply_request(r);
        }
        out
    }

    /// Apply what features asked for (`feature::Requests`).
    fn apply_requests(&mut self, req: Requests) {
        let mut changed = !req.mr.is_empty();
        for (m, op) in req.mr {
            if m < 7 {
                self.mr.op[m] = op;
            }
        }
        if let Some(d) = req.dormant {
            self.dormant = d;
        }
        let mut resolve = false;
        if let Some((ps, stable)) = req.tck {
            self.cfg.tck_ps = ps;
            self.stable = stable;
            self.stable_since = self.t.saturating_sub(stable * ps as u64);
            resolve = true;
        }
        if let Some(h) = req.hot
            && h != self.cfg.options.hot
        {
            self.cfg.options.hot = h;
            resolve = true;
        }
        if resolve {
            self.tm = Timings::resolve_checker(&self.cfg);
            #[cfg(feature = "mutation")]
            {
                self.tm_true = Timings::resolve(&self.cfg);
            }
            changed = true;
        }
        if changed {
            self.recompute_latency();
        }
    }

    fn apply_request(&mut self, r: Request) {
        match r {
            Request::PrechargeAll => {
                let trp = self.tm.core.trp.nck as u64;
                let done = self.cyc.saturating_sub(trp);
                for b in &mut self.banks {
                    b.row = None;
                    b.pre = Some(done);
                    b.pre_from_wra = false;
                    b.poisoned = false;
                    b.last_rd = None;
                    b.last_wr_end = None;
                }
                self.last_pre = Some(done);
            }
            Request::MrBits { mr, mask, val } => {
                let m = &mut self.mr.op[mr as usize];
                *m = (*m & !mask) | (val & mask);
            }
            Request::CommitMrs => {
                if let Some((mr, op, _bg1, cyc)) = self.pending_mrs.take() {
                    self.mrs_apply(mr, op, cyc);
                }
            }
            Request::DiscardMrs => {
                self.pending_mrs = None;
            }
        }
    }

    // ------------------------------------------------------------------ helpers

    fn tck(&self) -> i64 {
        self.cfg.tck_ps as i64
    }
    fn bank_index(&self, bg: u32, ba: u32) -> usize {
        ((bg & (self.geo.bank_groups - 1)) * 4 + (ba & 3)) as usize
    }
    fn bg_mask(&self) -> u32 {
        self.geo.bank_groups - 1
    }
    fn row_mask(&self) -> u32 {
        (1 << self.geo.row_bits) - 1
    }
    fn a_mask(&self) -> u32 {
        if self.cfg.width == Width::X4 {
            0x3ffff
        } else {
            0x1ffff
        }
    }
    fn lane_dq_mask(&self, lane: usize) -> u32 {
        match (self.cfg.width, lane) {
            (Width::X4, _) => 0xf,
            (Width::X8, _) => 0xff,
            (Width::X16, 0) => 0xff,
            _ => 0xff00,
        }
    }
    fn lane_dm_mask(&self, lane: usize) -> u32 {
        match self.cfg.width {
            Width::X4 => 0,
            Width::X8 => 1,
            Width::X16 => 1 << lane,
        }
    }
    fn dq_mask(&self) -> u32 {
        (1u32 << self.geo.dq_bits) - 1
    }
    /// The time of CK rising edge `cycle` (actual when it happened, else predicted at the configured tCK).
    fn ck_time(&self, cycle: u64) -> i64 {
        if cycle <= self.cyc
            && let Some(&(_, t)) = self.rises.iter().rev().find(|(c, _)| *c == cycle)
        {
            return t as i64;
        }
        let base = self.rise_t.unwrap_or(self.t) as i64;
        base + (cycle as i64 - self.cyc as i64) * self.tck()
    }
    /// Exact check `ps >= micro/1e6 * tCK` (or `<=` for a max).
    fn frac_ge(&self, ps: i64, micro: i64) -> bool {
        ps * 1_000_000 >= micro * self.tck()
    }
    fn frac_le(&self, ps: i64, micro: i64) -> bool {
        ps * 1_000_000 <= micro * self.tck()
    }
    fn all_banks_idle_check(&mut self, what: &str) {
        let trp = self.tm.core.trp.nck;
        for i in 0..self.banks.len() {
            let (bg, ba) = ((i / 4) as u32, (i % 4) as u32);
            let b = self.banks[i].clone();
            if b.row.is_some() {
                self.report(
                    Rule::state,
                    Some((bg, ba)),
                    format!("{what} requires all banks precharged; bank open"),
                );
            } else if let Some(p) = b.pre {
                let rule = if b.pre_from_wra {
                    Rule::tDAL
                } else {
                    Rule::tRP
                };
                if self.cyc < p {
                    self.report(
                        Rule::state,
                        Some((bg, ba)),
                        format!("{what} while an auto precharge is pending"),
                    );
                } else {
                    self.need(
                        rule,
                        Some(p),
                        trp,
                        Some((bg, ba)),
                        &format!("precharge to {what}"),
                    );
                }
            }
        }
    }

    fn recompute_latency(&mut self) {
        let cl = self.mr.cl().unwrap_or(0) as i64;
        let tdbi = if self.mr.read_dbi()
            && self.cfg.width != Width::X4
            && self.cfg.options.read_dbi_cl == crate::config::ReadDbiCl::DeviceAddsTdbi
        {
            speedbin::tdbi(&self.cfg, cl as u32).unwrap_or(0) as i64
        } else {
            0
        };
        let (wr, rtp) = self.mr.wr_rtp().unwrap_or((0, 0));
        // DLL-off mode (MR1 A0 = 0 once written): tDQSCK starts (AL + CL - 1) cycles after the read command, so the
        // read latency is AL + CL - 1 (§4.5 Fig 14). AL = CL-1 still derives from the programmed CL.
        let cl = if self.mr.written[1] && !self.mr.dll_enable() && cl > 0 {
            cl - 1
        } else {
            cl
        };
        self.lat = Latency {
            cl,
            cwl: self.mr.cwl().unwrap_or(0) as i64,
            al: self.mr.al_nck().unwrap_or(0) as i64,
            pl: self.mr.pl().unwrap_or(0) as i64,
            tdbi,
            wr: wr as i64,
            rtp: rtp as i64,
            rpre: self.mr.read_preamble() as i64,
            wpre: self.mr.write_preamble() as i64,
        };
    }

    // ------------------------------------------------------------------ eval

    /// Evaluate at time `t_ps` with the current input pins (DD2): call on every input change. Idempotent for
    /// repeated calls with the same time and pins. Returns the outputs (they change only at CK crossings).
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        if self.started && t_ps < self.t {
            panic!("ddr4: time went backwards ({} -> {t_ps})", self.t);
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
        // RESET_n (asynchronous).
        match p.reset_n.level() {
            None => {
                if !matches!(self.rank, Rank::PowerOn) && self.pins.reset_n.level().is_some() {
                    self.report(Rule::x_clock, None, "RESET_n is X/Z".into());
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
        if !self.features.is_empty() && prev_pins != *p {
            self.run_features(|f, ctx| f.on_input(ctx, &prev_pins));
        }
        match (p.ck_t.level(), p.ck_c.level()) {
            (Some(a), Some(b)) if a != b => {
                self.ck = Some(a);
                self.ck_x_reported = false;
            }
            (Some(_), Some(_)) => {}
            _ => {
                if !self.ck_x_reported
                    && self.cke_prev
                    && !self.dormant
                    && matches!(self.rank, Rank::Active | Rank::Init)
                {
                    self.ck_x_reported = true;
                    self.report(
                        Rule::x_clock,
                        None,
                        "CK_t/CK_c X/Z while CKE is high".into(),
                    );
                }
            }
        }
        if matches!(self.rank, Rank::Reset { .. } | Rank::PowerOn) {
            if (old_ck, self.ck) == (Some(false), Some(true)) {
                // Count edges and clock stability while in reset (§3.3.1 step 3 needs a stable clock before CKE).
                self.clock_edge_only();
                if matches!(self.rank, Rank::PowerOn)
                    && p.cke.level() == Some(true)
                    && !self.dormant
                {
                    self.report(
                        Rule::init_no_reset,
                        None,
                        "CKE high before any RESET_n assertion".into(),
                    );
                }
            }
            self.out = PinsOut::default();
            self.pin_event(&prev_pins);
            return self.out;
        }
        match (old_ck, self.ck) {
            (Some(false), Some(true)) => self.ck_rise(),
            (Some(true), Some(false)) => self.ck_fall(),
            _ => {}
        }
        self.track_dqs(p);
        self.pin_event(&prev_pins);
        self.out
    }

    /// Feature hook for an input pin change at any time (not only at clock or strobe crossings).
    fn pin_event(&mut self, prev: &PinsIn) {
        if self.features.is_empty() || *prev == self.pins {
            return;
        }
        let prev = *prev;
        let redrive = self.run_features(|f, ctx| f.on_pins(ctx, &prev));
        if redrive.contains(&true) {
            self.drive_features();
        }
    }

    fn enter_reset(&mut self, t: u64) {
        self.run_features(|f, _| f.on_reset());
        if self.resets > 0 {
            self.mem.destroy();
        }
        self.rank = Rank::Reset { since_t: t };
        self.mr = ModeRegisters::default();
        self.dormant = false;
        self.recompute_latency();
        for b in &mut self.banks {
            *b = Bank::default();
        }
        self.slots.clear();
        self.writes.clear();
        self.driving = false;
        self.out = PinsOut::default();
        self.zqcl_done = false;
        self.dll_lock = None;
        self.refresh = Refresh::default();
        self.srx = None;
        self.pdx = None;
        self.zq = None;
        self.ref_until = 0;
        self.last_mrs = None;
        self.last_rd = None;
        self.last_wr = None;
        self.last_act = None;
        self.last_pre = None;
        self.last_ref = None;
        self.faw.clear();
        self.last_act_bg = [None; 4];
        self.last_rd_bg = [None; 4];
        self.last_wr_bg = [None; 4];
        self.need_extra_ref = false;
        self.init = InitTrack {
            order_pos: -1,
            ..InitTrack::default()
        };
    }

    fn release_reset(&mut self, t: u64, since_t: u64, p: &PinsIn) {
        let first = self.resets == 0;
        let need = if first {
            lit(
                "init.reset_power_up",
                self.cfg.options.reset_power_up_ps as i64,
            ) as u64
        } else {
            lit("init.reset_pulse", self.cfg.options.reset_pulse_ps as i64) as u64
        };
        if t - since_t < need {
            self.report(
                Rule::init_reset_pulse,
                None,
                format!("RESET_n low {} ps < {need} ps", t - since_t),
            );
        }
        let cke_low_for = if p.cke.level() == Some(false) && self.pins.cke.level() == Some(false) {
            t - self.cke_pin_t
        } else {
            0
        };
        if (cke_low_for as i64)
            < lit(
                "init.cke_low_before_reset",
                self.cfg.options.cke_low_before_reset_ps as i64,
            )
        {
            self.report(
                Rule::init_cke_before_reset,
                None,
                format!(
                    "CKE low {cke_low_for} ps before RESET_n high (< {} ps)",
                    self.cfg.options.cke_low_before_reset_ps
                ),
            );
        }
        self.resets += 1;
        self.rank = Rank::WaitCke { release_t: t };
        self.stable = 0;
        self.cke_prev = false;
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
        let tih = self.tm.hot.tih().ps as u64;
        let tipw = self.tm.hot.tipw().ps as u64;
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
            let was_sampled_between = self.ca_relevant_t[bit as usize] > last;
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

    fn track_dq(&mut self, t: u64, p: &PinsIn) {
        if self.out.dq_oe != 0 {
            return;
        }
        if self.eye.is_some() {
            self.eye_transitions(t, p);
            return;
        }
        for l in 0..self.lanes.len() {
            let ch = p.dq.diff(&self.pins.dq, self.lane_dq_mask(l))
                | p.dm_n.diff(&self.pins.dm_n, self.lane_dm_mask(l));
            if ch == 0 {
                continue;
            }
            self.lanes[l].last_dq_change = Some(t);
            if self.lanes[l].last_edge_t == Some(t)
                && let Some((id, i)) = self.lanes[l].last_capture
                && let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id)
                && let Some(Some(b)) = w.beats[l].get_mut(i)
            {
                b.setup_hold = true;
                let detail = format!("DQ/DM lane {l} changed at the DQS edge of beat {i} (hold)");
                self.report(Rule::dq_setup_hold, None, detail);
            }
        }
    }

    // ------------------------------------------------------------------ DQ data eye (crate::eye)

    /// Install the DQ data eye (`crate::eye`): the Rx mask of every DQ bit and DM_n at its tDQS2DQ offset, the board's `Vcent_DQ`
    /// and the read skews. Rejects offsets beyond the grade's tDQS2DQ / tDQ2DQ and read skews beyond tDQSQ(max) / tQH(min).
    pub fn set_eye(&mut self, eye: EyeCfg) -> Result<(), String> {
        let tck = self.eye_grade_tck();
        let fs = |micro: i64| micro as i128 * tck as i128 / 1000;
        let (d2d_min, d2d) = self.tm.frac("tDQS2DQ");
        let (_, dq2dq) = self.tm.frac("tDQ2DQ");
        let (_, dqsq) = self.tm.frac("tDQSQ");
        let (qh, _) = self.tm.frac("tQH");
        let nb = self.geo.dq_bits as usize;
        for (b, o) in eye.rx_offset_ps.iter().enumerate() {
            if b >= nb && b < 16 {
                continue;
            }
            if let Some(m) = d2d
                && *o as i128 * 1000 > fs(m)
            {
                return Err(format!("tDQS2DQ of bit {b}: {o} ps beyond +{} fs (JESD79-4C Table 171)", fs(m)));
            }
            if let Some(m) = d2d_min
                && (*o as i128 * 1000) < fs(m)
            {
                return Err(format!("tDQS2DQ of bit {b}: {o} ps beyond {} fs (JESD79-4C Table 171)", fs(m)));
            }
        }
        if let Some(m) = dq2dq {
            let (lo, hi) = eye.rx_offset_ps[..nb].iter().fold((i32::MAX, i32::MIN), |a, o| (a.0.min(*o), a.1.max(*o)));
            if nb > 0 && (hi - lo) as i128 * 1000 > fs(m) {
                return Err(format!("tDQ2DQ: offsets span {} ps > {} fs (JESD79-4C Table 171)", hi - lo, fs(m)));
            }
        }
        for b in 0..nb {
            if let Some(m) = dqsq
                && eye.rd_late_ps[b] as i128 * 1000 > fs(m)
            {
                return Err(format!("tDQSQ of bit {b}: {} ps > {} fs (JESD79-4C Table 169/170)", eye.rd_late_ps[b], fs(m)));
            }
            if eye.rd_hold_ps[b] != 0
                && let Some(m) = qh
                && (eye.rd_hold_ps[b] as i128 * 1000) < fs(m)
            {
                return Err(format!("tQH of bit {b}: {} ps < {} fs (JESD79-4C Table 169/170)", eye.rd_hold_ps[b], fs(m)));
            }
        }
        if eye.vcent_pct_x100 > 10000 {
            return Err("vcent_pct_x100 above 100 %".into());
        }
        self.eye = Some(EyeState::new(eye));
        Ok(())
    }

    /// The installed eye configuration.
    pub fn eye(&self) -> Option<&EyeCfg> {
        self.eye.as_ref().map(|e| &e.cfg)
    }

    /// tCK(avg)min of the AC column: Table 171's UI is half of it.
    fn eye_grade_tck(&self) -> i64 {
        self.cfg.ac_column().tck_range_ps().0
    }

    /// The effective VrefDQ (percent x 100 of VDDQ) the receiver uses now.
    pub fn effective_vref_pct_x100(&self) -> u32 {
        let (r2, code) = match self.feature::<crate::features::FeatureSet>() {
            Some(f) => f.vref.effective_or_mr(&self.mr),
            None => (self.mr.vref_range2(), self.mr.vref_value() as u8),
        };
        crate::features::vrefdq::vref_percent_x100(r2, code as u32)
    }

    /// The resolved Rx mask now. `pristine` ignores a mutated limit (tests derive their boundaries from it).
    pub fn rx(&self, pristine: bool) -> Option<Rx> {
        let e = &self.eye.as_ref()?.cfg;
        #[cfg(feature = "mutation")]
        let tm = if pristine { &self.tm_true } else { &self.tm };
        #[cfg(not(feature = "mutation"))]
        let tm = &self.tm;
        let g = self.cfg.ac_column().index();
        let l = |k: &str, v: i64| if pristine { v } else { lit(k, v) };
        let vdivw = l("eye_vdivw_mv", crate::eye::VDIVW_MV[g] as i64);
        let slew = if e.slew_mv_per_ns == 0 {
            l("eye_slew", crate::eye::SLEW_MIN_MV_NS[g] as i64)
        } else {
            e.slew_mv_per_ns as i64
        };
        let vref = self.effective_vref_pct_x100() as i64;
        let tdivw = tm.hot.f_tdivw().1.unwrap_or(0);
        let tdipw = tm.hot.f_tdipw().0.unwrap_or(0);
        Some(Rx::new(tdivw, tdipw, self.eye_grade_tck(), vdivw, slew, vref, e.vcent_pct_x100 as i64, e.vddq_mv as i64))
    }

    fn eye_bit_name(b: usize) -> String {
        if b < 16 { format!("DQ{b}") } else { format!("DM_n{}", b - 16) }
    }

    /// The DQ bit mask of lane `l` and its DM_n (eye index, pin bit).
    fn eye_lane_bits(&self, l: usize) -> (u32, Option<(usize, u32)>) {
        let dmm = self.lane_dm_mask(l);
        let pos = dmm.trailing_zeros();
        (self.lane_dq_mask(l), (dmm != 0).then_some((dm_index(pos as usize), pos)))
    }

    /// DQ / DM_n transitions seen at `t` (the pins before are `self.pins`): the TdIPW pulse width, the Rx mask against the
    /// beats captured earlier, and the record the next DQS edge looks at.
    fn eye_transitions(&mut self, t: u64, p: &PinsIn) {
        let Some(rx) = self.rx(false) else { return };
        for l in 0..self.lanes.len() {
            let (dqm, dm) = self.eye_lane_bits(l);
            // (eye bit, new level, was unknown): a bit going unknown (driver off) is no transition of the data
            let mut tr: Vec<(usize, bool, bool)> = Vec::new();
            for b in 0..16usize {
                if (dqm >> b) & 1 == 1
                    && let Some(n) = p.dq.get(b as u32)
                {
                    match self.pins.dq.get(b as u32) {
                        Some(o) if o != n => tr.push((b, n, false)),
                        None => tr.push((b, n, true)),
                        _ => {}
                    }
                }
            }
            if let Some((ix, pos)) = dm
                && let Some(n) = p.dm_n.get(pos)
            {
                match self.pins.dm_n.get(pos) {
                    Some(o) if o != n => tr.push((ix, n, false)),
                    None => tr.push((ix, n, true)),
                    _ => {}
                }
            }
            for (b, rising, from_x) in tr {
                self.lanes[l].last_dq_change = Some(t);
                let prev = self.eye.as_ref().and_then(|e| e.last[b]);
                let off_fs = self.eye.as_ref().map_or(0, |e| e.cfg.rx_offset_ps[b] as i64 * 1000);
                let mut pulse_bad = false;
                if let Some(pv) = prev
                    && !from_x
                    && pv.rising != rising
                    && ((t - pv.t) as i64) * 1000 < rx.min_pulse_fs
                {
                    pulse_bad = true;
                    self.report(
                        Rule::TdIPW,
                        None,
                        format!(
                            "{} pulse {} ps < TdIPW {} fs (lane {l})",
                            Self::eye_bit_name(b),
                            t - pv.t,
                            rx.min_pulse_fs
                        ),
                    );
                }
                // the beats captured before: this transition may lie in their mask (hold side), or before it (new value)
                let edges: Vec<(u64, usize, u64)> = self.lanes[l].edges.iter().copied().collect();
                for (id, i, te) in edges {
                    let k = (t as i64 - te as i64) * 1000;
                    let place = rx.place(k, off_fs, rising);
                    let in_pulse = pulse_bad
                        && prev.is_some_and(|pv| {
                            let s = te as i64 * 1000 + off_fs;
                            pv.t as i64 * 1000 <= s && s <= t as i64 * 1000
                        });
                    let mut newly = false;
                    if let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id)
                        && let Some(Some(beat)) = w.beats[l].get_mut(i)
                    {
                        if place == 0 || in_pulse {
                            if b < 16 {
                                newly = (beat.x_dq >> b) & 1 == 0;
                                beat.x_dq |= 1 << b;
                            } else {
                                newly = !beat.x_dm;
                                beat.x_dm = true;
                            }
                        } else if place < 0 && k > 0 && b < 16 {
                            // the receiver latched after the transition: the new value
                            beat.dq.val = (beat.dq.val & !(1 << b)) | ((rising as u32) << b);
                            beat.dq.unk &= !(1 << b);
                        }
                    }
                    if newly && place == 0 {
                        let (lo, hi) = rx.bad_k_fs(off_fs, rising);
                        self.report(
                            Rule::TdIVW,
                            None,
                            format!(
                                "{} transition ({}) {} ps after the DQS edge of beat {i} (lane {l}) is inside the Rx mask ({lo} fs < k < {hi} fs around DQS + tDQS2DQ {} ps, VrefDQ {} %)",
                                Self::eye_bit_name(b),
                                if rising { "rising" } else { "falling" },
                                t as i64 - te as i64,
                                off_fs / 1000,
                                self.effective_vref_pct_x100() as f64 / 100.0
                            ),
                        );
                    }
                }
                if let Some(e) = self.eye.as_mut() {
                    e.last[b] = Some(Tr { t, rising, from_x });
                }
            }
        }
    }

    /// The beat of lane `l` captured at DQS edge `t`: the bits whose last transition lies inside the mask are unknown, those whose
    /// transition lies entirely after the mask (a negative tDQS2DQ) keep the value before it.
    fn eye_pre_edge(&mut self, l: usize, beat_i: usize, t: u64, beat: &mut Beat) {
        let Some(rx) = self.rx(false) else { return };
        let (dqm, dm) = self.eye_lane_bits(l);
        let mut bits: Vec<(usize, u32)> = (0..16usize).filter(|b| (dqm >> b) & 1 == 1).map(|b| (b, b as u32)).collect();
        if let Some(x) = dm {
            bits.push(x);
        }
        for (b, pos) in bits {
            let Some(tr) = self.eye.as_ref().and_then(|e| e.last[b]) else { continue };
            let off_fs = self.eye.as_ref().map_or(0, |e| e.cfg.rx_offset_ps[b] as i64 * 1000);
            let k = (tr.t as i64 - t as i64) * 1000;
            match rx.place(k, off_fs, tr.rising) {
                0 => {
                    if b < 16 {
                        beat.x_dq |= 1 << b;
                    } else {
                        beat.x_dm = true;
                    }
                    let (lo, hi) = rx.bad_k_fs(off_fs, tr.rising);
                    self.report(
                        Rule::TdIVW,
                        None,
                        format!(
                            "{} transition ({}) {} ps before the DQS edge of beat {beat_i} (lane {l}) is inside the Rx mask ({lo} fs < k < {hi} fs around DQS + tDQS2DQ {} ps, VrefDQ {} %)",
                            Self::eye_bit_name(b),
                            if tr.rising { "rising" } else { "falling" },
                            t as i64 - tr.t as i64,
                            off_fs / 1000,
                            self.effective_vref_pct_x100() as f64 / 100.0
                        ),
                    );
                }
                1 => {
                    // after the mask: the receiver latched the value before the transition (unknown if the driver was off)
                    if tr.from_x {
                        if b < 16 {
                            beat.x_dq |= 1 << b;
                        } else {
                            beat.x_dm = true;
                        }
                    } else if b < 16 {
                        beat.dq.val ^= 1 << b;
                    } else {
                        beat.dm_n.val ^= 1 << pos;
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------ clock edges

    fn jitter(&self) -> (i64, i64) {
        self.tm.hot.jit()
    }

    fn period_good(&self, period: i64) -> bool {
        let (jmin, jmax) = self.jitter();
        period >= self.tck() + jmin && period <= self.tck() + jmax
    }

    fn clock_edge_only(&mut self) {
        let t = self.t;
        self.cyc += 1;
        let prev = self.rise_t.replace(t);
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
        // Dormant (MPSM, CT, the hPPR WR case): the clock may have stopped, but the bank timers counted in clocks
        // (tRAS, tWR, tRC, ...) must see the time that passed: the skipped periods count as cycles.
        if self.dormant
            && let Some(pr) = self.rise_t
            && t - pr > 2 * self.cfg.tck_ps as u64
        {
            self.cyc += (t - pr) / self.cfg.tck_ps as u64 - 1;
        }
        self.cyc += 1;
        let tck = self.tck();
        let prev = self.rise_t;
        self.rise_t = Some(t);
        self.rises.push_back((self.cyc, t));
        if self.rises.len() > 64 {
            self.rises.pop_front();
        }
        // Clock period and stability.
        let (jmin, jmax) = self.jitter();
        let in_sr = matches!(self.rank, Rank::SelfRefresh { .. });
        let mut good = false;
        if let Some(pr) = prev {
            let period = (t - pr) as i64;
            good = self.period_good(period);
            let checked = matches!(
                self.rank,
                Rank::Active | Rank::Init | Rank::PowerDown { .. }
            ) && self.stable > 0
                && !self.dormant;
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
                if let (Some(m), _) = self.tm.hot.f_tcl_abs()
                    && !self.frac_ge(low, m)
                {
                    self.report(Rule::tCL_abs, None, format!("CK low {low} ps < tCL(abs)"));
                }
            }
            if in_sr
                && let Rank::SelfRefresh { entry_cycle, .. } = self.rank
                && (self.cyc as i64 - entry_cycle as i64) <= self.tm.hot.tcksre().nck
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
        // Sample the command/address frame.
        let mut frame = CaFrame::sample(t, self.cyc, &self.pins);
        let cke_prev = self.cke_prev;
        self.setup_check(cke_prev, &frame);
        self.run_features(|f, ctx| f.on_edge(ctx, true));
        let actions = self.run_features(|f, ctx| f.on_frame(ctx, &mut frame));
        let consumed = actions.contains(&FrameAction::Consume);
        // CKE as registered after the features (gear-down samples CKE only on even edges).
        let cke = frame.cke.level();
        if let Some(c) = cke
            && c != self.cke_prev
        {
            self.cke_level_since_cycle = self.cyc;
        }
        match self.rank {
            Rank::WaitCke { release_t } => {
                if cke == Some(true) && !self.dormant {
                    self.cke_first_high(release_t, &frame);
                    self.cke_prev = true;
                }
                return;
            }
            Rank::PowerOn | Rank::Reset { .. } => return,
            _ => {}
        }
        if !consumed {
            let ctx = DecodeCtx {
                cke_prev,
                otf: self.mr.burst_mode() == BurstMode::Otf,
                in_self_refresh: matches!(self.rank, Rank::SelfRefresh { .. }),
            };
            let cmd = command::decode(&frame, ctx);
            self.command(&frame, cmd);
        }
        if let Some(c) = cke {
            self.cke_prev = c;
        }
        self.drive_features();
    }

    fn ck_fall(&mut self) {
        let t = self.t;
        if let Some(r) = self.rise_t
            && matches!(
                self.rank,
                Rank::Active | Rank::Init | Rank::PowerDown { .. }
            )
            && self.stable > 0
            && !self.dormant
        {
            let high = (t - r) as i64;
            if let (Some(m), _) = self.tm.hot.f_tch_abs()
                && !self.frac_ge(high, m)
            {
                self.report(Rule::tCH_abs, None, format!("CK high {high} ps < tCH(abs)"));
            }
        }
        self.fall_t = Some(t);
        if matches!(self.rank, Rank::PowerOn | Rank::Reset { .. }) {
            return;
        }
        self.slot_edge(2 * self.cyc + 1);
        self.run_features(|f, ctx| f.on_edge(ctx, false));
        self.drive_features();
    }

    fn drive_features(&mut self) {
        if self.features.is_empty() {
            return;
        }
        let mut out = self.out;
        self.run_features(|f, ctx| f.drive(ctx, &mut out));
        self.out = out;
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
                mask |= 1 << B_ACT;
                mask |= (self.a_mask() as u64) << B_A0;
                mask |= (self.bg_mask() as u64) << B_BG0;
                mask |= 3 << B_BA0;
                if self.mr.pl().unwrap_or(0) != 0 {
                    mask |= 1 << B_PAR;
                }
            }
        }
        // ODT is sampled (tIS/tIH) whenever RTT_NOM is enabled; with RTT_NOM off the receiver is powered down.
        if self.mr.rtt_nom() != 0 {
            mask |= 1 << B_ODT;
        }
        let t = self.t;
        let tis = self.tm.hot.tis().ps as u64;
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

    fn cke_first_high(&mut self, release_t: u64, f: &CaFrame) {
        let t = self.t;
        let need = lit("init.reset_to_cke", self.cfg.options.reset_to_cke_ps as i64) as u64;
        if t - release_t < need {
            self.report(
                Rule::init_reset_to_cke,
                None,
                format!(
                    "CKE high {} ps after RESET_n high (< {need} ps)",
                    t - release_t
                ),
            );
        }
        let stable_ps = if self.stable > 0 {
            t - self.stable_since
        } else {
            0
        };
        if self.stable < lit("init.clock_cycles", 5) as u64
            || stable_ps < lit("init.clock_ps", 10_000) as u64
        {
            self.report(
                Rule::init_clock,
                None,
                format!("clock stable for {} cycles / {stable_ps} ps before CKE high (need 5 tCK and 10 ns)", self.stable),
            );
        } else if f.cs_n.level() != Some(true) {
            self.report(
                Rule::init_clock,
                None,
                "DES not registered at the CKE-high edge".into(),
            );
        }
        self.rank = Rank::Init;
        self.init.cke_high_cycle = self.cyc;
        self.cke_level_since_cycle = self.cyc;
        self.cke_high_from = Some(self.cyc);
    }

    // ------------------------------------------------------------------ lazily checked durations

    fn check_lazy(&mut self) {
        let now = self.cyc;
        // tRAS(max).
        let tras_max = self.tm.core.tras_max.nck as u64;
        for i in 0..self.banks.len() {
            let b = &self.banks[i];
            if b.row.is_some()
                && !self.dormant
                && !b.tras_max_reported
                && b.act.is_some_and(|a| now > a + tras_max)
            {
                self.banks[i].tras_max_reported = true;
                self.report(
                    Rule::tRAS_max,
                    Some(((i / 4) as u32, (i % 4) as u32)),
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
        } = self.rank
            && !self.dormant
        {
            let max = lit("tPD_max", 9 * self.tm.t("tREFI1").ps) as u64;
            if self.t - entry_t > max {
                self.rank = Rank::PowerDown {
                    entry_t,
                    max_reported: true,
                    entry_cycle,
                    active,
                };
                self.report(
                    Rule::tPD_max,
                    None,
                    format!("power-down for {} ps > 9 x tREFI", self.t - entry_t),
                );
            }
        }
        // Initialization completes.
        if self.rank == Rank::Init
            && let Some(z) = self.init.zqcl
            && now >= z + self.tm.hot.tzqinit().nck as u64
            && self.dll_lock.is_none_or(|d| now >= d)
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
        let accrue = self.refresh.accrue
            && !self.dormant
            && matches!(self.rank, Rank::Active | Rank::PowerDown { .. });
        if accrue {
            self.refresh.balance += (t - self.refresh.last_t) as i64;
        }
        self.refresh.last_t = t;
        let trefi = self.tm.t("tREFI1").ps;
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
        // tCPDED: DES on the edges after CKE goes low.
        if let Some(from) = self.cpded_from {
            if (now as i64 - from as i64) <= self.tm.hot.tcpded().nck
                && matches!(cmd, Command::CkeLow)
            {
                if f.cs_n.level() != Some(true) {
                    self.report(
                        Rule::tCPDED,
                        None,
                        format!("CS_n not high {} nCK after CKE low", now - from),
                    );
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
            Command::Rfu => {
                self.report(
                    Rule::cmd_rfu,
                    None,
                    "reserved encoding RAS_n/CAS_n/WE_n = L,H,H".into(),
                );
                return;
            }
            _ => {}
        }
        let undef = command::undefined_pins(f, &cmd, self.bg_mask(), self.row_mask());
        let x_addr = !undef.is_empty();
        if x_addr {
            self.report(
                Rule::x_cmd,
                cmd.bank(),
                format!("{} X/Z for {}", undef.join(", "), cmd.abbr()),
            );
        }
        if !cmd.is_des() && !matches!(cmd, Command::Nop) {
            let (a, bg, ba) = (f.a, f.bg, f.ba);
            self.trace_line(|| {
                format!(
                    "CMD {} bg={:?} ba={:?} a=val {:#x} unk {:#x} x_addr={}",
                    cmd.abbr(),
                    (bg.val, bg.unk),
                    (ba.val, ba.unk),
                    a.val,
                    a.unk,
                    x_addr
                )
            });
        }
        // NOP is not a command for any spacing rule (tRFC, tMOD, tXS, tXP, init completion, ...): Table 35 defines it as a
        // "No Operation" and Figure 157 etc. draw DES in those windows, but nothing forbids NOP there. Its use outside
        // Gear Down and Max Power Saving exit is reported apart (`nop_use`).
        let is_nop = matches!(cmd, Command::Nop);
        if is_nop && !self.mr.geardown() {
            self.report(
                Rule::nop_use,
                None,
                "NOP outside Gear Down mode / Max Power Saving exit / SRX with NOP (Table 35 note 10: NOP should be used in those cases; use DES)".into(),
            );
        }
        // Rank-level gating.
        match self.rank {
            Rank::Init => {
                if !is_nop && !self.init_command(&cmd) {
                    return;
                }
            }
            Rank::PowerDown { .. } | Rank::SelfRefresh { .. }
                if !matches!(cmd, Command::CkeLow | Command::Pdx | Command::Srx { .. }) =>
            {
                self.report(
                    Rule::cmd_illegal,
                    None,
                    format!("{} while CKE is low", cmd.abbr()),
                );
                return;
            }
            _ => {}
        }
        // PDE is CKE low with DES: it is checked by its own entry rules (tACTPDEN, ..., tXSDLL), not as a command.
        if !cmd.is_des() && !is_nop && cmd != Command::Pde {
            self.common_checks(&cmd);
        }
        let actions = self.run_features(|ft, ctx| ft.on_command(ctx, &cmd));
        if actions.contains(&CommandAction::Handled) {
            return;
        }
        let defer_mrs = actions.contains(&CommandAction::DeferMrs);
        match cmd {
            Command::Des | Command::CkeLow | Command::Nop => {}
            Command::Act { bg, ba, row } => self.cmd_act(bg, ba, row, x_addr),
            Command::Rd {
                bg,
                ba,
                col,
                ap,
                burst,
            } => self.cmd_rd(bg, ba, col, ap, burst, x_addr),
            Command::Wr {
                bg,
                ba,
                col,
                ap,
                burst,
            } => self.cmd_wr(bg, ba, col, ap, burst, x_addr),
            Command::Pre { bg, ba } => self.cmd_pre(Some((bg, ba))),
            Command::Prea => self.cmd_pre(None),
            Command::Ref { bg0 } => self.cmd_ref(bg0),
            Command::Mrs { mr, op, bg1 } => self.cmd_mrs(mr, op, bg1, defer_mrs),
            Command::Zqcl | Command::Zqcs => self.cmd_zq(matches!(cmd, Command::Zqcl)),
            Command::Pde => self.cmd_pde(),
            Command::Sre => self.cmd_sre(),
            Command::Pdx => self.cmd_pdx(),
            Command::Srx { nop } => self.cmd_srx(nop),
            Command::Rfu | Command::Illegal { .. } | Command::Unknown { .. } => {}
        }
    }

    /// Commands during initialization (§3.3.1 steps 5-14). Returns false when the command is not executed.
    fn init_command(&mut self, cmd: &Command) -> bool {
        match *cmd {
            Command::Des => true,
            Command::CkeLow | Command::Pde | Command::Sre => {
                self.report(
                    Rule::init_cke,
                    None,
                    "CKE low before initialization completed".into(),
                );
                false
            }
            Command::Mrs { mr, .. } => {
                let have = self.cyc as i64 - self.init.cke_high_cycle as i64;
                let need = self.tm.hot.txpr().nck;
                if have < need {
                    self.report(
                        Rule::tXPR,
                        None,
                        format!("MRS {have} nCK after CKE high < tXPR {need} nCK"),
                    );
                }
                if self.init.zqcl.is_none()
                    && let Some(pos) = INIT_ORDER.iter().position(|&m| m == mr)
                {
                    let pos = pos as i32;
                    if pos < self.init.order_pos || pos > self.init.order_pos + 1 {
                        let expect = INIT_ORDER[(self.init.order_pos + 1).clamp(0, 6) as usize];
                        self.report(
                            Rule::init_mrs_order,
                            None,
                            format!("MRS to MR{mr}; expected MR{expect} (order MR3,6,5,4,2,1,0)"),
                        );
                    }
                    self.init.order_pos = self.init.order_pos.max(pos);
                }
                true
            }
            Command::Zqcl => {
                if self.init.order_pos < 6 || !self.mr.written.iter().all(|w| *w) {
                    self.report(
                        Rule::init_mrs_order,
                        None,
                        "ZQCL before MR3,6,5,4,2,1,0 were all written".into(),
                    );
                }
                if self.init.zqcl.is_none() {
                    self.init.zqcl = Some(self.cyc);
                }
                true
            }
            _ => {
                let in_zq = self.zq.is_some_and(|(u, _)| self.cyc < u);
                if !in_zq {
                    self.report(
                        Rule::init_incomplete,
                        cmd.bank(),
                        format!("{} before initialization completed", cmd.abbr()),
                    );
                }
                true
            }
        }
    }

    /// Checks shared by every registered command (quiet windows, tMOD, exits).
    fn common_checks(&mut self, cmd: &Command) {
        let now = self.cyc;
        let is_mrs = matches!(cmd, Command::Mrs { .. });
        let is_read = matches!(cmd, Command::Rd { .. });
        let cke_cmd = matches!(cmd, Command::CkeLow | Command::Pdx | Command::Srx { .. });
        if cke_cmd {
            return;
        }
        // tRFC: only DES until tRFC after REF.
        if now < self.ref_until {
            let need = self.tm.trfc(self.ref_mode).nck;
            self.need(
                Rule::tRFC,
                self.last_ref,
                need,
                cmd.bank(),
                "REF to command",
            );
        }
        // ZQ quiet time.
        if let Some((until, rule)) = self.zq
            && now < until
        {
            let left = until - now;
            self.report(
                rule,
                cmd.bank(),
                format!("{} during ZQ calibration ({left} nCK left)", cmd.abbr()),
            );
        }
        // tMOD: MRS to a non-MRS command.
        if !is_mrs && !self.mrs_mod_exempt {
            let need = self.tm.hot.tmod().nck;
            self.need(
                Rule::tMOD,
                self.last_mrs,
                need,
                cmd.bank(),
                "MRS to non-MRS command",
            );
        }
        // Self refresh exit.
        if let Some(s) = self.srx {
            let since = now as i64 - s as i64;
            let txs = self.tm.hot.txs().nck;
            let txsdll = self.tm.hot.txsdll().nck;
            let fast = self.tm.hot.txs_fast().nck;
            let abort = self.tm.hot.txs_abort().nck;
            let fast_ok = match cmd {
                Command::Zqcl | Command::Zqcs => true,
                Command::Mrs { mr, op, .. } => {
                    mrs_fast_allowed(*mr, self.mr.op.get(*mr as usize).copied().unwrap_or(0), *op)
                }
                _ => false,
            };
            // In DLL-off mode no command needs a locked DLL: reads wait tXS like the other commands.
            let dll_off = self.mr.written[1] && !self.mr.dll_enable();
            if is_read && !dll_off {
                if since < txsdll {
                    self.report(
                        Rule::tXSDLL,
                        cmd.bank(),
                        format!("read {since} nCK after SRX < tXSDLL {txsdll} nCK"),
                    );
                }
            } else if fast_ok {
                if since < fast {
                    self.report(
                        Rule::tXS_FAST,
                        cmd.bank(),
                        format!("{} {since} nCK after SRX < tXS_FAST {fast} nCK", cmd.abbr()),
                    );
                }
            } else if self.mr.sr_abort() {
                if since < abort {
                    self.report(
                        Rule::tXS_ABORT,
                        cmd.bank(),
                        format!(
                            "{} {since} nCK after SRX < tXS_ABORT {abort} nCK",
                            cmd.abbr()
                        ),
                    );
                }
            } else if since < txs {
                self.report(
                    Rule::tXS,
                    cmd.bank(),
                    format!("{} {since} nCK after SRX < tXS {txs} nCK", cmd.abbr()),
                );
            }
            if since >= txsdll.max(txs) {
                self.srx = None;
            }
        }
        // Power-down exit.
        if self.pdx.is_some() {
            let need = self.tm.hot.txp().nck;
            if self.need(Rule::tXP, self.pdx, need, cmd.bank(), "PDX to command") {
                self.pdx = None;
            }
        }
    }

    fn cmd_act(&mut self, bg: u32, ba: u32, row: u32, x_addr: bool) {
        let i = self.bank_index(bg, ba);
        let (bg, ba) = ((i / 4) as u32, (i % 4) as u32);
        let bank = Some((bg, ba));
        let b = self.banks[i].clone();
        let core = self.tm.core;
        if b.row.is_some() {
            self.report(Rule::state, bank, "ACT to a bank with an open row".into());
        } else if let Some(p) = b.pre {
            if self.cyc < p {
                self.report(
                    Rule::state,
                    bank,
                    "ACT while the auto precharge is pending".into(),
                );
            } else {
                let rule = if b.pre_from_wra {
                    Rule::tDAL
                } else {
                    Rule::tRP
                };
                self.need(rule, Some(p), core.trp.nck, bank, "precharge to ACT");
            }
        }
        self.need(
            Rule::tRC,
            b.act,
            core.trc.nck,
            bank,
            "ACT to ACT (same bank)",
        );
        // tRRD_S (other bank group) / tRRD_L (same bank group).
        let trrd_s = self.tm.hot.trrd_s().nck;
        let trrd_l = self.tm.hot.trrd_l().nck;
        let other = (0..self.geo.bank_groups)
            .filter(|&g| g != bg)
            .filter_map(|g| self.last_act_bg[g as usize])
            .max();
        self.need(
            Rule::tRRD_S,
            other,
            trrd_s,
            bank,
            "ACT to ACT (different bank group)",
        );
        let same = self.last_act_bg[bg as usize];
        self.need(
            Rule::tRRD_L,
            same,
            trrd_l,
            bank,
            "ACT to ACT (same bank group)",
        );
        if self.faw.len() >= 4 {
            let oldest = self.faw[self.faw.len() - 4];
            let need = self.tm.hot.tfaw().nck;
            self.need(
                Rule::tFAW,
                Some(oldest),
                need,
                bank,
                "fifth ACT within tFAW",
            );
        }
        let poisoned = x_addr || !self.cmd_viol.is_empty();
        let now = self.cyc;
        self.faw.push_back(now);
        if self.faw.len() > 4 {
            self.faw.pop_front();
        }
        self.last_act_bg[bg as usize] = Some(now);
        self.last_act = Some(now);
        let b = &mut self.banks[i];
        b.row = Some(row & ((1 << self.geo.row_bits) - 1));
        b.act = Some(now);
        b.pre = None;
        b.pre_from_wra = false;
        b.poisoned = poisoned;
        b.tras_max_reported = false;
    }

    fn rw_bank_checks(&mut self, i: usize, write: bool) -> bool {
        let (bg, ba) = ((i / 4) as u32, (i % 4) as u32);
        let b = self.banks[i].clone();
        let what = if write { "WR" } else { "RD" };
        if b.row.is_none() {
            self.report(
                Rule::state,
                Some((bg, ba)),
                format!("{what} to a bank without an open row"),
            );
            return false;
        }
        // tRCD: the internal command (command + AL) no earlier than tRCD after ACT.
        if let Some(a) = b.act {
            let have = self.cyc as i64 + self.lat.al - a as i64;
            let need = self.tm.core.trcd.nck;
            if have < need {
                self.report(
                    Rule::tRCD,
                    Some((bg, ba)),
                    format!("ACT to {what} + AL: {have} nCK < {need} nCK"),
                );
            }
        }
        true
    }

    fn cas_checks(&mut self, bg: u32, ba: u32, write: bool) {
        let bank = Some((bg, ba));
        let now = self.cyc;
        let tccd_s = self.tm.hot.tccd_s().nck;
        let tccd_l = self.tm.hot.tccd_l().nck;
        let (same_last, other_last) = {
            let arr = if write {
                &self.last_wr_bg
            } else {
                &self.last_rd_bg
            };
            let same = arr[bg as usize];
            let other = (0..self.geo.bank_groups)
                .filter(|&g| g != bg)
                .filter_map(|g| arr[g as usize])
                .max();
            (same, other)
        };
        let what = if write { "WR to WR" } else { "RD to RD" };
        self.need(
            Rule::tCCD_L,
            same_last,
            tccd_l,
            bank,
            &format!("{what} (same bank group)"),
        );
        self.need(
            Rule::tCCD_S,
            other_last,
            tccd_s,
            bank,
            &format!("{what} (different bank group)"),
        );
        // 2 tCK preamble: tCCD = 5 not allowed.
        let pre2 = if write {
            self.lat.wpre == 2
        } else {
            self.lat.rpre == 2
        };
        let last = same_last.max(other_last);
        if pre2
            && let Some(l) = last
            && (now - l) as i64 == lit("tCCD_pre2", 5)
        {
            self.report(
                Rule::tCCD_pre2,
                bank,
                format!("{what} at tCCD = 5 with a 2 tCK preamble"),
            );
        }
        if write {
            // tRTW (Table 85 / Figs 98-103): RL + RBL/2 - WL + 1 + tWPRE.
            if let Some(r) = self.last_rd {
                let need = self.lat.rl() + r.rbl / 2 - self.lat.wl() + 1 + self.lat.wpre;
                self.need(Rule::tRTW, Some(r.cycle), need, bank, "RD to WR");
            }
        } else if let Some(w) = self.last_wr {
            // tWTR (Table 85): CWL + WBL/2 + tWTR_S/L (+1 with a 2 tCK write preamble, §4.20.1).
            let extra = if self.lat.wpre == 2 { 1 } else { 0 };
            let (rule, twtr) = if w.bg == bg {
                (Rule::tWTR_L, self.tm.hot.twtr_l().nck)
            } else {
                (Rule::tWTR_S, self.tm.hot.twtr_s().nck)
            };
            let need = self.lat.cwl + w.half + twtr + extra;
            self.need(rule, Some(w.cycle), need, bank, "WR to RD");
        }
    }

    fn dll_check(&mut self, bank: Option<(u32, u32)>) {
        if !self.mr.dll_enable() || self.srx.is_some() {
            return;
        }
        match self.dll_lock {
            None => self.report(
                Rule::tDLLK,
                bank,
                "read with the DLL never reset (MR0 A8) since RESET".into(),
            ),
            Some(l) if self.cyc < l => self.report(
                Rule::tDLLK,
                bank,
                format!("read {} nCK before DLL lock (tDLLK)", l - self.cyc),
            ),
            _ => {}
        }
    }

    fn burst_is_bc4(&self, burst: BurstSel) -> bool {
        match burst {
            BurstSel::Otf4 => true,
            BurstSel::Otf8 => false,
            BurstSel::Fixed => self.mr.burst_mode() == BurstMode::Bc4Fixed,
        }
    }

    fn cmd_rd(&mut self, bg: u32, ba: u32, col: u32, ap: bool, burst: BurstSel, x_addr: bool) {
        let i = self.bank_index(bg, ba);
        let (bg, ba) = ((i / 4) as u32, (i % 4) as u32);
        // MPR mode (§4.10): a read needs no open row (BA selects the MPR location); RDA acts as RD.
        let mpr = self.mr.mpr();
        let open = mpr || self.rw_bank_checks(i, false);
        let ap = ap && !mpr;
        self.cas_checks(bg, ba, false);
        self.dll_check(Some((bg, ba)));
        let bc4 = self.burst_is_bc4(burst);
        let nbeats: u32 = if bc4 { 4 } else { 8 };
        let now = self.cyc;
        let rl = self.lat.rl();
        let bad = x_addr || !self.cmd_viol.is_empty() || self.banks[i].poisoned || !open;
        let row = self.banks[i].row.unwrap_or(0);
        let order = read_order(col & 7, self.mr.interleave(), bc4);
        let base = col & 0x3f8;
        let mask = self.dq_mask();
        let mut dq = Vec::with_capacity(nbeats as usize);
        for off in order.iter().take(nbeats as usize) {
            let off = off.expect("read beats within the burst");
            let d = if bad {
                Bits::x(16).masked(mask)
            } else {
                self.mem.read(Addr {
                    bg,
                    ba,
                    row,
                    col: base | off,
                })
            };
            dq.push(d.masked(mask));
        }
        let drive_dbi = self.mr.read_dbi() && self.cfg.width != Width::X4;
        let mut dbi_n = vec![Bits::known(0); nbeats as usize];
        if drive_dbi {
            for (k, d) in dq.iter_mut().enumerate() {
                let (nd, nb) = read_dbi_encode(*d, self.cfg.width);
                *d = nd;
                dbi_n[k] = nb;
            }
        }
        if self.trace.is_some() {
            let d: Vec<String> = dq
                .iter()
                .map(|b| format!("{:04x}/{:04x}", b.val & 0xffff, b.unk & 0xffff))
                .collect();
            let why = (x_addr, self.cmd_viol.len(), self.banks[i].poisoned, open);
            self.trace_line(|| {
                format!(
                    "READ bg={bg} ba={ba} row={row} col={col} bad={bad} (x_addr,cmd_viol,bank_poisoned,open)={why:?} beats(val/unk)={}",
                    d.join(" ")
                )
            });
        }
        let mut rb = ReadBurst {
            cmd_cycle: now,
            bg,
            ba,
            row,
            col,
            start_half: 2 * (now + rl as u64),
            dq,
            dbi_n,
            drive_dbi,
            preamble: self.lat.rpre as u32,
        };
        self.run_features(|f, ctx| f.on_read_burst(ctx, &mut rb));
        self.schedule_read(&rb);
        self.banks[i].last_read_h = Some((rb.start_half, rb.dq.len() as u32));
        self.banks[i].rd_busy_until = now + rl as u64 + (rb.dq.len() as u64).div_ceil(2);
        self.bus_busy_until = self
            .bus_busy_until
            .max(now + rl as u64 + nbeats as u64 / 2 + 1);
        self.last_rd = Some(RdRec {
            cycle: now,
            rbl: nbeats as i64,
        });
        self.last_rd_bg[bg as usize] = Some(now);
        self.banks[i].last_rd = Some(now);
        if ap && open {
            let core = self.tm.core;
            let act = self.banks[i].act.unwrap_or(now);
            let begin =
                (now as i64 + self.lat.al + self.lat.rtp).max(act as i64 + core.tras.nck) as u64;
            let b = &mut self.banks[i];
            b.row = None;
            b.pre = Some(begin);
            b.pre_from_wra = false;
            b.poisoned = false;
        }
    }

    fn schedule_read(&mut self, rb: &ReadBurst) {
        let h0 = rb.start_half;
        let pre_halves: u64 = if rb.preamble == 2 { 4 } else { 2 };
        for k in 1..=pre_halves {
            let h = h0 - k;
            let high = k != 1;
            match self.slots.get(&h) {
                Some(Slot::Data { .. }) => {}
                _ => {
                    self.slots.insert(h, Slot::Pre { high });
                }
            }
        }
        for (k, d) in rb.dq.iter().enumerate() {
            let dbi = rb.dbi_n.get(k).copied().unwrap_or(Bits::known(0));
            self.slots.insert(
                h0 + k as u64,
                Slot::Data {
                    dq: *d,
                    dbi,
                    drive_dbi: rb.drive_dbi,
                },
            );
        }
    }

    /// Drive the outputs for half-cycle `h` (2 x cycle at a rising crossing, +1 at the falling one).
    fn slot_edge(&mut self, h: u64) {
        while let Some((&k, _)) = self.slots.first_key_value() {
            if k < h {
                self.slots.remove(&k);
            } else {
                break;
            }
        }
        let pairs = (1u32 << self.cfg.width.dqs_pairs()) - 1;
        let dm_all = (1u32 << self.cfg.width.dm_bits()) - 1;
        match self.slots.remove(&h) {
            Some(Slot::Data { dq, dbi, drive_dbi }) => {
                let high = h.is_multiple_of(2);
                self.out.dq = dq;
                self.out.dq_oe = self.dq_mask();
                self.out.dqs_t = Bits::known(if high { pairs } else { 0 });
                self.out.dqs_c = Bits::known(if high { 0 } else { pairs });
                self.out.dqs_oe = pairs;
                self.out.dm_n = if drive_dbi { dbi } else { Bits::default() };
                self.out.dm_oe = if drive_dbi { dm_all } else { 0 };
                self.driving = true;
            }
            Some(Slot::Pre { high }) => {
                self.out.dq_oe = 0;
                self.out.dm_oe = 0;
                self.out.dqs_t = Bits::known(if high { pairs } else { 0 });
                self.out.dqs_c = Bits::known(if high { 0 } else { pairs });
                self.out.dqs_oe = pairs;
                self.driving = true;
            }
            None => {
                if self.driving {
                    self.out.dq_oe = 0;
                    self.out.dqs_oe = 0;
                    self.out.dm_oe = 0;
                    self.driving = false;
                }
            }
        }
    }

    fn cmd_wr(&mut self, bg: u32, ba: u32, col: u32, ap: bool, burst: BurstSel, x_addr: bool) {
        // (An MPR write is consumed by the MPR feature before it gets here: it has no data burst.)
        let i = self.bank_index(bg, ba);
        let (bg, ba) = ((i / 4) as u32, (i % 4) as u32);
        let open = self.rw_bank_checks(i, true);
        self.cas_checks(bg, ba, true);
        let bc4 = self.burst_is_bc4(burst);
        let bc4_fixed = burst == BurstSel::Fixed && bc4;
        let nbeats: u32 = if bc4 { 4 } else { 8 };
        let now = self.cyc;
        let wl = self.lat.wl() as u64;
        let poisoned = x_addr || !self.cmd_viol.is_empty() || self.banks[i].poisoned || !open;
        let row = self.banks[i].row.unwrap_or(0);
        if x_addr && open {
            // Unknown column: the whole open row may have been written.
            self.mem.poison_row(bg, ba, row);
        }
        let w = WriteBurst {
            cmd_cycle: now,
            bg,
            ba,
            row,
            col,
            nbeats,
            bc4_fixed,
            first_cycle: now + wl,
            beats: vec![vec![None; nbeats as usize]; self.lanes.len()],
            poisoned,
            strobe_bad: false,
            duplicate: false,
        };
        let mut w = w;
        self.run_features(|f, ctx| f.on_write_command(ctx, &mut w));
        let n = w.nbeats as usize;
        for lane in w.beats.iter_mut() {
            lane.resize(n, None);
        }
        let end = w.internal_end_cycle();
        self.bus_busy_until = self.bus_busy_until.max(w.finalize_cycle());
        self.writes.push(w);
        let half = if bc4_fixed { 2 } else { 4 };
        self.last_wr = Some(WrRec {
            cycle: now,
            bg,
            half,
            ap,
        });
        self.last_wr_bg[bg as usize] = Some(now);
        let b = &mut self.banks[i];
        b.last_wr_end = Some(end);
        b.wr_busy_until = end;
        b.last_wr = Some((row, col, bc4));
        if ap && open {
            let core = self.tm.core;
            let act = b.act.unwrap_or(now);
            // The device's own internal precharge waits the programmed WR after the last data, and with write CRC and DM
            // both enabled tWR_CRC_DM "is used in place of tWR" (Table 170 notes 9 / 28): the later of the two. The MR0 WR
            // code itself is only held to WRmin of tWR (Table 13 note 2) and cannot reach tWR_CRC_DM at DDR4-2933/3200.
            let mut wr_rec = self.lat.wr;
            if self.mr.write_crc() && self.mr.dm() {
                wr_rec = wr_rec.max(self.tm.t("tWR_CRC_DM").nck);
            }
            let begin = (end as i64 + wr_rec).max(act as i64 + core.tras.nck) as u64;
            b.row = None;
            b.pre = Some(begin);
            b.pre_from_wra = true;
            b.poisoned = false;
        }
    }

    fn cmd_pre(&mut self, which: Option<(u32, u32)>) {
        let idx: Vec<usize> = match which {
            Some((bg, ba)) => vec![self.bank_index(bg, ba)],
            None => (0..self.banks.len()).collect(),
        };
        let now = self.cyc;
        let core = self.tm.core;
        for i in idx {
            let bank = Some(((i / 4) as u32, (i % 4) as u32));
            let b = self.banks[i].clone();
            if b.pre.is_some_and(|p| now < p) {
                self.report(
                    Rule::state,
                    bank,
                    "PRE while an auto precharge is pending".into(),
                );
                continue;
            }
            if b.row.is_some() {
                let mut corrupt_row = false;
                if !self.need(Rule::tRAS, b.act, core.tras.nck, bank, "ACT to PRE") {
                    corrupt_row = true;
                }
                if let Some(r) = b.last_rd {
                    let need = self.lat.al + self.tm.hot.trtp().nck;
                    if !self.need(Rule::tRTP, Some(r), need, bank, "RD to PRE (AL + tRTP)")
                        && let Some((h0, n)) = b.last_read_h
                    {
                        for h in h0..h0 + n as u64 {
                            if let Some(Slot::Data { dq, .. }) = self.slots.get_mut(&h) {
                                *dq = Bits::x(16).masked(dq.unk | dq.val | 0xffff);
                            }
                        }
                    }
                }
                if let Some(e) = b.last_wr_end {
                    let need = self.tm.hot.twr().nck;
                    if !self.need(Rule::tWR, Some(e), need, bank, "write data end to PRE")
                        && let (Some((row, col, bc4)), Some((bg, ba))) = (b.last_wr, bank)
                    {
                        let order = write_order(col & 7, bc4);
                        for off in order.iter().flatten() {
                            self.mem.write(
                                Addr {
                                    bg,
                                    ba,
                                    row,
                                    col: (col & 0x3f8) | off,
                                },
                                Bits::x(16),
                                u16::MAX,
                            );
                        }
                    }
                }
                if corrupt_row && let (Some(row), Some((bg, ba))) = (b.row, bank) {
                    self.mem.poison_row(bg, ba, row);
                }
            }
            let bk = &mut self.banks[i];
            if bk.row.is_some() || which.is_some() {
                bk.pre = Some(now);
                bk.pre_from_wra = false;
            }
            bk.row = None;
            bk.poisoned = false;
            bk.last_rd = None;
            bk.last_wr_end = None;
        }
        self.last_pre = Some(now);
    }

    fn cmd_ref(&mut self, bg0: bool) {
        self.all_banks_idle_check("REF");
        let mode = self.mr.fgr().ref_mode(bg0);
        let now = self.cyc;
        // Burst limit (weights in REF4x units).
        let w = 4 / mode;
        let win = lit("tREFI_burst_win", 2 * self.tm.t("tREFI1").ps) as u64;
        let t = self.t;
        while self
            .refresh
            .window
            .front()
            .is_some_and(|(wt, _)| t - wt >= win)
        {
            self.refresh.window.pop_front();
        }
        self.refresh.window.push_back((t, w));
        let sum: u32 = self.refresh.window.iter().map(|x| x.1).sum();
        if sum as i64 > lit("tREFI_burst", 64) {
            self.report(
                Rule::tREFI_burst,
                None,
                format!("more than 16 REF-equivalents within 2 x tREFI ({sum}/4)"),
            );
        }
        let trefi = self.tm.trefi(mode).ps;
        let floor = lit("refresh_floor", -8 * self.tm.t("tREFI1").ps);
        self.refresh.balance = (self.refresh.balance - trefi).max(floor);
        // FGR on-the-fly parity (§4.9.3 conditions 2 and 4).
        let fgr = self.mr.fgr();
        match mode {
            2 => self.refresh.ref2x += 1,
            4 => self.refresh.ref4x += 1,
            _ => {
                if fgr == Fgr::Otf2x && !self.refresh.ref2x.is_multiple_of(2) {
                    self.report(
                        Rule::fgr_rate_change,
                        None,
                        format!(
                            "REF1x after an odd number ({}) of REF2x",
                            self.refresh.ref2x
                        ),
                    );
                }
                if fgr == Fgr::Otf4x && !self.refresh.ref4x.is_multiple_of(4) {
                    self.report(
                        Rule::fgr_rate_change,
                        None,
                        format!(
                            "REF1x after {} REF4x (not a multiple of 4)",
                            self.refresh.ref4x
                        ),
                    );
                }
                self.refresh.ref2x = 0;
                self.refresh.ref4x = 0;
            }
        }
        self.ref_mode = mode;
        self.ref_until = now + self.tm.trfc(mode).nck as u64;
        self.last_ref = Some(now);
        self.need_extra_ref = false;
    }

    fn cmd_mrs(&mut self, mr: u32, op: u32, bg1: bool, defer: bool) {
        let now = self.cyc;
        // A VrefDQ-setting MRS inside training mode is legal with rows open (§4.13: ACT/WR/RD between value MRSs);
        // entering and leaving the mode need the idle state.
        let vref_value_mrs = mr == 6 && self.mr.vref_training() && (op >> 7) & 1 == 1;
        if self.rank == Rank::Active && !vref_value_mrs {
            self.all_banks_idle_check("MRS");
            if now < self.bus_busy_until {
                self.report(
                    Rule::state,
                    None,
                    "MRS while a data burst is in progress".into(),
                );
            }
        }
        if !self.mrs_mrd_exempt {
            let need = self.tm.hot.tmrd().nck;
            self.need(Rule::tMRD, self.last_mrs, need, None, "MRS to MRS");
        }
        if bg1 {
            self.report(Rule::mr_reserved, None, "MRS with BG1 = 1 (RFU)".into());
        }
        if mr == 7 {
            // RCW / MR7: ignored by the DRAM (§3.5 p.28).
            return;
        }
        if defer {
            self.pending_mrs = Some((mr, op, bg1, now));
            return;
        }
        self.mrs_apply(mr, op, now);
    }

    /// Update mode register `mr` with `op` for an MRS registered at cycle `now` (immediately, or released later by
    /// [`Request::CommitMrs`]).
    fn mrs_apply(&mut self, mr: u32, op: u32, now: u64) {
        let m = mr as usize;
        let old = self.mr.op[m];
        self.mr.op[m] = op;
        self.mr.written[m] = true;
        let changed = old ^ op;
        let (mod_ex, mrd_ex) = mrs_exemptions(mr);
        self.mrs_mod_exempt = changed != 0 && changed & !mod_ex == 0;
        self.mrs_mrd_exempt = changed != 0 && changed & !mrd_ex == 0;
        self.last_mrs = Some(now);
        for (name, code) in self.mr.reserved_fields(m) {
            self.report(
                Rule::mr_reserved,
                None,
                format!("MR{mr} {name} = {code} is reserved/RFU"),
            );
        }
        // FGR rate change parity (§4.9.3 conditions 1 and 3).
        if m == 3 {
            let old_f = ModeRegisters {
                op: {
                    let mut o = self.mr.op;
                    o[3] = old;
                    o
                },
                written: self.mr.written,
            }
            .fgr();
            let new_f = self.mr.fgr();
            let rate = |f: Fgr| match f {
                Fgr::Fixed2x | Fgr::Otf2x => 2,
                Fgr::Fixed4x | Fgr::Otf4x => 4,
                _ => 1,
            };
            if rate(old_f) != rate(new_f) {
                if rate(old_f) == 2 && !self.refresh.ref2x.is_multiple_of(2) {
                    self.report(
                        Rule::fgr_rate_change,
                        None,
                        format!(
                            "rate change after an odd number ({}) of REF2x",
                            self.refresh.ref2x
                        ),
                    );
                }
                if rate(old_f) == 4 && !self.refresh.ref4x.is_multiple_of(4) {
                    self.report(
                        Rule::fgr_rate_change,
                        None,
                        format!("rate change after {} REF4x", self.refresh.ref4x),
                    );
                }
                self.refresh.ref2x = 0;
                self.refresh.ref4x = 0;
            }
        }
        self.recompute_latency();
        self.mr_legality(m);
        if m == 0 && self.mr.dll_reset() {
            self.dll_lock = Some(now + self.tm.hot.tdllk().nck as u64);
        }
        self.run_features(|f, ctx| f.on_mrs(ctx, mr, old, op));
    }

    fn mr_legality(&mut self, m: usize) {
        let cfg = &self.cfg;
        let mut errs: Vec<(Rule, String)> = Vec::new();
        // DLL-off mode (MR1 A0 = 0): only CL = 10 with CWL = 9 is supported, at any clock up to tCK(DLL_OFF)
        // (§4.5), so the speed-bin tables do not apply.
        let dll_off = self.mr.written[1] && !self.mr.dll_enable();
        // (The DLL-disable MRS itself may precede the CL/CWL update: §4.4.2 step 8 updates them after SRX; the
        // DLL feature checks CL/CWL again at the first read.)
        if dll_off && (m == 0 || m == 2) {
            if m == 0
                && let Some(cl) = self.mr.cl()
                && cl != 10
            {
                errs.push((
                    Rule::mr_cl,
                    format!("DLL-off mode supports only CL = 10 (programmed CL {cl}, §4.5)"),
                ));
            }
            if m == 2
                && let Some(cwl) = self.mr.cwl()
                && cwl != 9
            {
                errs.push((
                    Rule::mr_cwl,
                    format!("DLL-off mode supports only CWL = 9 (programmed CWL {cwl}, §4.5)"),
                ));
            }
        }
        match m {
            0 => {
                if let Some(cl) = self.mr.cl()
                    && !dll_off
                    && !speedbin::cl_legal(cfg, cl, self.mr.read_dbi())
                {
                    let legal = if self.mr.read_dbi()
                        && cfg.options.read_dbi_cl == crate::config::ReadDbiCl::ProgrammedDbiCl
                    {
                        speedbin::legal_cls_dbi(cfg)
                    } else {
                        speedbin::legal_cls(cfg)
                    };
                    errs.push((
                        Rule::mr_cl,
                        format!(
                            "CL {cl} not allowed by {} at tCK {} ps (legal {legal:?})",
                            cfg.bin.name, cfg.tck_ps
                        ),
                    ));
                }
                if let Some((wr, _)) = self.mr.wr_rtp() {
                    let need =
                        self.tm.hot.twr().nck + if self.mr.write_preamble() == 2 { 1 } else { 0 };
                    if (wr as i64) < need {
                        errs.push((Rule::mr_wr, format!("WR {wr} < WRmin {need} nCK")));
                    }
                    let rtp = self.tm.hot.trtp().nck;
                    if (self.lat.rtp) < rtp {
                        errs.push((
                            Rule::mr_wr,
                            format!("RTP {} < tRTP {rtp} nCK", self.lat.rtp),
                        ));
                    }
                }
            }
            2 | 4 => {
                if let Some(cwl) = self.mr.cwl()
                    && self.mr.written[2]
                    && !dll_off
                {
                    let legal = speedbin::legal_cwls(cfg, self.mr.write_preamble() == 2);
                    if !legal.contains(&cwl) {
                        errs.push((
                            Rule::mr_cwl,
                            format!(
                                "CWL {cwl} not legal at tCK {} ps (legal {legal:?})",
                                cfg.tck_ps
                            ),
                        ));
                    }
                }
                if m == 4
                    && (self.mr.write_preamble() == 2 || self.mr.read_preamble() == 2)
                    && cfg.tck_ps as i64 >= crate::Grade::G2133.tck_range_ps().0
                {
                    errs.push((
                        Rule::mr_combination,
                        "2 tCK preamble below DDR4-2400 (§4.20)".into(),
                    ));
                }
                if m == 4 && self.mr.tcr() && self.mr.fgr() != Fgr::Fixed1x {
                    errs.push((
                        Rule::mr_combination,
                        "temperature-controlled refresh with FGR other than fixed 1x (§4.9.4)"
                            .into(),
                    ));
                }
            }
            5 => {
                if self.mr.written[0]
                    && let Some(cl) = self.mr.cl()
                    && !speedbin::cl_legal(cfg, cl, self.mr.read_dbi())
                {
                    errs.push((
                        Rule::mr_cl,
                        format!("CL {cl} not legal with read DBI = {}", self.mr.read_dbi()),
                    ));
                }
                if self.mr.dm() && self.mr.write_dbi() {
                    errs.push((
                        Rule::mr_combination,
                        "DM and write DBI both enabled (§4.11 Table 59)".into(),
                    ));
                }
                if cfg.width == Width::X4
                    && (self.mr.dm() || self.mr.write_dbi() || self.mr.read_dbi())
                {
                    errs.push((
                        Rule::mr_combination,
                        "DM/DBI enabled on a x4 device (§4.11)".into(),
                    ));
                }
            }
            6 => {
                if let Some(c) = self.mr.tccd_l() {
                    let need = self.tm.hot.tccd_l().nck;
                    if (c as i64) < need {
                        errs.push((Rule::mr_tccd_l, format!("MR6 tCCD_L {c} < {need} nCK")));
                    }
                }
            }
            _ => {}
        }
        if m == 1 || m == 5 {
            if self.mr.tdqs() && (self.mr.dm() || self.mr.write_dbi() || self.mr.read_dbi()) {
                errs.push((
                    Rule::mr_combination,
                    "TDQS enabled together with DM/DBI (§4.11 Table 59)".into(),
                ));
            }
            if self.mr.tdqs() && self.cfg.width != Width::X8 {
                errs.push((
                    Rule::mr_combination,
                    "TDQS enabled on a non-x8 device".into(),
                ));
            }
        }
        if m == 3 && self.mr.tcr() && self.mr.fgr() != Fgr::Fixed1x {
            errs.push((
                Rule::mr_combination,
                "FGR other than fixed 1x while temperature-controlled refresh is on (§4.9.4)"
                    .into(),
            ));
        }
        for (r, d) in errs {
            self.report(r, None, d);
        }
    }

    fn cmd_zq(&mut self, long: bool) {
        if self.rank == Rank::Active {
            self.all_banks_idle_check(if long { "ZQCL" } else { "ZQCS" });
        }
        let now = self.cyc;
        let (rule, name) = if !long {
            (Rule::tZQCS, "tZQCS")
        } else if !self.zqcl_done {
            (Rule::tZQinit, "tZQinit")
        } else {
            (Rule::tZQoper, "tZQoper")
        };
        if long {
            self.zqcl_done = true;
        }
        self.zq = Some((now + self.tm.t(name).nck as u64, rule));
    }

    fn pden_checks(&mut self) {
        let now = self.cyc;
        let _ = now;
        let lat = self.lat;
        let (act, pre, rf, mrs) = (self.last_act, self.last_pre, self.last_ref, self.last_mrs);
        let t = |s: &Self, n: &str| s.tm.t_lat(n, &lat).nck;
        let need = t(self, "tACTPDEN");
        self.need(Rule::tACTPDEN, act, need, None, "ACT to PDE");
        let need = t(self, "tPRPDEN");
        // The precharge reference is the PRE/PREA command (auto precharge begin for RDA/WRA).
        self.need(Rule::tPRPDEN, pre, need, None, "PRE to PDE");
        let need = t(self, "tREFPDEN");
        self.need(Rule::tREFPDEN, rf, need, None, "REF to PDE");
        let need = t(self, "tMRSPDEN");
        self.need(Rule::tMRSPDEN, mrs, need, None, "MRS to PDE");
        if let Some(r) = self.last_rd {
            let need = t(self, "tRDPDEN");
            self.need(Rule::tRDPDEN, Some(r.cycle), need, None, "RD to PDE");
        }
        if let Some(w) = self.last_wr {
            let (rule, name) = match (w.ap, w.half == 2) {
                (false, false) => (Rule::tWRPDEN, "tWRPDEN"),
                (true, false) => (Rule::tWRAPDEN, "tWRAPDEN"),
                (false, true) => (Rule::tWRPBC4DEN, "tWRPBC4DEN"),
                (true, true) => (Rule::tWRAPBC4DEN, "tWRAPBC4DEN"),
            };
            let need = t(self, name);
            self.need(
                rule,
                Some(w.cycle),
                need,
                None,
                &format!("{} to PDE", if w.ap { "WRA" } else { "WR" }),
            );
        }
        // ZQ calibration in progress.
        if let Some((until, rule)) = self.zq
            && self.cyc < until
        {
            self.report(rule, None, "CKE low during ZQ calibration".into());
        }
    }

    fn cmd_pde(&mut self) {
        self.cke_high_check_prev();
        if let Some(s) = self.srx {
            let since = self.cyc as i64 - s as i64;
            let need = self.tm.hot.txsdll().nck;
            if since < need {
                self.report(
                    Rule::tXSDLL,
                    None,
                    format!("PDE {since} nCK after SRX: CKE must stay high for tXSDLL {need} nCK"),
                );
            }
        }
        // §4.27 requires the extra REF only before the next Self-Refresh entry, not before power-down (found by the
        // E2E-DDR4 reference controller: PDE after SRX is legal).
        self.pden_checks();
        let active = self.banks.iter().any(|b| b.row.is_some());
        self.rank = Rank::PowerDown {
            entry_cycle: self.cyc,
            entry_t: self.t,
            active,
            max_reported: false,
        };
        self.cpded_from = Some(self.cyc);
    }

    /// tCKE for the high pulse that ends at this edge (the level registered at the previous edges).
    fn cke_high_check_prev(&mut self) {
        // cke_level_since_cycle was updated to this edge already; use the previous transition.
        let need = self.tm.hot.tcke().nck;
        if let Some(from) = self.cke_high_since() {
            let have = self.cyc as i64 - from as i64;
            if have < need {
                self.report(
                    Rule::tCKE,
                    None,
                    format!("CKE high for {have} nCK < tCKE {need} nCK"),
                );
            }
        }
    }

    fn cke_high_since(&self) -> Option<u64> {
        self.cke_high_from
    }

    fn cmd_sre(&mut self) {
        self.cke_high_check_prev();
        self.all_banks_idle_check("SRE");
        if self.need_extra_ref {
            self.report(
                Rule::srx_extra_ref,
                None,
                "SRE after SRX without the extra REF".into(),
            );
        }
        self.rank = Rank::SelfRefresh {
            entry_cycle: self.cyc,
            entry_t: self.t,
        };
        self.temp_peak_c = self.temp_c;
        self.refresh.accrue = false;
        self.cpded_from = Some(self.cyc);
        self.srx = None;
    }

    fn cmd_pdx(&mut self) {
        if let Rank::PowerDown {
            entry_cycle,
            entry_t,
            ..
        } = self.rank
        {
            let need = self.tm.hot.tpd().nck;
            let have = self.cyc as i64 - entry_cycle as i64;
            if have < need {
                self.report(
                    Rule::tPD,
                    None,
                    format!("CKE low for {have} nCK < tPD(min) {need} nCK"),
                );
            }
            let _ = entry_t;
            self.rank = Rank::Active;
            self.pdx = Some(self.cyc);
            self.cke_high_from = Some(self.cyc);
            self.cpded_from = None;
        }
    }

    fn cmd_srx(&mut self, nop: bool) {
        if let Rank::SelfRefresh { entry_t, .. } = self.rank {
            if nop && !self.mr.geardown() {
                self.report(
                    Rule::nop_use,
                    None,
                    "SRX with NOP outside gear-down / MPSM exit (Table 36 note 12)".into(),
                );
            }
            // Measured in time (the clock may stop in self refresh) against the clock count at the configured tCK.
            let need = self.tm.hot.tckesr().nck * self.tck();
            let have = self.t - entry_t;
            if (have as i64) < need {
                self.report(
                    Rule::tCKESR,
                    None,
                    format!("self refresh for {have} ps < tCKESR {need} ps"),
                );
            }
            let sx = self.tm.hot.tcksrx().nck;
            if (self.stable as i64) < sx {
                self.report(
                    Rule::tCKSRX,
                    None,
                    format!(
                        "clock stable {} nCK before SRX < tCKSRX {sx} nCK",
                        self.stable
                    ),
                );
            }
            self.rank = Rank::Active;
            self.srx = Some(self.cyc);
            self.need_extra_ref = true;
            self.refresh.accrue = true;
            self.refresh.last_t = self.t;
            self.cke_high_from = Some(self.cyc);
            self.cpded_from = None;
            if self.mr.dll_enable() {
                self.dll_lock = Some(self.cyc + self.tm.hot.txsdll().nck as u64);
            }
        }
    }

    // ------------------------------------------------------------------ write data capture

    fn track_dqs(&mut self, p: &PinsIn) {
        if self.out.dqs_oe != 0 {
            return;
        }
        let t = self.t;
        for l in 0..self.lanes.len() {
            let st = match (p.dqs_t.get(l as u32), p.dqs_c.get(l as u32)) {
                (Some(a), Some(b)) if a != b => Some(a),
                _ => None,
            };
            let old = self.lanes[l].state;
            if st == old {
                continue;
            }
            // Postamble end / any DQS event after the last beat of a burst.
            if let Some((id, fall_t)) = self.lanes[l].post_watch.take() {
                let gap = (t - fall_t) as i64;
                if let (Some(m), _) = self.tm.hot.f_twpst()
                    && !self.frac_ge(gap, m)
                {
                    if let Some(w) = self.writes.iter_mut().find(|w| w.cmd_cycle == id) {
                        w.strobe_bad = true;
                    }
                    self.report(
                        Rule::tWPST,
                        None,
                        format!("write postamble {gap} ps < tWPST (lane {l})"),
                    );
                }
            }
            if old.is_none() {
                self.lanes[l].driven_since = t;
            }
            self.lanes[l].state = st;
            if st.is_none() {
                // Strobe released or X mid-burst.
                let mid = self.writes.iter().any(|w| {
                    let first = w.beats[l].iter().position(|b| b.is_some());
                    let last_missing = w.beats[l].iter().rposition(|b| b.is_none());
                    first.is_some() && last_missing.is_some_and(|m| m > first.unwrap())
                });
                if mid && !self.lanes[l].x_reported {
                    self.lanes[l].x_reported = true;
                    self.report(
                        Rule::x_data,
                        None,
                        format!("DQS lane {l} undriven/X inside a write burst"),
                    );
                }
                continue;
            }
            if let (Some(o), Some(n)) = (old, st)
                && o != n
            {
                self.dqs_edge(l, n);
            }
        }
    }

    fn dqs_edge(&mut self, l: usize, rising: bool) {
        self.capture_dqs(l, rising);
        if !self.features.is_empty() {
            self.run_features(|f, ctx| f.on_dqs_edge(ctx, l, rising));
            self.drive_features();
        }
    }

    fn capture_dqs(&mut self, l: usize, rising: bool) {
        let t = self.t;
        let tck = self.tck();
        self.lanes[l].last_edge_t = Some(t);
        self.lanes[l].last_capture = None;
        for wi in 0..self.writes.len() {
            let t0 = self.ck_time(self.writes[wi].first_cycle);
            // Nearest beat of the edge's polarity: rising edges sit on CK rising edges (+- tDQSS), falling edges half a
            // clock later, so each polarity is classified within +- tCK/2.
            let d = t as i64 - t0;
            let i = if rising {
                2 * (d + tck / 2).div_euclid(tck)
            } else {
                2 * d.div_euclid(tck) + 1
            };
            let n = self.writes[wi].nbeats as i64;
            if i < 0 || i >= n {
                continue;
            }
            let i = i as usize;
            if self.writes[wi].beats[l][i].is_some() {
                self.writes[wi].duplicate = true;
                self.report(
                    Rule::wr_strobe,
                    None,
                    format!("extra DQS edge for beat {i} (lane {l})"),
                );
                return;
            }
            let setup_hold = self.eye.is_none() && self.lanes[l].last_dq_change == Some(t);
            if setup_hold {
                self.report(
                    Rule::dq_setup_hold,
                    None,
                    format!("DQ/DM lane {l} changed at the DQS edge of beat {i} (setup)"),
                );
            }
            let dq = self.pins.dq.masked(self.lane_dq_mask(l));
            let dm_n = self.pins.dm_n.masked(self.lane_dm_mask(l));
            let id = self.writes[wi].cmd_cycle;
            let mut beat = Beat {
                dq,
                dm_n,
                t_ps: t,
                setup_hold,
                x_dq: 0,
                x_dm: false,
            };
            if self.eye.is_some() {
                self.eye_pre_edge(l, i, t, &mut beat);
                let e = &mut self.lanes[l].edges;
                e.push_back((id, i, t));
                while e.len() > 4 {
                    e.pop_front();
                }
            }
            self.writes[wi].beats[l][i] = Some(beat);
            if i == 0 {
                // Write preamble: DQS driven for >= tWPRE before the first data edge (fresh preamble only).
                let fresh = self.lanes[l]
                    .last_burst_edge_t
                    .is_none_or(|e| self.lanes[l].driven_since > e);
                if fresh {
                    let pre = (t - self.lanes[l].driven_since) as i64;
                    let (name, fr) = if self.lat.wpre == 2 {
                        ("tWPRE2", self.tm.hot.f_twpre2())
                    } else {
                        ("tWPRE", self.tm.hot.f_twpre())
                    };
                    if let (Some(m), _) = fr
                        && !self.frac_ge(pre, m)
                    {
                        self.writes[wi].strobe_bad = true;
                        self.report(
                            Rule::tWPRE,
                            None,
                            format!("write preamble {pre} ps < {name} (lane {l})"),
                        );
                    }
                }
            }
            if i + 1 == n as usize {
                self.lanes[l].post_watch = Some((id, t));
            }
            self.lanes[l].last_capture = Some((id, i));
            self.lanes[l].last_burst_edge_t = Some(t);
            return;
        }
    }

    fn finalize_write(&mut self, mut w: WriteBurst) {
        let bank = Some((w.bg, w.ba));
        let n = w.nbeats as usize;
        // Strobe timing per lane.
        let (dqss_min, dqss_max) = if self.lat.wpre == 2 && self.tm.hot.f_tdqss2().0.is_some() {
            self.tm.hot.f_tdqss2()
        } else {
            self.tm.hot.f_tdqss()
        };
        let (dss, _) = self.tm.hot.f_tdss();
        let (dsh, _) = self.tm.hot.f_tdsh();
        let (qsh_min, qsh_max) = self.tm.hot.f_tdqsh();
        let (qsl_min, qsl_max) = self.tm.hot.f_tdqsl();
        let mut errs: Vec<(Rule, String)> = Vec::new();
        for l in 0..w.beats.len() {
            let missing: Vec<usize> = (0..n).filter(|&i| w.beats[l][i].is_none()).collect();
            if !missing.is_empty() {
                errs.push((
                    Rule::wr_strobe,
                    format!("lane {l}: no DQS edge for beats {missing:?}"),
                ));
            }
            for i in 0..n {
                let Some(b) = w.beats[l][i] else { continue };
                let te = b.t_ps as i64;
                if i % 2 == 0 {
                    let ck = self.ck_time(w.first_cycle + i as u64 / 2);
                    let d = te - ck;
                    if let Some(m) = dqss_min
                        && !self.frac_ge(d, m)
                    {
                        errs.push((
                            Rule::tDQSS,
                            format!("lane {l} beat {i}: DQS {d} ps from CK < tDQSS min"),
                        ));
                    }
                    if let Some(m) = dqss_max
                        && !self.frac_le(d, m)
                    {
                        errs.push((
                            Rule::tDQSS,
                            format!("lane {l} beat {i}: DQS {d} ps from CK > tDQSS max"),
                        ));
                    }
                    if i > 0
                        && let Some(p) = w.beats[l][i - 1]
                    {
                        let low = te - p.t_ps as i64;
                        if qsl_min.is_some_and(|m| !self.frac_ge(low, m))
                            || qsl_max.is_some_and(|m| !self.frac_le(low, m))
                        {
                            errs.push((
                                Rule::tDQSL,
                                format!("lane {l}: DQS low {low} ps before beat {i}"),
                            ));
                        }
                    }
                } else {
                    let prev_ck = self.ck_time(w.first_cycle + (i as u64 - 1) / 2);
                    let next_ck = self.ck_time(w.first_cycle + (i as u64).div_ceil(2));
                    if let Some(m) = dsh
                        && !self.frac_ge(te - prev_ck, m)
                    {
                        errs.push((
                            Rule::tDSH,
                            format!(
                                "lane {l} beat {i}: DQS falling {} ps after CK < tDSH",
                                te - prev_ck
                            ),
                        ));
                    }
                    if let Some(m) = dss
                        && !self.frac_ge(next_ck - te, m)
                    {
                        errs.push((
                            Rule::tDSS,
                            format!(
                                "lane {l} beat {i}: DQS falling {} ps before CK < tDSS",
                                next_ck - te
                            ),
                        ));
                    }
                    if let Some(p) = w.beats[l][i - 1] {
                        let high = te - p.t_ps as i64;
                        if qsh_min.is_some_and(|m| !self.frac_ge(high, m))
                            || qsh_max.is_some_and(|m| !self.frac_le(high, m))
                        {
                            errs.push((
                                Rule::tDQSH,
                                format!("lane {l}: DQS high {high} ps at beat {i}"),
                            ));
                        }
                    }
                }
            }
        }
        if !errs.is_empty() {
            w.strobe_bad = true;
        }
        for (r, d) in errs {
            self.report(r, bank, d);
        }
        // X on captured DQ / DM_n / DBI_n.
        let dm_used = self.mr.dm() || self.mr.write_dbi();
        let mut xs = false;
        for lane in &w.beats {
            for b in lane.iter().flatten() {
                if b.dq.unk != 0 || (dm_used && b.dm_n.unk != 0) {
                    xs = true;
                }
            }
        }
        if xs {
            self.report(
                Rule::x_data,
                bank,
                "X/Z on DQ or DM_n/DBI_n in a write burst".into(),
            );
        }
        let action = self.run_features(|f, ctx| f.on_write_burst(ctx, &mut w));
        if action.contains(&WriteAction::Drop) {
            return;
        }
        self.commit_write(&w);
    }

    fn commit_write(&mut self, w: &WriteBurst) {
        if self.trace.is_some() {
            let beats: Vec<String> = w
                .beats
                .iter()
                .enumerate()
                .map(|(l, lane)| {
                    let v: Vec<String> = lane
                        .iter()
                        .map(|b| match b {
                            None => "--".to_string(),
                            Some(b) => format!(
                                "{:04x}/{:04x}{}dm_n={:x}/{:x}",
                                b.dq.val & 0xffff,
                                b.dq.unk & 0xffff,
                                if b.setup_hold { "!" } else { "" },
                                b.dm_n.val,
                                b.dm_n.unk
                            ),
                        })
                        .collect();
                    format!("lane{l}[{}]", v.join(" "))
                })
                .collect();
            self.trace_line(|| {
                format!(
                    "WRITE-COMMIT bg={} ba={} row={} col={} poisoned={} strobe_bad={} duplicate={} {}",
                    w.bg,
                    w.ba,
                    w.row,
                    w.col,
                    w.poisoned,
                    w.strobe_bad,
                    w.duplicate,
                    beats.join(" ")
                )
            });
        }
        let bc4 = w.nbeats == 4;
        let order = write_order(w.col & 7, bc4);
        let base = w.col & 0x3f8;
        let whole_x = w.poisoned || w.strobe_bad || w.duplicate;
        let (dm_en, dbi_en) = (self.mr.dm(), self.mr.write_dbi());
        for (i, off) in order.iter().enumerate().take((w.nbeats as usize).min(8)) {
            let Some(off) = off else { continue };
            let mut word = Bits::default();
            let mut mask: u32 = 0;
            for l in 0..w.beats.len() {
                let dqm = self.lane_dq_mask(l);
                let dmm = self.lane_dm_mask(l);
                match w.beats[l][i] {
                    None => {
                        word.unk |= dqm;
                        mask |= dqm;
                    }
                    Some(mut b) => {
                        let mut d = b.dq.masked(dqm);
                        if b.setup_hold || whole_x {
                            d = Bits { val: 0, unk: dqm };
                        }
                        d.unk |= b.x_dq & dqm;
                        d.val &= !d.unk;
                        if b.x_dm {
                            b.dm_n = Bits { val: 0, unk: dmm };
                        }
                        let mut write_lane = true;
                        if dmm != 0 && (dm_en || dbi_en) {
                            match b.dm_n.get(dmm.trailing_zeros()) {
                                None => d = Bits { val: 0, unk: dqm },
                                Some(false) if dm_en => write_lane = false,
                                Some(false) => d = Bits::new(!d.val & dqm, d.unk),
                                Some(true) => {}
                            }
                        }
                        if write_lane {
                            word.val |= d.val & dqm;
                            word.unk |= d.unk & dqm;
                            mask |= dqm;
                        }
                    }
                }
            }
            self.mem.write(
                Addr {
                    bg: w.bg,
                    ba: w.ba,
                    row: w.row,
                    col: base | off,
                },
                word,
                mask as u16,
            );
        }
    }
}

fn ck_state(p: &PinsIn) -> Option<bool> {
    match (p.ck_t.level(), p.ck_c.level()) {
        (Some(a), Some(b)) if a != b => Some(a),
        _ => None,
    }
}

/// Read DBI (§4.11): per byte lane, more than 4 zeros -> invert and drive DBI_n low. Unknown bits make the lane and
/// its DBI_n unknown.
pub fn read_dbi_encode(d: Bits, w: Width) -> (Bits, Bits) {
    let lanes = if w == Width::X16 { 2 } else { 1 };
    let mut out = d;
    let mut dbi = Bits::default();
    for l in 0..lanes {
        let m = 0xffu32 << (8 * l);
        if d.unk & m != 0 {
            out.unk |= m;
            out.val &= !m;
            dbi.unk |= 1 << l;
            continue;
        }
        let zeros = 8 - (d.val & m).count_ones();
        if zeros > 4 {
            out.val ^= m;
        } else {
            dbi.val |= 1 << l;
        }
    }
    (out, dbi)
}

/// Bits whose change exempts an MRS from (tMOD, tMRD) (§3.4.1).
pub(crate) fn mrs_exemptions(mr: u32) -> (u32, u32) {
    match mr {
        0 => (1 << 8, 0),
        1 => (1, 0),
        3 => (1 << 3 | 1 << 4, 1 << 3 | 1 << 4),
        4 => (1 << 1, 7 << 6),
        5 => (7, 7),
        6 => (0xff, 0xff),
        _ => (0, 0),
    }
}

/// MRS fields that may be written tXS_FAST after SRX (§4.27): MR0 CL/WR/RTP/DLL reset, MR1 RTT_NOM, MR2 CWL/RTT_WR,
/// MR3 gear-down, MR4 preambles, MR5 RTT_PARK, MR6 tCCD_L and VrefDQ value.
fn mrs_fast_allowed(mr: u32, old: u32, new: u32) -> bool {
    let allowed: u32 = match mr {
        0 => 1 << 13 | 0xf << 9 | 1 << 8 | 1 << 12 | 0x7 << 4 | 1 << 2,
        1 => 7 << 8,
        2 => 7 << 9 | 7 << 3,
        3 => 1 << 3,
        4 => 3 << 11,
        5 => 7 << 6,
        6 => 7 << 10 | 0x3f,
        _ => 0,
    };
    (old ^ new) & !allowed == 0
}
