// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The GDDR4 SGRAM device (docs/design/gddr4.md GD3-GD7): `eval(t_ps, &PinsIn) -> PinsOut`.
//!
//! Commands are sampled at CK rising edges (two cycles per command, s5.1), write data at both WDQS edges, and read data / RDQS / DM (DBI) are
//! produced at every CK edge (rising and falling: one beat per half clock). Time is simulation time in ps; clock edges are counted so
//! that burst schedules are exact in half clocks.

use crate::command::{self, Cmd, Cycle1};
use crate::config::{CheckMode, Config, Geometry};
use crate::memory::{Addr, Memory};
use crate::mr::{ModeRegisters, Reg};
use crate::mutation;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::{Rule, Violation};
use crate::timing::{TAA_PS, Timings, cl_min};
use std::collections::VecDeque;

/// Burst length (fixed, s4.1.1).
const BL: u32 = 8;

/// Pins after the mirror function (Table 26).
#[derive(Clone, Copy, Debug)]
struct Lp {
    cs: Bits,
    ras: Bits,
    cas: Bits,
    we: Bits,
    cke: Bits,
    a: Bits,
}

/// Last two known-to-known change times of a pin.
#[derive(Clone, Copy, Debug, Default)]
struct Track {
    last: Option<u64>,
    prev: Option<u64>,
}

impl Track {
    fn touch(&mut self, t: u64) {
        if self.last != Some(t) {
            self.prev = self.last;
            self.last = Some(t);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankState {
    Idle,
    Activating,
    Active,
    Precharging,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ApKind {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug)]
struct Ap {
    kind: ApKind,
    wl: u32,
    /// Time the READ / WRITE command was registered.
    cmd_t: u64,
    /// Time the internal precharge starts.
    pre_start: u64,
}

#[derive(Clone, Debug, Default)]
struct Bank {
    open: bool,
    row: u32,
    t_act: Option<u64>,
    t_pre: Option<u64>,
    last_rd: Option<u64>,
    /// Time of the last WRITE command and its write latency (for the tWR recovery point).
    last_wr: Option<(u64, u32)>,
    ap: Option<Ap>,
    /// The last auto precharge of this bank that has started: (kind, command time, WL of a write).
    ap_done: Option<(ApKind, u64, u32)>,
    /// The ACTIVE of this bank violated tRCD (accesses return X).
    rcd_bad: bool,
}

/// A command waiting for its second cycle.
#[derive(Clone, Copy, Debug)]
struct Pending {
    cmd: Cmd,
    t1: u64,
    edge1: u64,
    c1: Cycle1,
    /// First-cycle pins had an unknown level where the command needs a defined one (already reported).
    dead: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pwr {
    Active,
    PowerDown { active: bool },
    SelfRefresh,
}

#[derive(Clone, Debug)]
struct ReadBurst {
    /// Edge number of beat 0.
    e0: u64,
    data: [Bits; 8],
    rpre: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct Cap {
    t: u64,
    addr: Option<Addr>,
    mask: u32,
}

#[derive(Clone, Debug, Default)]
struct LaneW {
    beat: u8,
    last_edge: Option<u64>,
    /// Deadline for the postamble rising edge (set after beat 7) and the time of beat 7.
    post: Option<(u64, u64)>,
    missing: bool,
    cap: Cap,
}

#[derive(Clone, Debug)]
struct WBurst {
    bank: u32,
    row: u32,
    col: u32,
    /// Nominal time of the first WDQS rising edge (D0).
    d0: u64,
    corrupt: bool,
    wpre: u32,
    lane: [LaneW; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// RESET low (or before the 200 us wait is over).
    Wait,
    /// Wait over: NOPs, then PRECHARGE ALL.
    Nops,
    /// After PRECHARGE ALL: the four MRS then two AUTO REFRESH.
    Regs,
    Done,
}

pub struct Device {
    cfg: Config,
    geo: Geometry,
    /// Limits the checker uses (carry the mutation offsets) and the pristine ones.
    t: Timings,
    pristine: Timings,
    mem: Memory,
    mr: ModeRegisters,
    // ---- clock
    now: u64,
    edge_no: u64,
    ck_high: Option<bool>,
    t_rise: Option<u64>,
    t_fall: Option<u64>,
    prev_rise: Option<u64>,
    cur_tck: u64,
    rises: u64,
    /// The last two clock periods agree (tCH / tCL are judged on a steady clock only).
    steady: bool,
    last_period: Option<u64>,
    // ---- inputs
    last: Option<(Lp, PinsIn)>,
    tr_ctrl: [Track; 5],
    tr_a: [Track; 8],
    tr_dq: [Track; 32],
    tr_dm: [Track; 4],
    tr_rdqs: [Track; 4],
    /// CKE# and A0 changes of any kind (the termination latch at RESET, s3 step 7).
    tr_term: [Track; 2],
    ca_flag: u32,
    wdqs_lvl: [Option<bool>; 4],
    wfalls: [VecDeque<u64>; 4],
    // ---- power / init
    reset_low_since: Option<u64>,
    reset_high_t: Option<u64>,
    term_code: u8,
    init: Stage,
    wait_end: u64,
    nops: u32,
    mrs_done: [bool; 4],
    arefs: u32,
    pwr: Pwr,
    cke_prev_hi: bool,
    last_cke_change: Option<u64>,
    pd_exit: Option<u64>,
    sr_exit: Option<u64>,
    // ---- command sequencing
    pending: Option<Pending>,
    banks: Vec<Bank>,
    act_times: VecDeque<u64>,
    last_act: Option<u64>,
    last_rd: Option<u64>,
    last_wr: Option<(u64, u32)>,
    last_aref: Option<u64>,
    refresh_ref: Option<u64>,
    overdue_reported: bool,
    last_mrs: Option<u64>,
    dll_ready_at: u64,
    pre_all_t: Option<u64>,
    // ---- data path
    reads: Vec<ReadBurst>,
    writes: Vec<WBurst>,
    prev_tx: [Bits; 4],
    last_beat_edge: Option<u64>,
    odt_off: Vec<(u64, u64)>,
    // vendor ID / parity
    id_drive: bool,
    perr_latched: bool,
    perr_info: u32,
    perr_edges: Vec<u64>,
    // ---- scan
    scan: Scan,
    // ---- outputs / reports
    out: PinsOut,
    viol: Vec<Violation>,
    fatal: Option<Violation>,
    trace: Vec<String>,
    tracing: bool,
}

#[derive(Clone, Debug, Default)]
struct Scan {
    on: bool,
    sen_rise: Option<u64>,
    sck_rise: Option<u64>,
    prev_sck_rise: Option<u64>,
    chain: Vec<bool>,
    pos: usize,
    sout: Bits,
    ssh: Track,
    soe: Track,
    first_edge_done: bool,
    /// Last change of any pin under test (the scan chain pins) and the last capture clock edge (SSH low).
    pin_chg: Option<u64>,
    capture_t: Option<u64>,
}

/// Table 33: scan chain bit -> signal. Signals: ('A', pin) address pin, ('Q', i) DQ i, ('M', i) DM i, ('R', i) RDQS i, ('W', i) WDQS i,
/// 'C' CK, 'K' CK#, 'E' CKE#, 'S' RAS# (H2), 'T' CAS# (G4), 'U' WE# (H10), 'Z' ZQ, 'P' PERR#, 'F' RFU, 'H' RFM, '0' constant.
const SCAN_ORDER: [(char, u8); 61] = [
    ('R', 0),
    ('Q', 2),
    ('Q', 3),
    ('Q', 0),
    ('Q', 1),
    ('Z', 0),
    ('Q', 9),
    ('Q', 8),
    ('Q', 11),
    ('Q', 10),
    ('R', 1),
    ('W', 1),
    ('M', 1),
    ('Q', 13),
    ('Q', 12),
    ('Q', 15),
    ('Q', 14),
    ('A', 5),
    ('U', 0),
    ('H', 0),
    ('C', 0),
    ('K', 0),
    ('A', 7),
    ('A', 4),
    ('A', 6),
    ('Q', 16),
    ('Q', 17),
    ('Q', 18),
    ('Q', 19),
    ('M', 2),
    ('W', 2),
    ('R', 2),
    ('Q', 20),
    ('Q', 21),
    ('Q', 22),
    ('Q', 23),
    ('Q', 31),
    ('Q', 30),
    ('Q', 29),
    ('Q', 28),
    ('R', 3),
    ('W', 3),
    ('M', 3),
    ('Q', 27),
    ('Q', 26),
    ('Q', 25),
    ('Q', 24),
    ('A', 2),
    ('A', 0),
    ('A', 3),
    ('P', 0),
    ('F', 0),
    ('S', 0),
    ('E', 0),
    ('A', 1),
    ('T', 0),
    ('Q', 6),
    ('Q', 7),
    ('Q', 4),
    ('Q', 5),
    ('M', 0),
];

/// Do the pins of the scan chain (everything but SCK, SSH, SOE#, SEN and SOUT) differ between two evaluations?
fn chain_pins_differ(p: &PinsIn, q: &PinsIn) -> bool {
    p.dq != q.dq
        || p.dm != q.dm
        || p.rdqs != q.rdqs
        || (p.wdqs.val ^ q.wdqs.val) & 0xe != 0
        || p.a != q.a
        || p.ras_n != q.ras_n
        || p.cas_n != q.cas_n
        || p.we_n != q.we_n
        || p.cke_n != q.cke_n
        || p.ck != q.ck
        || p.ck_n != q.ck_n
        || p.rfm != q.rfm
}

fn mirror_a(a: Bits) -> Bits {
    // pin k carries the function of pin k ^ 4 (A0/A10 <-> A4/A8, A1/BA0 <-> A5/BA1, A2/A12 <-> A6/BA2, A3/A11 <-> A7/A9)
    let swap = |b: Bits| {
        Bits::new(
            ((b.val & 0xf) << 4) | ((b.val >> 4) & 0xf),
            ((b.unk & 0xf) << 4) | ((b.unk >> 4) & 0xf),
        )
    };
    swap(a)
}

impl Device {
    pub fn new(cfg: Config) -> Device {
        let geo = cfg.geometry();
        let tck = cfg.tck_ps as u64;
        let t = Timings::resolve(&cfg, tck);
        let pristine = {
            // the pristine limits: resolved with no mutation offsets
            Timings::resolve_pristine(&cfg, tck)
        };
        // power-up: DLL off (s6.8), EMR[A3:A2] default (s4.2.2), EMR3[A5] = 0
        let mr = ModeRegisters {
            emr: (1 << 7) | ((cfg.opt.power_up_dqterm as u16 & 3) << 2),
            ..Default::default()
        };
        let mem = Memory::new(geo.col_bits, cfg.opt.uninit);
        let banks = vec![Bank::default(); geo.banks as usize];
        Device {
            geo,
            t,
            pristine,
            mem,
            mr,
            now: 0,
            edge_no: 0,
            ck_high: None,
            t_rise: None,
            t_fall: None,
            prev_rise: None,
            cur_tck: tck,
            rises: 0,
            steady: false,
            last_period: None,
            last: None,
            tr_ctrl: Default::default(),
            tr_a: Default::default(),
            tr_dq: [Track::default(); 32],
            tr_dm: Default::default(),
            tr_rdqs: Default::default(),
            tr_term: Default::default(),
            ca_flag: 0,
            wdqs_lvl: [None; 4],
            wfalls: Default::default(),
            reset_low_since: Some(0),
            reset_high_t: None,
            term_code: 0,
            init: Stage::Wait,
            wait_end: u64::MAX,
            nops: 0,
            mrs_done: [false; 4],
            arefs: 0,
            pwr: Pwr::Active,
            cke_prev_hi: false,
            last_cke_change: None,
            pd_exit: None,
            sr_exit: None,
            pending: None,
            banks,
            act_times: VecDeque::new(),
            last_act: None,
            last_rd: None,
            last_wr: None,
            last_aref: None,
            refresh_ref: None,
            overdue_reported: false,
            last_mrs: None,
            dll_ready_at: 0,
            pre_all_t: None,
            reads: Vec::new(),
            writes: Vec::new(),
            prev_tx: [Bits::known(0xff); 4],
            last_beat_edge: None,
            odt_off: Vec::new(),
            id_drive: false,
            perr_latched: false,
            perr_info: 0,
            perr_edges: Vec::new(),
            scan: Scan::default(),
            out: PinsOut::default(),
            viol: Vec::new(),
            fatal: None,
            trace: Vec::new(),
            tracing: false,
            cfg,
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // public accessors
    // ------------------------------------------------------------------------------------------------------------------------
    pub fn config(&self) -> &Config {
        &self.cfg
    }
    pub fn geometry(&self) -> Geometry {
        self.geo
    }
    /// The pristine limits at the current clock period (the mutation hook never touches these).
    pub fn timings(&self) -> &Timings {
        &self.pristine
    }
    pub fn regs(&self) -> &ModeRegisters {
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
    /// The first violation in strict mode.
    pub fn fatal(&self) -> Option<&Violation> {
        self.fatal.as_ref()
    }
    pub fn init_done(&self) -> bool {
        self.init == Stage::Done
    }
    pub fn dll_on(&self) -> bool {
        self.mr.dll_enabled()
    }
    pub fn pwr_name(&self) -> &'static str {
        match self.pwr {
            Pwr::Active => "active",
            Pwr::PowerDown { active: false } => "precharge power-down",
            Pwr::PowerDown { active: true } => "active power-down",
            Pwr::SelfRefresh => "self refresh",
        }
    }
    pub fn bank_state(&self, b: usize) -> BankState {
        let bk = &self.banks[b];
        let t = self.now;
        if bk.open {
            if let Some(a) = bk.t_act
                && t < a + self.pristine.clocks(self.pristine.trcdrd)
            {
                return BankState::Activating;
            }
            BankState::Active
        } else if let Some(p) = bk.t_pre
            && t < p + self.pristine.clocks(self.pristine.trp)
        {
            BankState::Precharging
        } else {
            BankState::Idle
        }
    }
    pub fn perr_info(&self) -> u32 {
        self.perr_info
    }
    pub fn termination_code(&self) -> u8 {
        self.term_code
    }
    /// The current (measured) clock period, ps.
    pub fn clock_period_ps(&self) -> u64 {
        self.cur_tck
    }
    pub fn enable_trace(&mut self) {
        self.tracing = true;
    }
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.trace)
    }
    pub fn dll_ready_at(&self) -> u64 {
        self.dll_ready_at
    }
    pub fn in_scan_mode(&self) -> bool {
        self.scan.on
    }
    pub fn last_refresh_ps(&self) -> Option<u64> {
        self.refresh_ref
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // reporting
    // ------------------------------------------------------------------------------------------------------------------------
    fn v(&mut self, rule: Rule, t: u64, msg: String) {
        let vi = Violation { rule, t_ps: t, msg };
        if self.cfg.opt.check == CheckMode::Strict && self.fatal.is_none() {
            self.fatal = Some(vi.clone());
        }
        if self.tracing {
            self.trace.push(format!("VIOLATION {vi}"));
        }
        self.viol.push(vi);
    }

    fn tr(&mut self, s: impl FnOnce() -> String) {
        if self.tracing {
            let m = format!("t={} {}", self.now, s());
            self.trace.push(m);
        }
    }

    /// Spacing check: `now - since >= need_ps` or a violation of `rule`.
    fn gap(&mut self, rule: Rule, since: Option<u64>, now: u64, need_ps: u64, what: &str) {
        if let Some(s) = since
            && now < s + need_ps
        {
            self.v(
                rule,
                now,
                format!(
                    "{what}: {} ps after the reference, {} ps required",
                    now - s,
                    need_ps
                ),
            );
        }
    }

    fn clk(&self, n: u32) -> u64 {
        self.t.clocks(n)
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // eval
    // ------------------------------------------------------------------------------------------------------------------------
    fn logical(&self, p: &PinsIn) -> Lp {
        let mf = p.mf.level() == Some(true);
        if mf {
            // Table 26, MF high: the function of a ball is the one in the High column
            Lp {
                cs: p.cas_n,
                ras: p.rfm,
                cas: p.cs_n,
                we: p.cke_n,
                cke: p.we_n,
                a: mirror_a(p.a),
            }
        } else {
            Lp {
                cs: p.cs_n,
                ras: p.ras_n,
                cas: p.cas_n,
                we: p.we_n,
                cke: p.cke_n,
                a: p.a,
            }
        }
    }

    /// Evaluate the device at simulation time `t_ps` with the pins `p`; returns the outputs. Call on every input change.
    pub fn eval(&mut self, t_ps: u64, p: &PinsIn) -> PinsOut {
        self.now = t_ps;
        let lp = self.logical(p);
        // RESET and scan first: they act asynchronously
        if self.scan_logic(t_ps, p) {
            self.last = Some((lp, *p));
            return self.out;
        }
        self.track_changes(t_ps, &lp, p);
        self.reset_logic(t_ps, p, &lp);
        self.wdqs_logic(t_ps, p);
        self.deadlines(t_ps);
        self.clock_logic(t_ps, p, &lp);
        self.last = Some((lp, *p));
        self.out
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // reset / initialization (s3)
    // ------------------------------------------------------------------------------------------------------------------------
    fn reset_logic(&mut self, t: u64, p: &PinsIn, lp: &Lp) {
        let lvl = p.reset.level();
        let prev = self.last.as_ref().and_then(|(_, q)| q.reset.level());
        match (prev, lvl) {
            (_, Some(false)) => {
                if self.reset_low_since.is_none() || self.reset_high_t.is_some() {
                    // asserted (again): the device returns to power-up
                    self.reset_low_since = Some(t);
                    self.reset_high_t = None;
                    self.power_up_state();
                }
            }
            (Some(false), Some(true)) | (None, Some(true)) => {
                // RESET rising edge: latch the termination (CKE#, A0), check the low time
                let low_since = self.reset_low_since.unwrap_or(0);
                let low = t - low_since;
                if low < self.cfg.opt.reset_low_ps {
                    self.v(
                        Rule::INIT_reset,
                        t,
                        format!(
                            "RESET low for {low} ps, {} ps required (200 us)",
                            self.cfg.opt.reset_low_ps
                        ),
                    );
                }
                self.reset_high_t = Some(t);
                let cke = lp.cke.level();
                let a0 = lp.a.get(0);
                // setup: both pins stable for tATS before RESET rises
                let tats = self.t.tats;
                let mut bad = false;
                for tr in self.tr_term {
                    if let Some(l) = tr.last
                        && l + tats > t
                    {
                        bad = true;
                    }
                }
                if bad {
                    self.v(
                        Rule::tATS,
                        t,
                        format!("CKE# / A0 changed within tATS = {tats} ps before RESET rose"),
                    );
                }
                match (cke, a0) {
                    (Some(c), Some(a)) => {
                        // Table 1: CKE# L, A0 H = 60; CKE# H, A0 H = 120; CKE# H, A0 L = 240; L, L = RFU
                        self.term_code = match (c, a) {
                            (false, true) => 0,
                            (true, true) => 1,
                            (true, false) => 2,
                            (false, false) => {
                                self.v(
                                    Rule::INIT_termination,
                                    t,
                                    "CKE# low with A0 low latches the RFU termination code".into(),
                                );
                                3
                            }
                        };
                    }
                    _ => self.v(
                        Rule::INIT_termination,
                        t,
                        "CKE# / A0 unknown when RESET rose".into(),
                    ),
                }
                // step 9: >= 200 us from the beginning of tATS
                self.wait_end = t.saturating_sub(tats) + self.cfg.opt.cke_wait_ps;
                self.init = Stage::Wait;
            }
            _ => {}
        }
        // tATH: CKE# / A0 must hold after RESET rises
        if let Some(rt) = self.reset_high_t
            && t >= rt
            && t < rt + self.t.tath
            && t > rt
            && let Some((prev_lp, _)) = self.last.as_ref()
            && (prev_lp.cke != lp.cke || prev_lp.a.get(0) != lp.a.get(0))
            && prev_lp.cke.is_known(1)
            && lp.cke.is_known(1)
        {
            let tath = self.t.tath;
            self.v(
                Rule::tATH,
                t,
                format!(
                    "CKE# / A0 changed {} ps after RESET rose, tATH = {tath} ps",
                    t - rt
                ),
            );
        }
    }

    fn power_up_state(&mut self) {
        self.mr = ModeRegisters::default();
        self.mr.emr = (1 << 7) | ((self.cfg.opt.power_up_dqterm as u16 & 3) << 2);
        self.init = Stage::Wait;
        self.wait_end = u64::MAX;
        self.nops = 0;
        self.mrs_done = [false; 4];
        self.arefs = 0;
        self.pwr = Pwr::Active;
        self.pending = None;
        for b in self.banks.iter_mut() {
            *b = Bank::default();
        }
        self.reads.clear();
        self.writes.clear();
        self.act_times.clear();
        self.last_act = None;
        self.last_rd = None;
        self.last_wr = None;
        self.last_aref = None;
        self.refresh_ref = None;
        self.last_mrs = None;
        self.pd_exit = None;
        self.sr_exit = None;
        self.dll_ready_at = 0;
        self.pre_all_t = None;
        self.id_drive = false;
        self.perr_latched = false;
        self.perr_edges.clear();
        self.odt_off.clear();
        self.last_cke_change = None;
        self.cke_prev_hi = false;
        self.out = PinsOut::default();
        self.cur_tck = self.cfg.tck_ps as u64;
        self.t = Timings::resolve(&self.cfg, self.cur_tck);
        self.pristine = Timings::resolve_pristine(&self.cfg, self.cur_tck);
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // input change tracking (tIS / tIH / tIPW / tDH bookkeeping)
    // ------------------------------------------------------------------------------------------------------------------------
    fn track_changes(&mut self, t: u64, lp: &Lp, p: &PinsIn) {
        let Some((plp, pp)) = self.last else {
            return;
        };
        let ready = self.init != Stage::Wait || self.reset_high_t.is_some();
        if plp.cke != lp.cke {
            self.tr_term[0].touch(t);
        }
        if plp.a.get(0) != lp.a.get(0) || plp.a.unk & 1 != lp.a.unk & 1 {
            self.tr_term[1].touch(t);
        }
        // command / address pins: control 0..3 = cs ras cas we, 4 = cke
        let ctrl_new = [lp.cs, lp.ras, lp.cas, lp.we, lp.cke];
        let ctrl_old = [plp.cs, plp.ras, plp.cas, plp.we, plp.cke];
        for i in 0..5 {
            if let (Some(a), Some(b)) = (ctrl_old[i].level(), ctrl_new[i].level())
                && a != b
            {
                self.ca_change(t, ready, true, i, None);
            }
        }
        for i in 0..8u32 {
            if let (Some(a), Some(b)) = (plp.a.get(i), lp.a.get(i))
                && a != b
            {
                self.ca_change(t, ready, false, i as usize, Some(i));
            }
        }
        // data pins: any change (also to / from unknown) counts for the hold check
        let dqd = pp.dq.diff(&p.dq, u32::MAX);
        for i in 0..32 {
            if dqd >> i & 1 == 1 {
                self.tr_dq[i].touch(t);
            }
        }
        let dmd = pp.dm.diff(&p.dm, 0xf);
        for i in 0..4 {
            if dmd >> i & 1 == 1 {
                self.tr_dm[i].touch(t);
            }
        }
        // RDQS is a write input only as the DBI flag (EMR A9): with write DBI off the pin (the read strobe the device drives itself) is not data
        let rd = if self.mr.write_dbi() {
            pp.rdqs.diff(&p.rdqs, 0xf)
        } else {
            0
        };
        for i in 0..4 {
            if rd >> i & 1 == 1 {
                self.tr_rdqs[i].touch(t);
            }
        }
        // tDH: a write data / mask / flag change soon after a captured edge corrupts that beat
        if dqd != 0 || dmd != 0 || rd != 0 {
            for lane in 0..4usize {
                let changed = ((dqd >> (8 * lane)) & 0xff) != 0
                    || (dmd >> lane) & 1 == 1
                    || (rd >> lane) & 1 == 1;
                if !changed {
                    continue;
                }
                for bi in 0..self.writes.len() {
                    let cap = self.writes[bi].lane[lane].cap;
                    if let Some(addr) = cap.addr
                        && cap.mask != 0
                        && t >= cap.t
                        && t < cap.t + self.t.tdh
                    {
                        let tdh = self.t.tdh;
                        self.v(Rule::tDH, t, format!("lane {lane} data / DM changed {} ps after its WDQS edge, tDH = {tdh} ps", t - cap.t));
                        self.mem.poison(addr, cap.mask);
                        self.writes[bi].lane[lane].cap.mask = 0;
                    }
                }
            }
        }
    }

    fn ca_change(&mut self, t: u64, ready: bool, ctrl: bool, idx: usize, _pin: Option<u32>) {
        let tr = if ctrl {
            &mut self.tr_ctrl[idx]
        } else {
            &mut self.tr_a[idx]
        };
        let (last, _) = (tr.last, tr.prev);
        tr.touch(t);
        if !ready || (self.pwr != Pwr::Active && !(ctrl && idx == 4)) {
            return;
        }
        // tIPW: a pulse narrower than tIPW
        if let Some(l) = last
            && t > l
            && t - l < self.t.tipw
        {
            let tipw = self.t.tipw;
            self.v(Rule::tIPW, t, format!("command / address pin changed {} ps after its previous change, tIPW = {tipw} ps", t - l));
        }
        // tIH: a change soon after a CK rising edge
        if let Some(r) = self.t_rise
            && t >= r
            && t < r + self.t.tih
            && self.rises > 1
        {
            let bit = if ctrl { idx } else { 5 + idx } as u32;
            let flagged = self.ca_flag >> bit & 1 == 1 && t == r;
            if !flagged {
                let tih = self.t.tih;
                self.v(
                    Rule::tIH,
                    t,
                    format!(
                        "command / address pin changed {} ps after CK rose, tIH = {tih} ps",
                        t - r
                    ),
                );
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // clock
    // ------------------------------------------------------------------------------------------------------------------------
    fn clock_logic(&mut self, t: u64, p: &PinsIn, lp: &Lp) {
        if self.init == Stage::Wait && self.reset_high_t.is_none() {
            // before the first RESET release the clock is not examined
            self.update_ck_state(p);
            return;
        }
        let (c, n) = (p.ck.level(), p.ck_n.level());
        if (p.ck.unk != 0 || p.ck_n.unk != 0)
            && self.ck_high.is_some()
            && (c.is_none() || n.is_none())
        {
            // report once per unknown stretch
            let was_unknown = self
                .last
                .as_ref()
                .map(|(_, q)| q.ck.unk != 0 || q.ck_n.unk != 0)
                .unwrap_or(false);
            if !was_unknown && self.rises > 0 {
                self.v(Rule::X_clock, t, "CK / CK# unknown".into());
            }
            return;
        }
        let hi = matches!((c, n), (Some(true), Some(false)));
        let lo = matches!((c, n), (Some(false), Some(true)));
        if !hi && !lo {
            return;
        }
        let prev = self.ck_high;
        self.ck_high = Some(hi);
        match (prev, hi) {
            (Some(false), true) => self.on_rise(t, lp),
            (Some(true), false) => self.on_fall(t),
            _ => {
                if prev.is_none() && hi {
                    // the first state seen is high: count it as an edge origin without a command
                    self.t_rise = Some(t);
                    self.prev_rise = None;
                }
            }
        }
    }

    fn update_ck_state(&mut self, p: &PinsIn) {
        let hi = matches!((p.ck.level(), p.ck_n.level()), (Some(true), Some(false)));
        let lo = matches!((p.ck.level(), p.ck_n.level()), (Some(false), Some(true)));
        if hi {
            self.ck_high = Some(true);
        } else if lo {
            self.ck_high = Some(false);
        }
    }

    fn tck_range_ok(&self, period: u64) -> bool {
        let j = self.t.tjit;
        let on = period + j >= self.t.tck_on_min && period <= self.t.tck_on_max + j;
        let off = period + j >= self.t.tck_off_min && period <= self.t.tck_off_max + j;
        if self.init != Stage::Done {
            return on || off;
        }
        if self.mr.dll_enabled() { on } else { off }
    }

    fn on_fall(&mut self, t: u64) {
        self.edge_no += 1;
        if let Some(r) = self.t_rise
            && self.rises >= 3
            && self.steady
            && self.pwr == Pwr::Active
        {
            let w = t - r;
            if w < self.t.tch_min || w > self.t.tch_max {
                let (lo, hi) = (self.t.tch_min, self.t.tch_max);
                self.v(
                    Rule::tCH,
                    t,
                    format!("CK high for {w} ps, allowed {lo}..{hi} ps"),
                );
            }
        }
        self.t_fall = Some(t);
        self.drive(t);
    }

    fn on_rise(&mut self, t: u64, lp: &Lp) {
        self.edge_no += 1;
        self.rises += 1;
        let prev_rise = self.t_rise;
        self.steady = match (prev_rise, self.last_period) {
            (Some(pr), Some(lp)) => (t - pr).abs_diff(lp) <= 4,
            _ => false,
        };
        if let Some(pr) = prev_rise {
            self.last_period = Some(t - pr);
        }
        if let Some(pf) = self.t_fall
            && self.rises >= 3
            && self.steady
            && self.pwr == Pwr::Active
        {
            let w = t - pf;
            if w < self.t.tcl_min || w > self.t.tcl_max {
                let (lo, hi) = (self.t.tcl_min, self.t.tcl_max);
                self.v(
                    Rule::tCL,
                    t,
                    format!("CK low for {w} ps, allowed {lo}..{hi} ps"),
                );
            }
        }
        self.prev_rise = prev_rise;
        self.t_rise = Some(t);
        if let Some(pr) = prev_rise {
            let period = t - pr;
            self.period_check(t, period);
        }
        // tIS: command / address pins that changed too close to this edge
        self.ca_flag = 0;
        let tis = self.t.tis;
        if self.rises > 1 {
            let mut bad = Vec::new();
            for (i, tr) in self.tr_ctrl.iter().enumerate() {
                if let Some(l) = tr.last
                    && l + tis > t
                    && l <= t
                {
                    bad.push(i as u32);
                }
            }
            for (i, tr) in self.tr_a.iter().enumerate() {
                if let Some(l) = tr.last
                    && l + tis > t
                    && l <= t
                {
                    bad.push(5 + i as u32);
                }
            }
            if !bad.is_empty() {
                for b in &bad {
                    self.ca_flag |= 1 << b;
                }
                // not during power-down / self refresh (all inputs but CKE# are don't care)
                if self.pwr == Pwr::Active && self.init != Stage::Wait {
                    self.v(Rule::tIS, t, format!("command / address pins (mask {:#x}) changed within tIS = {tis} ps before CK rose", self.ca_flag));
                }
            }
        }
        // command sampling
        if self.init == Stage::Wait && t >= self.wait_end {
            self.init = Stage::Nops;
            self.nops = 0;
        }
        self.sample_command(t, lp);
        self.drive(t);
    }

    fn period_check(&mut self, t: u64, period: u64) {
        let j = self.t.tjit;
        let changed = period.abs_diff(self.cur_tck) > j.max(self.cur_tck / 10);
        if changed && self.pwr == Pwr::Active && self.rises >= 3 {
            // s7.3: a frequency change
            if self.init == Stage::Done {
                let busy = self.banks.iter().any(|b| b.open || b.ap.is_some())
                    || self.bursts_in_progress()
                    || self.pending.is_some();
                if busy {
                    self.v(
                        Rule::FREQ,
                        t,
                        "clock period changed while a bank is open or a burst is in progress"
                            .into(),
                    );
                }
            }
            self.cur_tck = period;
            self.t = Timings::resolve(&self.cfg, period);
            self.pristine = Timings::resolve_pristine(&self.cfg, period);
            if self.init == Stage::Done && self.mr.dll_enabled() {
                self.dll_ready_at = u64::MAX;
            }
        }
        if !self.tck_range_ok(period) {
            let (on, off) = (
                (self.t.tck_on_min, self.t.tck_on_max),
                (self.t.tck_off_min, self.t.tck_off_max),
            );
            self.v(Rule::tCK, t, format!("clock period {period} ps outside the DLL-{} range (on {on:?}, off {off:?} ps, +-{j} ps jitter)", if self.mr.dll_enabled() { "on" } else { "off" }));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // command sampling at CK rising edges
    // ------------------------------------------------------------------------------------------------------------------------
    fn bursts_in_progress(&self) -> bool {
        self.reads.iter().any(|r| self.edge_no < r.e0 + 9) || !self.writes.is_empty()
    }

    fn sample_command(&mut self, t: u64, lp: &Lp) {
        // CKE# first
        let cke = lp.cke.level();
        let Some(cke_hi) = cke else {
            if self.init != Stage::Wait {
                self.v(Rule::X_command, t, "CKE# unknown at a rising edge".into());
            }
            return;
        };
        let ctrl = (lp.cs.level(), lp.ras.level(), lp.cas.level(), lp.we.level());
        let known_ctrl =
            ctrl.0.is_some() && ctrl.1.is_some() && ctrl.2.is_some() && ctrl.3.is_some();
        let cmd = if known_ctrl {
            Some(command::decode(
                ctrl.0.unwrap(),
                ctrl.1.unwrap(),
                ctrl.2.unwrap(),
                ctrl.3.unwrap(),
            ))
        } else {
            None
        };
        // CKE# pulse width (tCKE): every registered level change
        if self.init != Stage::Wait && cke_hi != self.cke_prev_hi {
            let tcke = self.clk(self.t.tcke);
            self.gap(
                Rule::tCKE,
                self.last_cke_change,
                t,
                tcke,
                if cke_hi {
                    "CKE# low pulse"
                } else {
                    "CKE# high pulse"
                },
            );
            self.last_cke_change = Some(t);
        } else if self.init == Stage::Wait && cke_hi != self.cke_prev_hi {
            self.last_cke_change = None;
        }
        let was_hi = self.cke_prev_hi;
        self.cke_prev_hi = cke_hi;
        if self.init == Stage::Wait {
            // 3 steps 8-9: commands before the 200 us wait is over are not allowed
            if !cke_hi
                && let Some(c) = cmd
                && !c.is_nop()
            {
                self.v(
                    Rule::INIT_wait,
                    t,
                    format!("{} before the 200 us wait after RESET is over", c.name()),
                );
            }
            return;
        }
        match self.pwr {
            Pwr::Active => {
                if cke_hi {
                    if was_hi {
                        return;
                    }
                    self.cke_rises(t, cmd, ctrl);
                    return;
                }
                self.active_edge(t, lp, cmd);
            }
            Pwr::PowerDown { .. } => {
                if cke_hi {
                    self.snoop_dtd_in_pd(t, cmd);
                    return;
                }
                // exit
                if let Some(c) = cmd
                    && !c.is_nop()
                {
                    self.v(
                        Rule::CKE_exit,
                        t,
                        format!(
                            "power-down exit registered with {} (only NOP / DESELECT)",
                            c.name()
                        ),
                    );
                }
                self.pwr = Pwr::Active;
                self.pd_exit = Some(t);
                self.tr(|| "power-down exit".into());
            }
            Pwr::SelfRefresh => {
                if cke_hi {
                    self.snoop_dtd_in_pd(t, cmd);
                    return;
                }
                if let Some(c) = cmd
                    && !c.is_nop()
                {
                    self.v(
                        Rule::CKE_exit,
                        t,
                        format!(
                            "self-refresh exit registered with {} (only NOP / DESELECT)",
                            c.name()
                        ),
                    );
                }
                self.pwr = Pwr::Active;
                self.sr_exit = Some(t);
                self.refresh_ref = Some(t);
                self.overdue_reported = false;
                // the DLL is enabled and reset on exit (s6.13): tXSRD before a READ-like command covers its lock time
                self.tr(|| "self-refresh exit".into());
            }
        }
    }

    fn snoop_dtd_in_pd(&mut self, t: u64, cmd: Option<Cmd>) {
        if cmd == Some(Cmd::Dtd) {
            self.v(
                Rule::DTD_state,
                t,
                format!("DATA TERMINATOR DISABLE during {}", self.pwr_name()),
            );
        }
    }

    /// CKE# registered high after a low: power-down or self-refresh entry (Table 7).
    fn cke_rises(
        &mut self,
        t: u64,
        cmd: Option<Cmd>,
        _ctrl: (Option<bool>, Option<bool>, Option<bool>, Option<bool>),
    ) {
        if self.pending.take().is_some() {
            self.v(
                Rule::CKE_entry,
                t,
                "CKE# registered high between the two cycles of a command".into(),
            );
        }
        let Some(c) = cmd else {
            self.v(
                Rule::X_command,
                t,
                "command pins unknown while CKE# rose".into(),
            );
            return;
        };
        if self.init != Stage::Done {
            self.v(
                Rule::INIT_order,
                t,
                "CKE# high before initialization completed".into(),
            );
            return;
        }
        match c {
            Cmd::Aref => {
                // self refresh entry (all banks idle)
                if self.banks.iter().any(|b| b.open || b.ap.is_some()) || self.bursts_in_progress()
                {
                    self.v(
                        Rule::SRE_state,
                        t,
                        "self refresh entry with a bank open or a burst in progress".into(),
                    );
                }
                self.apply_ap(t);
                for i in 0..self.banks.len() {
                    if let Some(p) = self.banks[i].t_pre {
                        let trp = self.clk(self.t.trp);
                        if t < p + trp {
                            self.v(
                                Rule::tRP,
                                t,
                                "self refresh entry before tRP of a precharge".into(),
                            );
                            break;
                        }
                    }
                }
                self.pwr = Pwr::SelfRefresh;
                // the DLL is disabled on entry; ODT off (s6.13)
                self.tr(|| "self-refresh entry".into());
            }
            c if c.is_nop() => {
                if self.bursts_in_progress() {
                    self.v(
                        Rule::CKE_access,
                        t,
                        "CKE# high while a READ / WRITE burst is in progress".into(),
                    );
                }
                self.apply_ap(t);
                let active = self.banks.iter().any(|b| b.open);
                self.pwr = Pwr::PowerDown { active };
                self.tr(|| "power-down entry".into());
            }
            Cmd::Dtd => {
                // CS# high, RAS# high, CAS# low, WE# high with CKE# rising: neither NOP nor DESELECT
                self.v(
                    Rule::CKE_entry,
                    t,
                    "CKE# rising with DATA TERMINATOR DISABLE".into(),
                );
            }
            other => {
                self.v(Rule::CKE_entry, t, format!("CKE# rising with {} (only NOP / DESELECT enter power-down, AUTO REFRESH enters self refresh)", other.name()));
            }
        }
    }

    fn used_pins(cmd: Cmd, cycle2: bool) -> u8 {
        // bit k = address pin k: 0 A10, 1 BA0, 2 A12, 3 A11, 4 A8, 5 BA1, 6 BA2, 7 A9
        match (cmd, cycle2) {
            (Cmd::Act, _) | (Cmd::Mrs, _) => 0xff,
            (Cmd::Rd, false) | (Cmd::Wr, false) => !(1 << 2) & !(1 << 3),
            (Cmd::Rd, true) | (Cmd::Wr, true) => 0xff,
            (Cmd::Pre, false) => (1 << 1) | (1 << 5) | (1 << 6) | (1 << 4),
            _ => 0,
        }
    }

    fn active_edge(&mut self, t: u64, lp: &Lp, cmd: Option<Cmd>) {
        let was_pending = self.pending.take();
        let Some(c) = cmd else {
            self.v(
                Rule::X_command,
                t,
                "CS# / RAS# / CAS# / WE# unknown at a rising edge".into(),
            );
            return;
        };
        if let Some(p) = was_pending {
            // second cycle of a command
            if !c.is_nop() {
                self.v(
                    Rule::CMD_cycle2,
                    t,
                    format!(
                        "{} registered in the second cycle of {}",
                        c.name(),
                        p.cmd.name()
                    ),
                );
            }
            if !p.dead {
                self.second_cycle(p, t, lp);
            }
            if !c.is_nop() {
                // the offending command is ignored
                return;
            }
            return;
        }
        self.nop_count(c);
        if c == Cmd::Reserved {
            self.v(
                Rule::CMD_reserved,
                t,
                "CS# low, RAS# high, CAS# high, WE# low".into(),
            );
            return;
        }
        if c.is_nop() {
            return;
        }
        // snoop: a READ at any CS# or DATA TERMINATOR DISABLE (s8.3.1)
        if c == Cmd::Dtd {
            self.gate(t, c);
            self.snoop(self.edge_no);
            return;
        }
        // two-cycle commands: first-cycle address pins must be defined where used
        let used = Self::used_pins(c, false);
        let a = lp.a;
        let dead = (a.unk as u8) & used != 0;
        if dead {
            self.v(
                Rule::X_command,
                t,
                format!("address pins unknown in the first cycle of {}", c.name()),
            );
        }
        let c1 = command::cycle1_from_pins(a.val as u8);
        self.pending = Some(Pending {
            cmd: c,
            t1: t,
            edge1: self.edge_no,
            c1,
            dead,
        });
        if dead {
            return;
        }
        // commands that need no second-cycle address execute now (timing reference: this edge)
        match c {
            Cmd::Pre => self.exec_pre(t, c1),
            Cmd::Aref => self.exec_aref(t),
            _ => {}
        }
    }

    fn nop_count(&mut self, c: Cmd) {
        if self.init == Stage::Nops && c.is_nop() {
            self.nops += 1;
        }
    }

    fn second_cycle(&mut self, p: Pending, t: u64, lp: &Lp) {
        let used = Self::used_pins(p.cmd, true);
        if (lp.a.unk as u8) & used != 0 {
            self.v(
                Rule::X_command,
                t,
                format!(
                    "address pins unknown in the second cycle of {}",
                    p.cmd.name()
                ),
            );
            return;
        }
        let a7_0 = lp.a.val as u8;
        match p.cmd {
            Cmd::Act => self.exec_act(p, a7_0),
            Cmd::Rd => self.exec_rw(p, a7_0, false),
            Cmd::Wr => self.exec_rw(p, a7_0, true),
            Cmd::Mrs => self.exec_mrs(p, a7_0),
            _ => {}
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // gating common to every command: initialization, refresh, MRS, power-down and self-refresh recovery
    // ------------------------------------------------------------------------------------------------------------------------
    fn gate(&mut self, t: u64, c: Cmd) -> bool {
        // refresh interval (s6.12): checked at every command
        if self.init == Stage::Done
            && let Some(r) = self.refresh_ref
            && t > r + self.t.trefc
            && !self.overdue_reported
        {
            self.overdue_reported = true;
            let trefc = self.t.trefc;
            self.v(
                Rule::tREFC,
                t,
                format!("{} ps since the last refresh, tREFC = {trefc} ps", t - r),
            );
        }
        let trfc = self.clk(self.t.trfc);
        self.gap(
            Rule::tRFC,
            self.last_aref,
            t,
            trfc,
            "command after AUTO REFRESH",
        );
        let tmrd = self.clk(self.t.tmrd);
        self.gap(
            Rule::tMRD,
            self.last_mrs,
            t,
            tmrd,
            "command after MODE REGISTER SET",
        );
        let tpdix = self.clk(self.t.tpdix);
        self.gap(
            Rule::tPDIX,
            self.pd_exit,
            t,
            tpdix,
            "command after power-down exit",
        );
        let read_like = matches!(c, Cmd::Rd | Cmd::Dtd);
        if read_like {
            let tx = self.clk(self.t.txsrd);
            self.gap(
                Rule::tXSRD,
                self.sr_exit,
                t,
                tx,
                "READ-like command after self-refresh exit",
            );
        } else {
            let tx = self.clk(self.t.txsnr);
            // tXSNR is a ps parameter resolved to clocks
            self.gap(
                Rule::tXSNR,
                self.sr_exit,
                t,
                tx,
                "command after self-refresh exit",
            );
        }
        true
    }

    /// Initialization-sequence bookkeeping for a command (s3 steps 10-14). Returns true when the command is part of the sequence (the
    /// normal command logic then continues for the checks that apply), false to stop.
    fn init_gate(&mut self, t: u64, c: Cmd, ap_all: bool, reg: Option<Reg>) -> bool {
        match self.init {
            Stage::Done => true,
            Stage::Wait => {
                self.v(
                    Rule::INIT_wait,
                    t,
                    format!("{} before the 200 us wait after RESET is over", c.name()),
                );
                false
            }
            Stage::Nops => {
                if c == Cmd::Pre && ap_all {
                    if self.nops < 2 {
                        self.v(
                            Rule::INIT_order,
                            t,
                            format!(
                                "PRECHARGE ALL after only {} NOP(s) (step 10: at least 2)",
                                self.nops
                            ),
                        );
                    }
                    self.init = Stage::Regs;
                    return true;
                }
                if matches!(c, Cmd::Act | Cmd::Rd | Cmd::Wr) {
                    self.v(
                        Rule::INIT_incomplete,
                        t,
                        format!("{} before initialization completed", c.name()),
                    );
                } else {
                    self.v(
                        Rule::INIT_order,
                        t,
                        format!("{} where PRECHARGE ALL is required (step 11)", c.name()),
                    );
                }
                false
            }
            Stage::Regs => match c {
                Cmd::Mrs => {
                    if let Some(r) = reg {
                        self.mrs_done[r as usize] = true;
                    }
                    if self.arefs > 0 {
                        self.v(
                            Rule::INIT_order,
                            t,
                            "MODE REGISTER SET after the AUTO REFRESH commands of the sequence"
                                .into(),
                        );
                    }
                    true
                }
                Cmd::Aref => {
                    if !self.mrs_done.iter().all(|x| *x) {
                        self.v(Rule::INIT_order, t, "AUTO REFRESH before all four mode registers were written (steps 12-13)".into());
                    }
                    self.arefs += 1;
                    if self.arefs >= 2 {
                        self.init = Stage::Done;
                        self.refresh_ref = Some(t);
                        self.overdue_reported = false;
                    }
                    true
                }
                Cmd::Pre => true,
                Cmd::Act | Cmd::Rd | Cmd::Wr => {
                    self.v(
                        Rule::INIT_incomplete,
                        t,
                        format!("{} before initialization completed", c.name()),
                    );
                    false
                }
                _ => true,
            },
        }
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // bank commands
    // ------------------------------------------------------------------------------------------------------------------------
    /// Resolve automatic precharges whose start time has passed.
    fn apply_ap(&mut self, t: u64) {
        for b in self.banks.iter_mut() {
            if let Some(ap) = b.ap
                && t >= ap.pre_start
            {
                b.open = false;
                b.t_pre = Some(ap.pre_start);
                b.ap = None;
                b.ap_done = Some((ap.kind, ap.cmd_t, ap.wl));
            }
        }
    }

    fn bank_of(&self, c1: Cycle1) -> usize {
        (c1.ba as usize) & (self.geo.banks as usize - 1)
    }

    fn exec_act(&mut self, p: Pending, a7_0: u8) {
        let t = p.t1;
        self.apply_ap(t);
        if !self.init_gate(t, Cmd::Act, false, None) {
            return;
        }
        self.gate(t, Cmd::Act);
        if self.vid_busy() {
            self.v(
                Rule::VID_access,
                t,
                "ACTIVE while the vendor ID / PERR_INFO drives DQ".into(),
            );
        }
        let b = self.bank_of(p.c1);
        let row = command::row(p.c1, a7_0);
        if row >> self.geo.row_bits != 0 {
            self.v(
                Rule::ADDR_range,
                t,
                format!(
                    "row {row:#x} exceeds the {} row bits of this device",
                    self.geo.row_bits
                ),
            );
        }
        let row = row & ((1 << self.geo.row_bits) - 1);
        let trp = self.clk(self.t.trp);
        let trc = self.clk(self.t.trc);
        let trrd = self.clk(self.t.trrd);
        let bank = self.banks[b].clone();
        if bank.open {
            self.v(
                Rule::STATE,
                t,
                format!(
                    "ACTIVE to bank {b} which is already open (row {})",
                    bank.row
                ),
            );
        } else if let Some((ApKind::Write, cmd_t, wl)) = bank.ap_done {
            // write auto precharge: the bank is ready tDAL (programmed WR + tRP) after the last data, and not before the precharge ended
            let tdal = self.clk(wl + BL / 2 + self.mr.wr() + self.t.trp);
            let after_pre = bank.t_pre.map(|p| p + trp).unwrap_or(0);
            if t < cmd_t + tdal || t < after_pre {
                self.v(Rule::tDAL, t, format!("ACTIVE {} ps after a WRITE with auto precharge, tDAL = WL + BL/2 + WR + tRP = {tdal} ps", t - cmd_t));
            }
        } else {
            self.gap(Rule::tRP, bank.t_pre, t, trp, "ACTIVE after PRECHARGE");
        }
        self.gap(
            Rule::tRP,
            self.pre_all_t,
            t,
            trp,
            "ACTIVE after PRECHARGE ALL",
        );
        self.gap(Rule::tRC, bank.t_act, t, trc, "ACTIVE to ACTIVE, same bank");
        self.gap(
            Rule::tRRD,
            self.last_act,
            t,
            trrd,
            "ACTIVE to ACTIVE, other bank",
        );
        if self.cfg.opt.tfaw && self.geo.banks == 8 && self.act_times.len() >= 4 {
            let four_ago = self.act_times[self.act_times.len() - 4];
            let tfaw = self.clk(self.t.tfaw);
            self.gap(
                Rule::tFAW,
                Some(four_ago),
                t,
                tfaw,
                "fifth ACTIVE within tFAW",
            );
        }
        // an ACT that violated the precharge / cycle time leaves the row unreliable
        let bad = self.viol.iter().any(|v| {
            v.t_ps == t && matches!(v.rule, Rule::tRP | Rule::tRC | Rule::tDAL | Rule::STATE)
        });
        let bk = &mut self.banks[b];
        bk.open = true;
        bk.row = row;
        bk.t_act = Some(t);
        bk.last_rd = None;
        bk.last_wr = None;
        bk.ap = None;
        bk.ap_done = None;
        bk.rcd_bad = bad;
        self.last_act = Some(t);
        self.act_times.push_back(t);
        while self.act_times.len() > 8 {
            self.act_times.pop_front();
        }
        self.tr(|| format!("ACT bank {b} row {row:#x}"));
    }

    fn rd_wr_common(&mut self, t: u64, b: usize, is_wr: bool) -> bool {
        let tr = if is_wr { Rule::tRCDWR } else { Rule::tRCDRD };
        let bk = self.banks[b].clone();
        if !bk.open {
            self.v(
                Rule::STATE,
                t,
                format!(
                    "{} to bank {b} which is not open",
                    if is_wr { "WRITE" } else { "READ" }
                ),
            );
            return false;
        }
        if bk.ap.is_some() {
            self.v(
                Rule::STATE,
                t,
                format!(
                    "{} to bank {b} during its auto precharge",
                    if is_wr { "WRITE" } else { "READ" }
                ),
            );
        }
        let need = self.clk(if is_wr { self.t.trcdwr } else { self.t.trcdrd });
        let before = self.viol.len();
        self.gap(tr, bk.t_act, t, need, "ACTIVE to column command");
        if self.viol.len() > before {
            self.banks[b].rcd_bad = true;
        }
        true
    }

    fn exec_rw(&mut self, p: Pending, a7_0: u8, is_wr: bool) {
        let t = p.t1;
        self.apply_ap(t);
        let c = if is_wr { Cmd::Wr } else { Cmd::Rd };
        if !self.init_gate(t, c, false, None) {
            return;
        }
        self.gate(t, c);
        if self.vid_busy() {
            self.v(
                Rule::VID_access,
                t,
                format!("{} while the vendor ID / PERR_INFO drives DQ", c.name()),
            );
        }
        let b = self.bank_of(p.c1);
        let ap = p.c1.a8;
        let col = command::column(p.c1, a7_0);
        if col & 7 != 0 {
            self.v(
                Rule::ADDR_a20,
                t,
                format!("column address {col:#x} has A2:A0 != 0"),
            );
        }
        if col >> self.geo.col_bits != 0 {
            self.v(
                Rule::ADDR_range,
                t,
                format!(
                    "column {col:#x} exceeds the {} column bits of this device",
                    self.geo.col_bits
                ),
            );
        }
        let col = (col & ((1 << self.geo.col_bits) - 1)) & !7;
        let ok = self.rd_wr_common(t, b, is_wr);
        let wl = self.mr.wl().unwrap_or(1);
        let cl = self.mr.cl();
        let tccd = self.clk(self.t.tccd);
        let mut overlap = false;
        if is_wr {
            let before = self.viol.len();
            self.gap(
                Rule::tCCD,
                self.last_wr.map(|x| x.0),
                t,
                tccd,
                "WRITE to WRITE",
            );
            overlap = self.viol.len() > before;
            // READ to WRITE bus turnaround (Table 10): CL + BL/2 + 1 - WL clocks
            let n = (cl + BL / 2 + 1).saturating_sub(wl) as i64;
            let n = mutation::adj_lit("tRTW", n).max(0) as u32;
            let need = self.clk(n);
            self.gap(Rule::tRTW, self.last_rd, t, need, "READ to WRITE");
        } else {
            self.gap(Rule::tCCD, self.last_rd, t, tccd, "READ to READ");
            // WRITE to READ (Table 10): WL + BL/2 clocks + tWTR
            if let Some((wc, wwl)) = self.last_wr {
                let n = (wwl + BL / 2) as i64 + mutation::adj_lit("tWTR_burst", 0);
                let n = n.max(0) as u32 + self.t.twtr;
                let need = self.clk(n);
                self.gap(Rule::tWTR, Some(wc), t, need, "WRITE to READ");
            }
            // DLL: tDL after an enable / reset (s4.2.4), and after a frequency change
            if self.dll_ready_at == u64::MAX {
                self.v(
                    Rule::FREQ,
                    t,
                    "READ after a clock frequency change without a DLL reset (s7.3 step 6)".into(),
                );
            } else if self.mr.dll_enabled() && t < self.dll_ready_at {
                let d = self.dll_ready_at - t;
                self.v(
                    Rule::tDL,
                    t,
                    format!("READ {d} ps before tDL after the DLL enable / reset"),
                );
            }
        }
        if !ok {
            if is_wr {
                self.last_wr = Some((t, wl));
            } else {
                self.last_rd = Some(t);
            }
            return;
        }
        if overlap {
            // the data of a WRITE inside tCCD overlaps the previous burst on the bus: that burst is not modelled (the tCCD report stands)
            self.last_wr = Some((t, wl));
            self.banks[b].last_wr = Some((t, wl));
            return;
        }
        let rcd_bad = self.banks[b].rcd_bad;
        let row = self.banks[b].row;
        if is_wr {
            self.last_wr = Some((t, wl));
            self.banks[b].last_wr = Some((t, wl));
            let rpre = self.mr.preamble().unwrap_or(1);
            let d0 = t + wl as u64 * self.cur_tck;
            self.writes.push(WBurst {
                bank: b as u32,
                row,
                col,
                d0,
                corrupt: rcd_bad,
                wpre: rpre,
                lane: Default::default(),
            });
            self.tr(|| format!("WR bank {b} row {row:#x} col {col:#x} ap {ap} d0 {d0}"));
        } else {
            self.last_rd = Some(t);
            self.banks[b].last_rd = Some(t);
            let rpre = self.mr.preamble().unwrap_or(1);
            let mut data = [Bits::x(32); 8];
            if !rcd_bad {
                for (k, d) in data.iter_mut().enumerate() {
                    *d = self.mem.read(Addr {
                        bank: b as u32,
                        row,
                        col: col + k as u32,
                    });
                }
            }
            let start = if self.mr.dll_enabled() {
                2 * cl as u64
            } else {
                // s6.8: CL - 1 clocks plus tAC (DLL off), in half clocks
                let half = self.cur_tck / 2;
                2 * (cl as u64 - 1) + self.cfg.opt.tac_off_ps.div_ceil(half.max(1))
            };
            self.reads.push(ReadBurst {
                e0: p.edge1 + start,
                data,
                rpre,
            });
            self.snoop(p.edge1);
            self.tr(|| format!("RD bank {b} row {row:#x} col {col:#x} ap {ap}"));
        }
        if ap {
            let tras_eff = self.tras_eff();
            let tras_ps = self.clk(tras_eff);
            let ras_ok = self.banks[b].t_act.map(|a| a + tras_ps).unwrap_or(t);
            let (kind, pre) = if is_wr {
                let wr = mutation::adj_lit("tDAL_wr", self.mr.wr() as i64).max(0) as u32;
                (ApKind::Write, t + self.clk(wl + BL / 2 + wr))
            } else {
                (ApKind::Read, t + self.clk(self.t.trtp))
            };
            self.banks[b].ap = Some(Ap {
                kind,
                wl,
                cmd_t: t,
                pre_start: pre.max(ras_ok),
            });
            // ACT after an auto precharge: the bank needs tRP after pre_start; recorded in t_pre when resolved
        }
    }

    fn tras_eff(&self) -> u32 {
        let prog = self.mr.ras();
        if prog > 0 {
            prog.max(self.t.tras)
        } else {
            self.t.tras
        }
    }

    fn exec_pre(&mut self, t: u64, c1: Cycle1) {
        self.apply_ap(t);
        let all = c1.a8;
        if !self.init_gate(t, Cmd::Pre, all, None) {
            return;
        }
        self.gate(t, Cmd::Pre);
        if all {
            self.pre_all_t = Some(t);
        }
        let targets: Vec<usize> = if all {
            (0..self.banks.len()).collect()
        } else {
            vec![self.bank_of(c1)]
        };
        for b in targets {
            let bk = self.banks[b].clone();
            if !bk.open {
                continue; // a PRECHARGE of an idle / precharging bank is a NOP (s6.10)
            }
            if bk.ap.is_some() {
                if !all {
                    self.v(
                        Rule::STATE,
                        t,
                        format!("PRECHARGE to bank {b} during its auto precharge"),
                    );
                }
                continue;
            }
            let tras_ps = self.clk(self.tras_eff());
            self.gap(Rule::tRAS, bk.t_act, t, tras_ps, "ACTIVE to PRECHARGE");
            let trtp = self.clk(self.t.trtp);
            self.gap(Rule::tRTP, bk.last_rd, t, trtp, "READ to PRECHARGE");
            if let Some((wc, wl)) = bk.last_wr {
                let n = wl + BL / 2 + self.t.twr;
                let need = self.clk(n);
                self.gap(
                    Rule::tWR,
                    Some(wc),
                    t,
                    need,
                    "WRITE to PRECHARGE (write recovery from the last data)",
                );
            }
            let bk = &mut self.banks[b];
            bk.open = false;
            bk.t_pre = Some(t);
            self.tr(|| format!("PRE bank {b}"));
        }
    }

    fn all_idle_check(&mut self, t: u64, what: &str) {
        self.apply_ap(t);
        let trp = self.clk(self.t.trp);
        for b in 0..self.banks.len() {
            let bk = self.banks[b].clone();
            if bk.open {
                self.v(Rule::STATE, t, format!("{what} with bank {b} open"));
                return;
            }
            self.gap(
                Rule::tRP,
                bk.t_pre,
                t,
                trp,
                &format!("{what} after PRECHARGE"),
            );
        }
        self.gap(
            Rule::tRP,
            self.pre_all_t,
            t,
            trp,
            &format!("{what} after PRECHARGE ALL"),
        );
        if self.bursts_in_progress() {
            self.v(
                Rule::STATE,
                t,
                format!("{what} while a burst is in progress"),
            );
        }
    }

    fn exec_aref(&mut self, t: u64) {
        let was_done = self.init == Stage::Done;
        if !self.init_gate(t, Cmd::Aref, false, None) {
            return;
        }
        self.gate(t, Cmd::Aref);
        self.all_idle_check(t, "AUTO REFRESH");
        if was_done
            && let Some(r) = self.last_aref
            && t > r + self.t.trefc
            && !self.overdue_reported
        {
            let trefc = self.t.trefc;
            self.v(
                Rule::tREFC,
                t,
                format!(
                    "{} ps between AUTO REFRESH commands, tREFC = {trefc} ps",
                    t - r
                ),
            );
        }
        self.last_aref = Some(t);
        self.refresh_ref = Some(t);
        self.overdue_reported = false;
        self.tr(|| "AREF".into());
    }

    fn exec_mrs(&mut self, p: Pending, a7_0: u8) {
        let t = p.t1;
        let op = command::opcode(p.c1, a7_0);
        let sel = p.c1.ba;
        let reg = Reg::from_ba(sel);
        if !self.init_gate(t, Cmd::Mrs, false, reg) {
            return;
        }
        self.gate(t, Cmd::Mrs);
        self.all_idle_check(t, "MODE REGISTER SET");
        self.last_mrs = Some(t);
        let Some(reg) = reg else {
            self.v(Rule::MR_select, t, format!("MRS with BA2:BA0 = {sel:03b}"));
            return;
        };
        self.mrs_checks(t, reg, op);
        let mut op = op;
        match reg {
            Reg::Mr => {
                if op & (1 << 8) != 0 {
                    // DLL reset (self-clearing)
                    if self.mr.dll_enabled() {
                        self.dll_ready_at = t + self.clk(self.t.tdl);
                    }
                    op &= !(1 << 8);
                }
            }
            Reg::Emr => {
                let was = self.mr.dll_enabled();
                let now = op >> 7 & 1 == 0;
                if now && !was {
                    self.dll_ready_at = t + self.clk(self.t.tdl);
                }
                if !now {
                    self.dll_ready_at = 0;
                }
                let vid = op >> 11 & 1 == 1;
                self.id_drive = vid;
            }
            Reg::Emr3 => {
                if op & (1 << 8) != 0 {
                    // parity reset (self-clearing): clear the first-error latch
                    self.perr_latched = false;
                    op &= !(1 << 8);
                }
            }
            Reg::Emr2 => {}
        }
        self.mr.set(reg, op);
        self.tr(|| format!("MRS {} {op:#06x}", reg.name()));
    }

    fn mrs_checks(&mut self, t: u64, reg: Reg, op: u16) {
        let tck = self.cur_tck;
        if op >> 12 & 1 == 1 {
            self.v(
                Rule::MR_reserved,
                t,
                format!("{} A12 (RFU) is 1", reg.name()),
            );
        }
        match reg {
            Reg::Mr => {
                let m = ModeRegisters { mr: op, ..self.mr };
                let cl = m.cl();
                let min = cl_min(TAA_PS, tck);
                if cl < min {
                    self.v(
                        Rule::MR_cl,
                        t,
                        format!("CL {cl} below CL(min) {min} of the bin at tCK {tck} ps"),
                    );
                }
                match m.wl() {
                    None => self.v(Rule::MR_wl, t, "WL code 000 is reserved".into()),
                    Some(wl) => {
                        let need = if wl <= 2 {
                            self.t.twl_small
                        } else if wl >= 6 {
                            self.t.twl_big
                        } else {
                            0
                        };
                        if wl as u64 * tck < need {
                            self.v(
                                Rule::tWL,
                                t,
                                format!("WL {wl} x tCK = {} ps below {need} ps", wl as u64 * tck),
                            );
                        }
                    }
                }
                let wr = m.wr();
                if wr < self.t.twr {
                    let tw = self.t.twr;
                    self.v(Rule::MR_wr, t, format!("WR {wr} below RU(tWR/tCK) = {tw}"));
                }
            }
            Reg::Emr => {
                let m = ModeRegisters { emr: op, ..self.mr };
                if m.driver() & 1 == 1 {
                    self.v(
                        Rule::MR_reserved,
                        t,
                        format!("EMR driver code {:02b} is reserved", m.driver()),
                    );
                }
                if m.preamble().is_none() {
                    self.v(
                        Rule::MR_reserved,
                        t,
                        format!("EMR preamble code {:03b} is RFU", m.preamble_code()),
                    );
                }
                if self.mr.lpterm() && !matches!(m.dq_term(), 2 | 3) {
                    self.v(
                        Rule::MR_lpterm,
                        t,
                        "DQ termination changed away from ZQ/4 or ZQ/2 while LPTERM is enabled"
                            .into(),
                    );
                }
            }
            Reg::Emr2 => {
                let m = ModeRegisters {
                    emr2: op,
                    ..self.mr
                };
                let ras = m.ras();
                let need = self.t.tras;
                if ras != 0 && ras < need {
                    self.v(
                        Rule::MR_ras,
                        t,
                        format!("RAS {ras} below RU(tRAS/tCK) = {need}"),
                    );
                }
            }
            Reg::Emr3 => {
                if op & 0x1f != 0 {
                    self.v(
                        Rule::MR_reserved,
                        t,
                        format!("EMR3 A4:A0 (RFU) = {:#x}", op & 0x1f),
                    );
                }
                let m = ModeRegisters {
                    emr3: op,
                    ..self.mr
                };
                if m.lpterm() && !matches!(self.mr.dq_term(), 2 | 3) {
                    self.v(
                        Rule::MR_lpterm,
                        t,
                        "LPTERM enabled while DQ termination is not ZQ/2 or ZQ/4".into(),
                    );
                }
            }
        }
    }

    fn vid_busy(&self) -> bool {
        self.id_drive
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // termination (s8.3, s8.4): bus snooping windows and the termination state
    // ------------------------------------------------------------------------------------------------------------------------
    fn snoop(&mut self, edge: u64) {
        // READ or DATA TERMINATOR DISABLE at edge_no: the DQ / RDQS termination is off from CL - 1 for BL + 2 half clocks
        let cl = self.mr.cl() as u64;
        let from = edge + 2 * (cl - 1);
        self.odt_off.push((from, from + BL as u64 + 2));
    }

    fn rtt_state(&self) -> (u16, u16, u16, u16) {
        let rq = self.cfg.opt.rq_ohm;
        let term = self.mr.dq_term();
        let lp = self.mr.lpterm();
        let ca_val = match self.term_code {
            0 => 60,
            1 => 120,
            2 => 240,
            _ => 0,
        };
        let ca = if term == 0 || lp || self.pwr == Pwr::SelfRefresh {
            0
        } else {
            ca_val
        };
        let dq_val = match term {
            2 => rq / 4,
            3 => rq / 2,
            _ => 0,
        };
        let snooped = term == 3
            && self
                .odt_off
                .iter()
                .any(|(a, b)| self.edge_no >= *a && self.edge_no < *b);
        let driving = self.out.dq_oe != 0 || self.out.rdqs_oe != 0;
        let (dq, rdqs) = if lp || snooped || driving || self.pwr == Pwr::SelfRefresh {
            (0, 0)
        } else {
            (dq_val, dq_val)
        };
        let wdqs = if self.pwr == Pwr::SelfRefresh {
            0
        } else {
            dq_val
        };
        (ca, dq, rdqs, wdqs)
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // outputs at every CK edge
    // ------------------------------------------------------------------------------------------------------------------------
    fn dbi_encode(&mut self, lane: usize, byte: Bits, first: bool) -> (Bits, Bits) {
        // returns (transmitted byte, DM flag)
        if !self.mr.read_dbi() {
            return (byte, Bits::known(0));
        }
        if byte.unk & 0xff != 0 {
            self.prev_tx[lane] = Bits::known(0xff);
            return (byte, Bits::x(1));
        }
        if first {
            self.prev_tx[lane] = Bits::known(0xff);
        }
        let prev = if self.mr.dbi_ac() {
            self.prev_tx[lane].val & 0xff
        } else {
            0xff
        };
        let diff = ((byte.val ^ prev) & 0xff).count_ones();
        let inv = diff > 4;
        let tx = if inv {
            Bits::known(!byte.val & 0xff)
        } else {
            Bits::known(byte.val & 0xff)
        };
        self.prev_tx[lane] = tx;
        (tx, Bits::bit(inv))
    }

    fn drive(&mut self, _t: u64) {
        let e = self.edge_no;
        let mut dq = Bits::known(0);
        let mut dq_oe = 0u32;
        let mut dm = Bits::known(0);
        let mut dm_oe = 0u32;
        let mut rdqs = Bits::known(0);
        let mut rdqs_oe = 0u32;
        let in_low_power = self.pwr != Pwr::Active;
        let mut beat_now: Option<(u64, [Bits; 8])> = None;
        let mut x_conflict_dq = 0u32;
        let mut rdqs_val: Option<bool> = None;
        let mut rdqs_conflict = false;
        let mut data_beats = 0;
        let reads = std::mem::take(&mut self.reads);
        for r in &reads {
            let k = e as i64 - r.e0 as i64;
            let pre = -2 * r.rpre as i64;
            let mut strobe: Option<bool> = None;
            if k >= pre && k < 0 {
                strobe = Some(k.rem_euclid(2) == 0);
            } else if (0..8).contains(&k) {
                strobe = Some(k % 2 == 0);
                data_beats += 1;
                let beat = r.data[k as usize];
                let first = k == 0 && self.last_beat_edge != Some(e.wrapping_sub(1));
                // per lane DBI
                let mut tx = Bits::known(0);
                for lane in 0..4usize {
                    let byte = Bits::new(
                        (beat.val >> (8 * lane)) & 0xff,
                        (beat.unk >> (8 * lane)) & 0xff,
                    );
                    let (b, flag) = self.dbi_encode(lane, byte, first);
                    tx.val |= b.val << (8 * lane);
                    tx.unk |= b.unk << (8 * lane);
                    if self.mr.read_dbi() {
                        let fl = if flag.unk & 1 == 1 {
                            (true, true)
                        } else {
                            (flag.val & 1 == 1, false)
                        };
                        dm.val |= (fl.0 as u32) << lane;
                        dm.unk |= (fl.1 as u32) << lane;
                        dm_oe |= 1 << lane;
                    }
                }
                if dq_oe != 0 {
                    // two bursts drive the bus at once (the spacing rule fires at the command): the overlap is unknown
                    x_conflict_dq = u32::MAX;
                }
                dq = tx;
                dq_oe = u32::MAX;
                beat_now = Some((e, r.data));
                self.last_beat_edge = Some(e);
            } else if k == 8 {
                strobe = Some(true);
            }
            if let Some(s) = strobe {
                match rdqs_val {
                    None => rdqs_val = Some(s),
                    Some(v) if v != s => rdqs_conflict = true,
                    _ => {}
                }
            }
        }
        let _ = (beat_now, data_beats);
        self.reads = reads;
        self.reads.retain(|r| e < r.e0 + 9);
        if let Some(v) = rdqs_val {
            rdqs_oe = 0xf;
            rdqs = if rdqs_conflict {
                Bits::x(4)
            } else {
                Bits::known(if v { 0xf } else { 0 })
            };
        }
        dq.unk |= x_conflict_dq;
        // vendor ID / PERR_INFO on DQ
        if self.id_drive && !in_low_power && dq_oe == 0 {
            if self.mr.info() == 1 {
                dq = Bits::known(self.perr_info);
                dq_oe = u32::MAX;
            } else if self.mr.info() == 0 {
                dq = Bits::known(
                    (self.cfg.opt.vendor_id as u32 & 0xf)
                        | ((self.cfg.opt.revision as u32 & 0xf) << 4),
                );
                dq_oe = 0xff;
            }
        }
        // PERR#
        self.perr_edges.retain(|x| *x >= e);
        let perr_low = self.perr_edges.contains(&e);
        self.odt_off.retain(|(_, b)| e < *b + 2);
        let (ca, dqt, rdt, wdt) = self.rtt_state();
        self.out = PinsOut {
            dq,
            dq_oe,
            dm,
            dm_oe,
            rdqs,
            rdqs_oe,
            perr_n: Bits::known(0),
            perr_oe: perr_low,
            sout: self.out.sout,
            sout_oe: self.out.sout_oe,
            rtt_ca: ca,
            rtt_dq: dqt,
            rtt_rdqs: rdt,
            rtt_wdqs: wdt,
        };
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // write data path: WDQS edges
    // ------------------------------------------------------------------------------------------------------------------------
    fn wdqs_logic(&mut self, t: u64, p: &PinsIn) {
        for lane in 0..4usize {
            let lv = p.wdqs.get(lane as u32);
            let old = self.wdqs_lvl[lane];
            if let (Some(o), Some(n)) = (old, lv)
                && o != n
            {
                self.wdqs_edge(t, lane, n, p);
            }
            if lv.is_some() {
                self.wdqs_lvl[lane] = lv;
            }
        }
    }

    fn wdqs_edge(&mut self, t: u64, lane: usize, rising: bool, p: &PinsIn) {
        if self.pwr != Pwr::Active || self.init != Stage::Done {
            return;
        }
        let tck = self.cur_tck;
        if !rising {
            self.wfalls[lane].push_back(t);
            while self.wfalls[lane].len() > 16 {
                self.wfalls[lane].pop_front();
            }
        }
        // postamble of a finished burst in this lane
        for bi in 0..self.writes.len() {
            if let Some((e7, deadline)) = self.writes[bi].lane[lane].post
                && rising
            {
                let _ = deadline;
                let centre = e7 + tck / 2;
                let half = self.t.tdqss;
                if t + half < centre || t > centre + half {
                    self.v(Rule::tWPST, t, format!("lane {lane} WDQS postamble rising edge {} ps after the last data edge, expected {} +- {half} ps", t - e7, tck / 2));
                }
                self.writes[bi].lane[lane].post = None;
            }
        }
        // find the burst this edge belongs to
        let mut target: Option<(usize, u8)> = None;
        for (bi, b) in self.writes.iter().enumerate() {
            let l = &b.lane[lane];
            if l.beat >= 1 && l.beat < 8 && !l.missing {
                target = Some((bi, l.beat));
                break;
            }
        }
        if target.is_none() && rising {
            for (bi, b) in self.writes.iter().enumerate() {
                let l = &b.lane[lane];
                if l.beat == 0 && !l.missing && t + tck / 2 >= b.d0 && t <= b.d0 + tck / 2 {
                    target = Some((bi, 0));
                    break;
                }
            }
        }
        let Some((bi, beat)) = target else {
            return;
        };
        let expect_rise = beat % 2 == 0;
        if expect_rise != rising {
            return;
        }
        if beat == 0 {
            self.first_edge(bi, lane, t);
        } else {
            // pulse widths between consecutive edges of the burst
            if let Some(le) = self.writes[bi].lane[lane].last_edge {
                let w = t - le;
                if rising {
                    let m = self.t.tdqsl_min;
                    if w < m {
                        self.v(
                            Rule::tDQSL,
                            t,
                            format!("lane {lane} WDQS low for {w} ps, min {m} ps"),
                        );
                    }
                } else {
                    let m = self.t.tdqsh_min;
                    if w < m {
                        self.v(
                            Rule::tDQSH,
                            t,
                            format!("lane {lane} WDQS high for {w} ps, min {m} ps"),
                        );
                    }
                }
            }
            if !rising {
                // tDSS / tDSH: a falling WDQS edge close to a CK rising edge
                if let Some(r) = self.t_rise {
                    let hold = t.saturating_sub(r);
                    let setup = (r + tck).saturating_sub(t);
                    let (m1, m2) = (self.t.tdsh, self.t.tdss);
                    if hold < m1 {
                        self.v(
                            Rule::tDSH,
                            t,
                            format!(
                                "lane {lane} WDQS fell {hold} ps after CK rose, tDSH = {m1} ps"
                            ),
                        );
                    } else if setup < m2 {
                        self.v(
                            Rule::tDSS,
                            t,
                            format!(
                                "lane {lane} WDQS fell {setup} ps before CK rises, tDSS = {m2} ps"
                            ),
                        );
                    }
                }
            }
        }
        self.capture(bi, lane, beat, t, p);
        let l = &mut self.writes[bi].lane[lane];
        l.last_edge = Some(t);
        l.beat += 1;
        if l.beat == 8 {
            l.post = Some((t, t + tck / 2 + self.t.tdqss));
        }
        self.retire_writes();
    }

    fn first_edge(&mut self, bi: usize, lane: usize, t: u64) {
        let tck = self.cur_tck;
        let d0 = self.writes[bi].d0;
        let half = self.t.tdqss;
        if t + half < d0 || t > d0 + half {
            let off = t as i64 - d0 as i64;
            self.v(Rule::tDQSS, t, format!("lane {lane} first WDQS rising edge {off} ps from the nominal, window +-{half} ps"));
            self.writes[bi].corrupt = true;
        }
        // tWPRE: at least WPRE falling edges in the preamble window
        let wpre = self.writes[bi].wpre as u64;
        let start = t.saturating_sub(wpre * tck + tck / 4);
        let n = self.wfalls[lane]
            .iter()
            .filter(|f| **f >= start && **f < t)
            .count() as u64;
        if n < wpre {
            self.v(
                Rule::tWPRE,
                t,
                format!("lane {lane} write preamble has {n} cycle(s), {wpre} programmed"),
            );
            self.writes[bi].corrupt = true;
        }
    }

    fn capture(&mut self, bi: usize, lane: usize, beat: u8, t: u64, p: &PinsIn) {
        let b = &self.writes[bi];
        let addr = Addr {
            bank: b.bank,
            row: b.row,
            col: b.col + beat as u32,
        };
        let corrupt = b.corrupt;
        let lane_mask = 0xffu32 << (8 * lane);
        let dq = p.dq.masked(lane_mask);
        let dm = p.dm.get(lane as u32);
        let wdbi = self.mr.write_dbi();
        let flag = if wdbi {
            p.rdqs.get(lane as u32)
        } else {
            Some(false)
        };
        // setup: pins that changed within tDS before the edge are unreliable
        let tds = self.t.tds;
        let mut bad = 0u32;
        for i in 0..8 {
            let bit = 8 * lane + i;
            if let Some(l) = self.tr_dq[bit].last
                && l + tds > t
                && l <= t
            {
                bad |= 1 << bit;
            }
        }
        let dm_late = self.tr_dm[lane]
            .last
            .map(|l| l + tds > t && l <= t)
            .unwrap_or(false);
        let flag_late = wdbi
            && self.tr_rdqs[lane]
                .last
                .map(|l| l + tds > t && l <= t)
                .unwrap_or(false);
        if bad != 0 || dm_late || flag_late {
            self.v(
                Rule::tDS,
                t,
                format!(
                    "lane {lane} DQ / DM / DBI changed within tDS = {tds} ps before the WDQS edge"
                ),
            );
        }
        let mut unknown = false;
        if dq.unk != 0 || flag.is_none() || dm.is_none() {
            unknown = true;
            self.v(
                Rule::X_data,
                t,
                format!("lane {lane} beat {beat}: DQ / DM / DBI unknown at the WDQS edge"),
            );
        }
        // parity (s12.2): even parity of the selected byte on every beat
        if self.mr.parity_enable() && self.mr.parity_mask() as usize == lane && dq.unk == 0 {
            let par = (dq.val >> (8 * lane) & 0xff).count_ones() & 1;
            if par == 1 {
                self.perr_edges.push(self.edge_no + 2 * self.t.tpd as u64);
                if !self.perr_latched {
                    self.perr_latched = true;
                    self.perr_info = p.dq.val;
                }
            }
        }
        let mut val = dq.val;
        if flag == Some(true) {
            val ^= lane_mask;
        }
        let mut unk = dq.unk | bad;
        if flag_late {
            unk |= lane_mask;
        }
        if flag.is_none() {
            unk |= lane_mask;
        }
        if corrupt {
            unk |= lane_mask;
        }
        let write_mask = match dm {
            Some(false) => lane_mask,
            Some(true) => 0,
            None => lane_mask,
        };
        if dm.is_none() {
            unk |= lane_mask;
        }
        let _ = unknown;
        let mask = write_mask;
        if mask != 0 {
            self.mem.write(addr, Bits::new(val, unk), mask);
        }
        self.writes[bi].lane[lane].cap = Cap {
            t,
            addr: Some(addr),
            mask: if corrupt || dm_late { 0 } else { mask },
        };
    }

    fn retire_writes(&mut self) {
        self.writes.retain(|b| {
            !b.lane
                .iter()
                .all(|l| l.missing || (l.beat >= 8 && l.post.is_none()))
        });
    }

    /// Missing strobes and postambles (called on every evaluation).
    fn deadlines(&mut self, t: u64) {
        if self.writes.is_empty() {
            return;
        }
        let tck = self.cur_tck;
        for bi in 0..self.writes.len() {
            for lane in 0..4usize {
                let (beat, missing, last, post) = {
                    let l = &self.writes[bi].lane[lane];
                    (l.beat, l.missing, l.last_edge, l.post)
                };
                let d0 = self.writes[bi].d0;
                if beat == 0 && !missing && t > d0 + tck / 2 {
                    self.v(Rule::tDQSS, t, format!("lane {lane}: no WDQS rising edge within half a clock of the nominal first edge"));
                    let (bk, row, col) = (
                        self.writes[bi].bank,
                        self.writes[bi].row,
                        self.writes[bi].col,
                    );
                    for k in 0..8 {
                        self.mem.poison(
                            Addr {
                                bank: bk,
                                row,
                                col: col + k,
                            },
                            0xffu32 << (8 * lane),
                        );
                    }
                    self.writes[bi].lane[lane].missing = true;
                } else if (1..8).contains(&beat)
                    && !missing
                    && let Some(le) = last
                    && t > le + tck
                {
                    self.v(
                        Rule::X_data,
                        t,
                        format!("lane {lane}: WDQS stopped after beat {}", beat - 1),
                    );
                    let (bk, row, col) = (
                        self.writes[bi].bank,
                        self.writes[bi].row,
                        self.writes[bi].col,
                    );
                    for k in beat as u32..8 {
                        self.mem.poison(
                            Addr {
                                bank: bk,
                                row,
                                col: col + k,
                            },
                            0xffu32 << (8 * lane),
                        );
                    }
                    self.writes[bi].lane[lane].missing = true;
                }
                if let Some((e7, dl)) = post
                    && t > dl
                {
                    self.v(Rule::tWPST, t, format!("lane {lane}: no WDQS postamble rising edge after the last data edge at {e7}"));
                    self.writes[bi].lane[lane].post = None;
                }
            }
        }
        self.retire_writes();
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // boundary scan (s12.3)
    // ------------------------------------------------------------------------------------------------------------------------
    /// Returns true while SEN is high (the device is in scan mode and executes no command).
    fn scan_logic(&mut self, t: u64, p: &PinsIn) -> bool {
        let sen = p.sen.level();
        let prev_sen = self.last.as_ref().and_then(|(_, q)| q.sen.level());
        if sen == Some(true) && prev_sen != Some(true) {
            self.scan.on = true;
            self.scan.sen_rise = Some(t);
            self.scan.sck_rise = None;
            self.scan.prev_sck_rise = None;
            self.scan.first_edge_done = false;
            self.scan.pin_chg = None;
            self.scan.capture_t = None;
            self.scan.pos = 0;
            self.scan.sout = Bits::known(0);
        }
        if sen != Some(true) {
            if self.scan.on {
                // leaving scan mode: tSEH after the last scan clock
                if let Some(l) = self.scan.sck_rise
                    && t < l + self.t.tseh
                {
                    let tseh = self.t.tseh;
                    self.v(
                        Rule::tSEH,
                        t,
                        format!(
                            "SEN fell {} ps after the last scan clock, tSEH = {tseh} ps",
                            t - l
                        ),
                    );
                }
                self.scan.on = false;
                self.out.sout_oe = false;
                // the pins return to their normal meaning
            }
            return false;
        }
        // scan mode: SCK = CS#, SSH = RESET, SOE# = MF, SOUT = WDQS0
        let sck = p.cs_n.level();
        let prev_sck = self.last.as_ref().and_then(|(_, q)| q.cs_n.level());
        if p.reset.level() != self.last.as_ref().and_then(|(_, q)| q.reset.level()) {
            self.scan.ssh.touch(t);
        }
        if p.mf.level() != self.last.as_ref().and_then(|(_, q)| q.mf.level()) {
            self.scan.soe.touch(t);
        }
        // tSCH: SSH / SOE# must hold after the scan clock rises
        if let Some(r) = self.scan.sck_rise
            && t > r
        {
            for (tr, name) in [(self.scan.ssh, "SSH"), (self.scan.soe, "SOE#")] {
                if tr.last == Some(t) && t < r + self.t.tsch {
                    let tsch = self.t.tsch;
                    self.v(
                        Rule::tSCH,
                        t,
                        format!(
                            "{name} changed {} ps after the scan clock, tSCH = {tsch} ps",
                            t - r
                        ),
                    );
                }
            }
        }
        if prev_sck == Some(false) && sck == Some(true) {
            // scan clock rising edge
            if let Some(s) = self.scan.sen_rise
                && t < s + self.t.tses
            {
                let tses = self.t.tses;
                self.v(
                    Rule::tSES,
                    t,
                    format!("scan clock {} ps after SEN rose, tSES = {tses} ps", t - s),
                );
            }
            if let Some(r) = self.scan.sck_rise
                && t < r + self.t.tsck
            {
                let tsck = self.t.tsck;
                self.v(
                    Rule::tSCK,
                    t,
                    format!("scan clock period {} ps, tSCK = {tsck} ps", t - r),
                );
            }
            for (tr, name) in [(self.scan.ssh, "SSH"), (self.scan.soe, "SOE#")] {
                if let Some(l) = tr.last
                    && l <= t
                    && l + self.t.tscs > t
                    && self.scan.sck_rise.map(|r| l > r).unwrap_or(true)
                    && l != t
                {
                    let tscs = self.t.tscs;
                    self.v(
                        Rule::tSCS,
                        t,
                        format!(
                            "{name} changed {} ps before the scan clock, tSCS = {tscs} ps",
                            t - l
                        ),
                    );
                }
            }
            self.scan.prev_sck_rise = self.scan.sck_rise;
            self.scan.sck_rise = Some(t);
            let ssh = p.reset.level();
            if ssh == Some(false) {
                // capture the pins under test (tSDS / tSDH: pins stable around the edge)
                let mut chain = [false; 61];
                for (i, (kind, idx)) in SCAN_ORDER.iter().enumerate() {
                    let lv = match kind {
                        'A' => p.a.get(*idx as u32),
                        'Q' => p.dq.get(*idx as u32),
                        'M' => p.dm.get(*idx as u32),
                        'R' => p.rdqs.get(*idx as u32),
                        'W' => p.wdqs.get(*idx as u32),
                        'C' => p.ck.level(),
                        'K' => p.ck_n.level(),
                        'E' => p.cke_n.level(),
                        'S' => p.ras_n.level(),
                        'T' => p.cas_n.level(),
                        'U' => p.we_n.level(),
                        'H' => p.rfm.level(),
                        _ => Some(false),
                    };
                    chain[i] = lv.unwrap_or(false);
                }
                // tSDS: the pins under test must be stable for tSDS before the capture clock
                if let Some(l) = self.scan.pin_chg
                    && l <= t
                    && l + self.t.tsds > t
                {
                    let tsds = self.t.tsds;
                    self.v(Rule::tSDS, t, format!("a pin under test changed {} ps before the capture clock, tSDS = {tsds} ps", t - l));
                }
                self.scan.capture_t = Some(t);
                self.scan.chain = chain.to_vec();
                self.scan.pos = 0;
            } else if ssh == Some(true) {
                // shift: SOUT = the bit at the head of the chain; zeros after bit 61
                let bit = self.scan.chain.get(self.scan.pos).copied().unwrap_or(false);
                self.scan.pos += 1;
                self.scan.sout = Bits::bit(bit);
            }
        }
        // tSDH: the pins under test must hold after the capture clock
        if let Some((_, q)) = self.last.as_ref()
            && chain_pins_differ(p, q)
        {
            if let Some(r) = self.scan.capture_t
                && t > r
                && t < r + self.t.tsdh
            {
                let tsdh = self.t.tsdh;
                self.v(
                    Rule::tSDH,
                    t,
                    format!(
                        "a pin under test changed {} ps after the capture clock, tSDH = {tsdh} ps",
                        t - r
                    ),
                );
                self.scan.capture_t = None;
            }
            self.scan.pin_chg = Some(t);
        }
        // SOUT on WDQS0 when SOE# (MF) is low
        self.out.sout = self.scan.sout;
        self.out.sout_oe = p.mf.level() == Some(false);
        true
    }
}
