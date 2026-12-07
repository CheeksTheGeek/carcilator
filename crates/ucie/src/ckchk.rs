// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The checker side of the Advanced Package clock / track / Valid repair (UCIe 4.0 4.5.3.3.3 MBINIT.REPAIRCLK, 4.5.3.3.4 MBINIT.REPAIRVAL, rules UC-CR1 .. UC-CR7).
//!
//! `CkTrack` follows ONE module as the Transmitter of the rounds. It watches the pins the module drives (the pattern, which pins are driven, how many iterations), applies the
//! declared channel defects to them to see what the partner's Receivers saw (its own detector, 16 consecutive iterations), reads the partner's `result resp` logs and the module's
//! next messages ({apply repair req}, {check repair init req}, {done req}, TRAINERROR entry) as the decisions the module took, builds a `ckrepair::ClockTrace` /
//! `ValidTrace` from that and lets the decision layer judge it. The checker does not look into the model: only pins and sideband messages.

use crate::ckrepair::{self, ClockTrace, ITERS, Log, Pin, Plan, ROUNDS, Remap, ValPlan, ValidTrace};
use crate::pins::{Dir, Level};
use crate::rules::Rule;

/// Burst / iteration detector of the clock repair pattern on one pin: an iteration is 32 edges (16 cycles); a burst is closed by 4 UI of silence.
#[derive(Clone, Debug)]
struct Det {
    prev: Level,
    edges: u32,
    last_edge: u64,
    run: u32,
    best: u32,
    good: u32,
    bad: u32,
    /// First tick (from the first edge of the round) at which the pin was driven (known).
    known_t: Option<u64>,
    /// End of the previous burst (its last edge), when there was one: the 8 cycles low (16 UI) between two iterations are checked at the next burst's first edge.
    prev_end: Option<u64>,
}

impl Det {
    fn new() -> Det {
        Det { prev: Level::Z, edges: 0, last_edge: 0, run: 0, best: 0, good: 0, bad: 0, known_t: None, prev_end: None }
    }

    fn clear(&mut self) {
        *self = Det { prev: self.prev, ..Det::new() };
    }

    fn close(&mut self) {
        if self.edges == 32 {
            self.run += 1;
            self.best = self.best.max(self.run);
            self.good += 1;
        } else {
            self.run = 0;
            self.bad += 1;
        }
        self.edges = 0;
        self.prev_end = Some(self.last_edge);
    }

    /// Feed one tick; returns true on an edge.
    fn feed(&mut self, t: u64, l: Level, u: u64) -> bool {
        let edge = l.known() && self.prev.known() && l != self.prev;
        if edge {
            if self.edges == 0
                && let Some(e) = self.prev_end
                && t < e + 16 * u
            {
                // fewer than 8 cycles low between two iterations (4.5.3.3.3 step 2)
                self.bad += 1;
            }
            self.edges += 1;
            self.last_edge = t;
        } else if self.edges > 0 && t > self.last_edge + 4 * u {
            self.close();
        }
        self.prev = l;
        edge
    }

    fn flush(&mut self) {
        if self.edges > 0 {
            self.close();
        }
    }

    /// Iterations sent; a malformed burst makes the count wrong on purpose.
    fn iters(&self) -> u32 {
        self.good + if self.bad > 0 { 1000 } else { 0 }
    }
}

/// VALTRAIN detector on one Valid pin, sampled at the edges of the forwarded clock (four 1s, four 0s: one iteration per 8 samples).
#[derive(Clone, Debug, Default)]
struct VDet {
    hist: u8,
    n: u32,
    run: u32,
    best: u32,
    good: u32,
    known_t: Option<u64>,
}

impl VDet {
    fn sample(&mut self, l: Level) {
        if !l.known() {
            return;
        }
        self.hist = (self.hist << 1) | u8::from(l.is_hi());
        self.n += 1;
        if self.n >= 8 && self.n % 8 == 0 {
            if self.hist == 0b1111_0000 {
                self.run += 1;
                self.best = self.best.max(self.run);
                self.good += 1;
            } else {
                self.run = 0;
            }
        }
        if self.hist == 0b1111_0000 && self.n % 8 != 0 {
            self.n = 0;
            self.run = 0;
        }
    }
}

/// One finished pattern round: pins driven during the pattern and the iterations, what the Receivers saw (longest runs, logical pins in `ROUNDS` order), the log in the response.
#[derive(Clone, Debug, Default)]
struct Rec {
    driven: Vec<Pin>,
    iters: u32,
    runs: [u32; 4],
    logged: Option<u16>,
    /// The module's verdict after a check round: it went on (true) or took the TRAINERROR exit (false).
    went_on: Option<bool>,
    /// Physical pin that was driven (check rounds).
    phys: Option<Pin>,
}

#[derive(Clone, Debug, Default)]
struct VRec {
    driven: (bool, bool),
    iters: u32,
    runs: (u32, u32),
    logged: Option<u16>,
    went_on: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Idle,
    Clk,
    Val,
}

/// Defects the checker applies to the pins of one direction to see the Receiver's view.
pub use crate::pindef::PinDefects;

#[derive(Clone, Debug)]
pub struct CkTrack {
    mode: Mode,
    /// The module entered MBINIT.REPAIRCLK (an Advanced Package flow is being tracked).
    pub run: bool,
    /// The repair the module announced ({apply repair req}) and the Valid repair.
    bad: Option<Pin>,
    pub remap: Remap,
    pub val_rep: bool,
    tx: [Det; 4],
    rx: [Det; 4],
    win_first: Option<u64>,
    last_edge_any: u64,
    txv: [VDet; 2],
    rxv: [VDet; 2],
    tx_clk_prev: (Level, Level),
    rx_clk_prev: (Level, Level),
    plan_rounds: Vec<Rec>,
    check_rounds: Vec<Rec>,
    vrounds: Vec<VRec>,
    /// A decision-carrying message after the last round was seen: the module's observed plan.
    plan_after: Option<Plan>,
    vplan_after: Option<ValPlan>,
    done: bool,
    vdone: bool,
    /// The partner's repair (what this module's Receiver applied), for the register.
    pub rx_enc: Option<u8>,
    pub rx_val_rep: bool,
    tx_failed: bool,
    val_failed: bool,
}

impl Default for CkTrack {
    fn default() -> CkTrack {
        CkTrack::new()
    }
}

fn pin_of(d: &Dir, p: Pin) -> Level {
    match p {
        Pin::Ckp => d.ckp,
        Pin::Ckn => d.ckn,
        Pin::Rdck => d.rdck,
        Pin::Trk => d.trk,
    }
}

impl CkTrack {
    pub fn new() -> CkTrack {
        CkTrack {
            mode: Mode::Idle,
            run: false,
            bad: None,
            remap: Remap::NORMAL,
            val_rep: false,
            tx: std::array::from_fn(|_| Det::new()),
            rx: std::array::from_fn(|_| Det::new()),
            win_first: None,
            last_edge_any: 0,
            txv: Default::default(),
            rxv: Default::default(),
            tx_clk_prev: (Level::Z, Level::Z),
            rx_clk_prev: (Level::Z, Level::Z),
            plan_rounds: Vec::new(),
            check_rounds: Vec::new(),
            vrounds: Vec::new(),
            plan_after: None,
            vplan_after: None,
            done: false,
            vdone: false,
            rx_enc: None,
            rx_val_rep: false,
            tx_failed: false,
            val_failed: false,
        }
    }

    /// The module entered MBINIT.REPAIRCLK: a new flow (earlier repairs are gone, they were made in an earlier pass of MBINIT).
    pub fn begin(&mut self) {
        // what the partner applied to this module's Receiver may already have arrived (the partner runs ahead of this module's state)
        let (e, v) = (self.rx_enc, self.rx_val_rep);
        *self = CkTrack::new();
        (self.rx_enc, self.rx_val_rep) = (e, v);
        self.run = true;
    }

    /// Pins as the logical lanes (the module's Transmitter / the partner's Receiver after the announced repair).
    pub fn unmap_dir(&self, d: &Dir) -> Dir {
        let mut o = *d;
        if self.remap != Remap::NORMAL {
            (o.ckp, o.ckn, o.trk, o.rdck) = (pin_of(d, self.remap.ckp), pin_of(d, self.remap.ckn), pin_of(d, self.remap.trk), Level::Z);
        }
        if self.val_rep {
            (o.vld, o.rdvld) = (d.rdvld, Level::Z);
        }
        o
    }

    fn clock_only(&self, d: &Dir) -> Dir {
        let mut o = *d;
        if self.remap != Remap::NORMAL {
            (o.ckp, o.ckn) = (pin_of(d, self.remap.ckp), pin_of(d, self.remap.ckn));
        }
        o
    }

    /// One tick: the pins the module drives (`tx`, physical) and what the partner's Receivers see (`rx`, the same after the channel defects).
    pub fn tick(&mut self, t: u64, u: u64, tx: &Dir, rx: &Dir) {
        match self.mode {
            Mode::Idle => {
                // keep the previous levels current so that the first edge of the next round is seen as an edge
                let rxl = self.unmap_dir(rx);
                for p in ROUNDS {
                    self.tx[p.idx()].prev = pin_of(tx, p);
                    self.rx[p.idx()].prev = pin_of(&rxl, p);
                }
            }
            Mode::Clk => {
                let rxl = self.unmap_dir(rx);
                for p in ROUNDS {
                    let i = p.idx();
                    if self.tx[i].feed(t, pin_of(tx, p), u) {
                        self.win_first.get_or_insert(t);
                        self.last_edge_any = t;
                    }
                    if self.win_first.is_some() && pin_of(tx, p).known() && self.tx[i].known_t.is_none() {
                        self.tx[i].known_t = Some(t);
                    }
                    self.rx[i].feed(t, pin_of(&rxl, p), u);
                }
            }
            Mode::Val => {
                let (txc, rxc) = (self.clock_only(tx), self.clock_only(rx));
                let rxl = self.unmap_dir(rx);
                let edge = |c: (Level, Level), d: &Dir| d.ckp.known() && c.0.known() && d.ckp != c.0 && d.ckn.known() && d.ckn != d.ckp;
                if edge(self.tx_clk_prev, &txc) {
                    self.txv[0].sample(tx.vld);
                    self.txv[1].sample(tx.rdvld);
                }
                if edge(self.rx_clk_prev, &rxc) {
                    self.rxv[0].sample(rxl.vld);
                    self.rxv[1].sample(rxl.rdvld);
                }
                self.tx_clk_prev = (txc.ckp, txc.ckn);
                self.rx_clk_prev = (rxc.ckp, rxc.ckn);
                for (k, l) in [tx.vld, tx.rdvld].into_iter().enumerate() {
                    if self.txv[k].n > 0 && l.known() && self.txv[k].known_t.is_none() {
                        self.txv[k].known_t = Some(t);
                    }
                }
            }
        }
    }

    fn open_clk(&mut self) {
        self.mode = Mode::Clk;
        for d in self.tx.iter_mut().chain(self.rx.iter_mut()) {
            d.clear();
        }
        self.win_first = None;
    }

    fn close_clk(&mut self, check: bool) {
        for d in self.tx.iter_mut().chain(self.rx.iter_mut()) {
            d.flush();
        }
        let last = self.last_edge_any;
        let driven: Vec<Pin> = ROUNDS.into_iter().filter(|p| self.tx[p.idx()].known_t.is_some_and(|k| k <= last)).collect();
        // the pin under test is the one that toggled (the iterations are counted on it); a round without edges has none
        let tested = ROUNDS.into_iter().max_by_key(|p| self.tx[p.idx()].good + self.tx[p.idx()].bad);
        let iters = tested.map_or(0, |p| self.tx[p.idx()].iters());
        let rec = Rec { driven, iters, runs: std::array::from_fn(|i| self.rx[i].best), logged: None, went_on: None, phys: tested.filter(|p| self.tx[p.idx()].good + self.tx[p.idx()].bad > 0) };
        if check { self.check_rounds.push(rec) } else { self.plan_rounds.push(rec) }
        self.mode = Mode::Idle;
    }

    fn open_val(&mut self) {
        self.mode = Mode::Val;
        self.txv = Default::default();
        self.rxv = Default::default();
    }

    fn close_val(&mut self) {
        let last_known = |v: &VDet| v.known_t.is_some();
        let rec = VRec { driven: (last_known(&self.txv[0]), last_known(&self.txv[1])), iters: self.txv[0].good.max(self.txv[1].good), runs: (self.rxv[0].best, self.rxv[1].best), logged: None, went_on: None };
        self.vrounds.push(rec);
        self.mode = Mode::Idle;
    }

    fn plan_complete(&self) -> bool {
        self.plan_rounds.len() == 4 && self.plan_rounds.iter().all(|r| r.logged.is_some())
    }

    /// A request (or TRAINERROR entry) sent by the module. Returns the violations of the finished flow.
    pub fn send(&mut self, name: &str, info: u16) -> Vec<(Rule, String)> {
        let mut out = Vec::new();
        match name {
            "MBINIT.REPAIRCLK init req" => self.open_clk(),
            "MBINIT.REPAIRCLK result req" if self.mode == Mode::Clk => self.close_clk(false),
            "MBINIT.REPAIRCLK apply repair req" => {
                self.bad = match info & 0xf {
                    0 => Some(Pin::Ckp),
                    1 => Some(Pin::Ckn),
                    2 => Some(Pin::Trk),
                    _ => None,
                };
                self.plan_after = Some(self.bad.map_or(Plan::None, Plan::Repair));
                if let Some(b) = self.bad {
                    self.remap = ckrepair::derive_remap(Some(b));
                }
            }
            "MBINIT.REPAIRCLK check repair init req" => {
                self.mark_went_on(true);
                self.open_clk();
            }
            "MBINIT.REPAIRCLK check results req" if self.mode == Mode::Clk => self.close_clk(true),
            "MBINIT.REPAIRCLK done req" => {
                self.mark_went_on(true);
                if self.plan_after.is_none() {
                    self.plan_after = Some(Plan::None);
                }
                self.done = true;
                out.extend(self.judge_clock(false));
            }
            "MBINIT.REPAIRVAL init req" => self.open_val(),
            "MBINIT.REPAIRVAL result req" if self.mode == Mode::Val => self.close_val(),
            "MBINIT.REPAIRVAL apply repair req" => {
                self.vplan_after = Some(ValPlan::Repair);
                if info & 3 == 0 {
                    self.val_rep = true;
                }
            }
            "MBINIT.REPAIRVAL done req" => {
                let checked = self.vplan_after == Some(ValPlan::Repair) && self.vrounds.len() > 2;
                if let Some(r) = self.vrounds.last_mut() {
                    if checked {
                        r.went_on = Some(true);
                    }
                }
                if self.vplan_after.is_none() {
                    self.vplan_after = Some(ValPlan::None);
                }
                self.vdone = true;
                out.extend(self.judge_valid(false));
            }
            "TRAINERROR Entry req" => {
                if self.run && !self.done && self.plan_complete() {
                    self.mark_went_on(false);
                    if self.plan_after.is_none() {
                        self.plan_after = Some(Plan::TrainError(ckrepair::Why::Two));
                    }
                    self.done = true;
                    self.tx_failed = !self.check_rounds.is_empty();
                    out.extend(self.judge_clock(true));
                } else if self.run && self.done && !self.vdone && self.vrounds.len() >= 2 {
                    if self.vplan_after.is_none() {
                        self.vplan_after = Some(ValPlan::TrainError);
                    }
                    let checked = self.vplan_after == Some(ValPlan::Repair) && self.vrounds.len() > 2;
                    if let Some(r) = self.vrounds.last_mut() {
                        if checked {
                            r.went_on = Some(false);
                        }
                    }
                    self.vdone = true;
                    self.val_failed = self.vrounds.len() > 2;
                    out.extend(self.judge_valid(true));
                }
                self.mode = Mode::Idle;
            }
            _ => {}
        }
        out
    }

    fn mark_went_on(&mut self, v: bool) {
        if let Some(r) = self.check_rounds.last_mut() {
            if r.went_on.is_none() {
                r.went_on = Some(v);
            }
        }
    }

    /// A response the partner sent to this module's request: the logged results.
    pub fn resp(&mut self, name: &str, info: u16) {
        match name {
            "MBINIT.REPAIRCLK result resp" => {
                if let Some(r) = self.plan_rounds.last_mut() {
                    r.logged = Some(info);
                }
            }
            "MBINIT.REPAIRCLK check results resp" => {
                if let Some(r) = self.check_rounds.last_mut() {
                    r.logged = Some(info);
                }
            }
            "MBINIT.REPAIRVAL result resp" => {
                if let Some(r) = self.vrounds.last_mut() {
                    r.logged = Some(info);
                }
            }
            _ => {}
        }
    }

    /// The partner's {apply repair req} of the module's Receiver side (the register 9.5.3.39 fields RRDCK_P / RRDVLD_P).
    pub fn partner_applied(&mut self, name: &str, info: u16) {
        match name {
            "MBINIT.REPAIRCLK apply repair req" if info & 0xf <= 2 => self.rx_enc = Some((info & 0xf) as u8),
            "MBINIT.REPAIRVAL apply repair req" if info & 3 == 0 => self.rx_val_rep = true,
            _ => {}
        }
    }

    /// Value of the register 9.5.3.39 bits 11:0 of this module once it ran the flow.
    pub fn reg(&self) -> u32 {
        let tx_ck: u8 = if self.tx_failed { 7 } else { self.bad.map_or(0xf, |p| match p { Pin::Ckp => 0, Pin::Ckn => 1, _ => 2 }) };
        let tx_val: u32 = if self.val_failed { 1 } else if self.val_rep { 0 } else { 3 };
        let rx_val: u32 = if self.rx_val_rep { 0 } else { 3 };
        u32::from(tx_ck) | u32::from(self.rx_enc.unwrap_or(0xf)) << 4 | tx_val << 8 | rx_val << 10
    }

    fn log_of(info: u16) -> Log {
        let b = |k: u16| info >> k & 1 != 0;
        // MsgInfo: [0] RCKP_L, [1] RCKN_L, [2] RTRK_L, [3] RRDCK_L; `Log` is in `ROUNDS` order
        Log([b(0), b(1), b(3), b(2)])
    }

    fn judge_clock(&mut self, trainerror: bool) -> Vec<(Rule, String)> {
        let mut out = Vec::new();
        if !self.plan_complete() {
            return out;
        }
        let logged: [Log; 4] = std::array::from_fn(|i| Self::log_of(self.plan_rounds[i].logged.unwrap_or(0)));
        let runs: [[u32; 4]; 4] = std::array::from_fn(|i| self.plan_rounds[i].runs);
        let want = ckrepair::derive_plan(logged);
        let mut plan = self.plan_after.unwrap_or(Plan::None);
        if let (Plan::TrainError(_), Plan::TrainError(_)) = (plan, want) {
            plan = want;
        }
        // the plan-stage TRAINERROR is the exit before any repair was applied; a TRAINERROR after the checks is the verdict of a check (in `checks`)
        let plan_te = trainerror && self.check_rounds.is_empty() && matches!(plan, Plan::TrainError(_));
        let mut remap = ckrepair::derive_remap(self.bad);
        let mut checks = Vec::new();
        for (k, r) in self.check_rounds.iter().enumerate() {
            let lg = r.logged.unwrap_or(0);
            let b = |s: u16| lg >> s & 1 != 0;
            let logical = [Pin::Ckp, Pin::Ckn, Pin::Trk][k.min(2)];
            if let Some(ph) = r.phys {
                match logical {
                    Pin::Ckp => remap.ckp = ph,
                    Pin::Ckn => remap.ckn = ph,
                    _ => remap.trk = ph,
                }
            }
            checks.push((logical, [b(0), b(1), b(2)], r.went_on.unwrap_or(false)));
            // the log of a check round follows the pins (UC-CR2); bit 3 (RRDCK_L) is not part of the check
            let seen = [ckrepair::detect(r.runs[0]), ckrepair::detect(r.runs[1]), ckrepair::detect(r.runs[3])];
            if [b(0), b(1), b(2)] != seen {
                out.push((Rule::CrDetect, format!("check repair round {k}: logged {lg:04b}, the Receivers saw {seen:?}")));
            }
        }
        let t = ClockTrace {
            driven: std::array::from_fn(|i| (self.plan_rounds[i].driven.clone(), self.plan_rounds[i].iters)),
            runs,
            logged,
            plan,
            remap,
            checks,
            trainerror: plan_te,
        };
        for r in ckrepair::check_clock(&t) {
            out.push((r, format!("clock repair: plan {:?}, remap {:?}, driven {:?}, logs {:?}, runs {:?}", t.plan, t.remap, t.driven, t.logged, t.runs)));
        }
        out
    }

    fn judge_valid(&mut self, trainerror: bool) -> Vec<(Rule, String)> {
        let mut out = Vec::new();
        if self.vrounds.len() < 2 || self.vrounds[..2].iter().any(|r| r.logged.is_none()) {
            return out;
        }
        let bits = |l: Option<u16>| (l.unwrap_or(0) & 1 != 0, l.unwrap_or(0) >> 1 & 1 != 0);
        let (r0, r1) = (&self.vrounds[0], &self.vrounds[1]);
        let plan = self.vplan_after.unwrap_or(ValPlan::None);
        let mut check = None;
        if let Some(c) = self.vrounds.get(2) {
            let (rv, rr) = bits(c.logged);
            check = Some((rv, rr, c.went_on.unwrap_or(false)));
            if (rv, rr) != (ckrepair::detect(c.runs.0), ckrepair::detect(c.runs.1)) {
                out.push((Rule::CrValDecide, format!("valid check round: logged ({rv}, {rr}), the Receivers saw runs {:?}", c.runs)));
            }
        }
        let t = ValidTrace {
            tvld_round: (r0.driven.0, r0.driven.1, r0.iters),
            trdvld_round: (r1.driven.0, r1.driven.1, r1.iters),
            runs_tvld: r0.runs,
            runs_trdvld: r1.runs,
            logged_tvld: bits(r0.logged),
            logged_trdvld: bits(r1.logged),
            plan,
            check,
            trainerror: trainerror && check.is_none() && plan == ValPlan::TrainError,
        };
        for r in ckrepair::check_valid(&t) {
            out.push((r, format!("valid repair: plan {:?}, logs {:?} / {:?}", t.plan, t.logged_tvld, t.logged_trdvld)));
        }
        out
    }
}

#[allow(dead_code)]
const _: u32 = ITERS;
