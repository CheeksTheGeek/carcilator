// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Advanced Package clock / track / Valid repair decisions (UCIe 4.0 4.3.4 .. 4.3.6, 4.5.3.3.3 MBINIT.REPAIRCLK steps 1 .. 23, 4.5.3.3.4 MBINIT.REPAIRVAL steps 1 .. 13).
//!
//! This module is the *decision layer*: what a Transmitter drives in each pattern round, what the Receiver logs, what both dies conclude from the four logged results, the remap
//! of the physical lanes and the exit (continue / TRAINERROR). It is pure (no pins, no time): `Trace` is what one die did, `check_clock` / `check_valid` judge it against the text
//! and return the rules it breaks, and `derive_*` is the model's own conclusion. It is NOT yet wired into `phy.rs` / `mb.rs` (the Physical Layer program has one round per state,
//! the channel has data-lane defects only) and has no SystemVerilog reference: see `docs/ref/ucie/wip/STATE.md`.

use crate::mb::{CLK_ITER_UI, ITER};
use crate::pins::Level;
use crate::rules::Rule;

/// Iterations of the clock repair pattern / VALTRAIN pattern a round sends (4.5.3.3.3 step 2, 4.5.3.3.4 step 2): the iteration count of the mainband `Job`s.
pub const ITERS: u32 = ITER;
/// Consecutive iterations a Receiver must see for a successful detection (4.5.3.3.3 step 3, 4.5.3.3.4 step 3).
pub const MIN_RUN: u32 = 16;
/// UI of one iteration of the clock repair pattern: 16 clock cycles then 8 cycles of low, a cycle = 2 UI.
pub const CK_ITER_UI: u32 = CLK_ITER_UI;
/// UI of one VALTRAIN iteration (four 1s then four 0s).
pub const VAL_ITER_UI: u32 = 8;

/// The four clock / track physical lanes of the Advanced Package, in the order of the pattern rounds (steps 2, 7, 12, 17).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pin {
    Ckp,
    Ckn,
    Rdck,
    Trk,
}

/// Pattern rounds of MBINIT.REPAIRCLK: TCKP_L, TCKN_L, TRDCK_L, TTRK_L.
pub const ROUNDS: [Pin; 4] = [Pin::Ckp, Pin::Ckn, Pin::Rdck, Pin::Trk];

impl Pin {
    pub fn idx(self) -> usize {
        self as usize
    }
}

/// Detection result of one round at the Receiver: bit i = pattern detected on `ROUNDS[i]`'s receiver (RCKP_L, RCKN_L, RRDCK_L, RTRK_L).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Log(pub [bool; 4]);

impl Log {
    pub fn only(p: Pin) -> Log {
        let mut l = [false; 4];
        l[p.idx()] = true;
        Log(l)
    }

    pub fn none() -> Log {
        Log([false; 4])
    }

    pub fn all() -> Log {
        Log([true; 4])
    }

    pub fn get(&self, p: Pin) -> bool {
        self.0[p.idx()]
    }

    pub fn count(&self) -> usize {
        self.0.iter().filter(|b| **b).count()
    }
}

/// A Receiver's detection: at least `MIN_RUN` consecutive iterations (4.5.3.3.3 step 3).
pub fn detect(longest_run: u32) -> bool {
    longest_run >= MIN_RUN
}

/// Verdict of one pattern round (steps 5, 10, 15, 20).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// The driven lane works and nothing else saw the pattern (step 5 / 10 / 20: "no repair is needed"; step 15: the redundant lane is available).
    Good,
    /// Detection failed somewhere: repair is needed on the driven lane (steps 5, 10, 20), the redundant lane is not available (step 15).
    Bad,
    /// Everything saw the pattern: an electrical short.
    Short,
}

/// The verdict of round `p` from its log.
pub fn verdict(p: Pin, l: Log) -> Verdict {
    if l == Log::only(p) {
        Verdict::Good
    } else if l.count() == 4 {
        // detected on every receiver, i.e. "unsuccessful on any" is false: "Else an electrical short is implied"
        Verdict::Short
    } else {
        Verdict::Bad
    }
}

/// What the die does after the four rounds (step 21).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plan {
    /// No repair needed: `done req`.
    None,
    /// Repair lane `p` (Ckp, Ckn or Trk) onto the redundant lane, `apply repair req`, then the check repair rounds.
    Repair(Pin),
    /// TRAINERROR after the TRAINERROR handshake.
    TrainError(Why),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// Repair needed on two of RCKP_L, RCKN_L, RTRK_L.
    Two,
    /// Electrical short detected.
    Short,
    /// RRDCK_L is unavailable for repair when repair is needed.
    NoRedundant,
}

/// The plan from the four logs, indexed like `ROUNDS`.
pub fn derive_plan(logs: [Log; 4]) -> Plan {
    let v: Vec<Verdict> = ROUNDS.iter().enumerate().map(|(i, p)| verdict(*p, logs[i])).collect();
    if v.contains(&Verdict::Short) {
        return Plan::TrainError(Why::Short);
    }
    let need: Vec<Pin> = [Pin::Ckp, Pin::Ckn, Pin::Trk].into_iter().filter(|p| v[p.idx()] == Verdict::Bad).collect();
    match need.len() {
        0 => Plan::None,
        1 => {
            if v[Pin::Rdck.idx()] == Verdict::Good {
                Plan::Repair(need[0])
            } else {
                Plan::TrainError(Why::NoRedundant)
            }
        }
        _ => Plan::TrainError(Why::Two),
    }
}

/// The Transmitter mapping after repair of lane `bad` (4.3.5): logical clock / track lane -> physical lane that carries it.
/// Returned as `[TCKP_L, TCKN_L, TTRK_L, TRDCK_L's source]` physical lanes; `None` for TRDCK_P means the redundant lane carries nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Remap {
    /// Physical lane (as `Pin`) that carries TCKP_L.
    pub ckp: Pin,
    pub ckn: Pin,
    pub trk: Pin,
}

impl Remap {
    pub const NORMAL: Remap = Remap { ckp: Pin::Ckp, ckn: Pin::Ckn, trk: Pin::Trk };
}

/// 4.3.5: TCKP_P failed: TCKN_P = TCKP_L and TRDCK_P = TCKN_L. TCKN_P failed: TRDCK_P = TCKN_L. TTRK_P failed: TRDCK_P = TTRK_L.
pub fn derive_remap(bad: Option<Pin>) -> Remap {
    match bad {
        Some(Pin::Ckp) => Remap { ckp: Pin::Ckn, ckn: Pin::Rdck, trk: Pin::Trk },
        Some(Pin::Ckn) => Remap { ckp: Pin::Ckp, ckn: Pin::Rdck, trk: Pin::Trk },
        Some(Pin::Trk) => Remap { ckp: Pin::Ckp, ckn: Pin::Ckn, trk: Pin::Rdck },
        _ => Remap::NORMAL,
    }
}

/// Step 22 b / c: a check-repair pattern on TCKP_L (then TCKN_L, TTRK_L) is detected only on RCKP_L (the repaired Receiver path), for TCKP_L; the text names RCKN_L, RCKP_L, RTRK_L as
/// the detecting receivers and "pattern is detected only on RCKP_L" as success. Defined here: for the TCKN_L and TTRK_L repeats the success lane is RCKN_L / RTRK_L.
pub fn check_ok(driven: Pin, seen_ckp: bool, seen_ckn: bool, seen_trk: bool) -> bool {
    match driven {
        Pin::Ckp => seen_ckp && !seen_ckn && !seen_trk,
        Pin::Ckn => !seen_ckp && seen_ckn && !seen_trk,
        Pin::Trk => !seen_ckp && !seen_ckn && seen_trk,
        Pin::Rdck => false,
    }
}

/// Level of the pin under test at UI `ui` of a round (clock repair pattern: per iteration 16 cycles of clock then 8 cycles low; a cycle is one UI high, one UI low).
pub fn clock_pattern(ui: u32) -> Level {
    let p = ui % CK_ITER_UI;
    if p < 32 { Level::from_bool(p % 2 == 0) } else { Level::Lo }
}

/// VALTRAIN: four 1s followed by four 0s.
pub fn valtrain(ui: u32) -> Level {
    Level::from_bool(ui % VAL_ITER_UI < 4)
}

/// What one die did in MBINIT.REPAIRCLK (Advanced Package): the observable record the checker judges.
#[derive(Clone, Debug)]
pub struct ClockTrace {
    /// Per round: the pins that were driven (not tri-stated) during the pattern, and the number of iterations sent.
    pub driven: [(Vec<Pin>, u32); 4],
    /// Per round: longest run of consecutive iterations each receiver saw (RCKP_L, RCKN_L, RRDCK_L, RTRK_L).
    pub runs: [[u32; 4]; 4],
    /// Per round: the log the partner returned in the `result resp`.
    pub logged: [Log; 4],
    /// The plan the die took, the remap it applied to its Transmitter and (when repairing) the outcome of the check repair rounds.
    pub plan: Plan,
    pub remap: Remap,
    /// Per check round (Ckp, Ckn, Trk; only when a repair was applied): receivers that saw the pattern (ckp, ckn, trk) and whether the die called the repair a success.
    pub checks: Vec<(Pin, [bool; 3], bool)>,
    /// The die exited to TRAINERROR (true) or went on (done req) (false).
    pub trainerror: bool,
}

impl ClockTrace {
    /// The trace of a conforming die for the receiver run lengths `runs`.
    pub fn conforming(runs: [[u32; 4]; 4]) -> ClockTrace {
        let logged: [Log; 4] = std::array::from_fn(|i| Log(std::array::from_fn(|j| detect(runs[i][j]))));
        ClockTrace::acting_on(runs, logged)
    }

    /// The trace of a die that acts correctly on the logs `logged` it was given (which may disagree with what the Receivers saw).
    pub fn acting_on(runs: [[u32; 4]; 4], logged: [Log; 4]) -> ClockTrace {
        let plan = derive_plan(logged);
        let bad = if let Plan::Repair(p) = plan { Some(p) } else { None };
        let mut checks = Vec::new();
        if bad.is_some() {
            for p in [Pin::Ckp, Pin::Ckn, Pin::Trk] {
                checks.push((p, Self::seen_after_repair(bad, p), true));
            }
        }
        ClockTrace {
            driven: std::array::from_fn(|i| (vec![ROUNDS[i]], ITERS)),
            runs,
            logged,
            plan,
            remap: derive_remap(bad),
            checks,
            trainerror: matches!(plan, Plan::TrainError(_)),
        }
    }

    /// Receivers (ckp, ckn, trk) that see a check-repair pattern on logical lane `p` once `bad` was repaired.
    pub fn seen_after_repair(_bad: Option<Pin>, p: Pin) -> [bool; 3] {
        [p == Pin::Ckp, p == Pin::Ckn, p == Pin::Trk]
    }
}

/// The rules a clock trace breaks (each defect of a trace is judged by exactly one rule).
pub fn check_clock(t: &ClockTrace) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut add = |r: Rule| {
        if !out.contains(&r) {
            out.push(r)
        }
    };
    for i in 0..4 {
        let (pins, n) = &t.driven[i];
        if pins.as_slice() != [ROUNDS[i]] || *n != ITERS {
            add(Rule::CrPattern);
        }
        for j in 0..4 {
            if t.logged[i].0[j] != detect(t.runs[i][j]) {
                add(Rule::CrDetect);
            }
        }
    }
    // the plan is judged against the log the die was given; the log against what the Receivers saw (UC-CR2), the remap and the checks against the die's own plan
    let want = derive_plan(t.logged);
    if t.plan != want || t.trainerror != matches!(want, Plan::TrainError(_)) {
        add(Rule::CrPlan);
    }
    let bad = if let Plan::Repair(p) = t.plan { Some(p) } else { None };
    if t.remap != derive_remap(bad) {
        add(Rule::CrRemap);
    }
    if bad.is_some() {
        // the three check rounds run in the order TCKP_L, TCKN_L, TTRK_L; the first failed one is the exit to TRAINERROR (so it is the last), a die that stopped earlier or went on
        // after a failure breaks the rule
        let n = t.checks.len();
        let order = [Pin::Ckp, Pin::Ckn, Pin::Trk];
        if n == 0 || n > 3 || (n < 3 && t.checks[n - 1].2) {
            add(Rule::CrCheck);
        }
        for (k, (p, seen, called_ok)) in t.checks.iter().enumerate() {
            if *called_ok != check_ok(*p, seen[0], seen[1], seen[2]) || *p != order[k.min(2)] || (!*called_ok && k + 1 != n) {
                add(Rule::CrCheck);
            }
        }
    } else if !t.checks.is_empty() {
        add(Rule::CrCheck);
    }
    out
}

/// Plan of MBINIT.REPAIRVAL for the Advanced Package from the logs (RVLD_L, RRDVLD_L) of the TVLD_L round (steps 5, 6 .. 11).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ValPlan {
    None,
    /// Valid repaired onto the redundant Valid lane (TRDVLD_P).
    Repair,
    TrainError,
}

/// Steps 5, 10, 11: `tvld` = (RVLD_L, RRDVLD_L) detections during the TVLD_L round, `trdvld` = the same during the TRDVLD_L round.
pub fn derive_valid(tvld: (bool, bool), trdvld: (bool, bool)) -> ValPlan {
    match tvld {
        (true, false) => ValPlan::None,
        (false, false) => {
            // repair needed: the redundant lane must be available: "successful on RRDVLD_L only and not on RVLD_L"
            if trdvld == (false, true) { ValPlan::Repair } else { ValPlan::TrainError }
        }
        // both, or only the redundant lane: "the interconnect cannot be repaired"
        _ => ValPlan::TrainError,
    }
}

#[derive(Clone, Debug)]
pub struct ValidTrace {
    /// Pins driven during the TVLD_L round / the TRDVLD_L round (true = TVLD / TRDVLD) and the iterations.
    pub tvld_round: (bool, bool, u32),
    pub trdvld_round: (bool, bool, u32),
    /// Longest runs at (RVLD_L, RRDVLD_L) in the two rounds.
    pub runs_tvld: (u32, u32),
    pub runs_trdvld: (u32, u32),
    pub logged_tvld: (bool, bool),
    pub logged_trdvld: (bool, bool),
    pub plan: ValPlan,
    /// After a repair the check (steps 1 .. 4 again): RVLD_L seen only and the die's verdict.
    pub check: Option<(bool, bool, bool)>,
    pub trainerror: bool,
}

impl ValidTrace {
    pub fn conforming(runs_tvld: (u32, u32), runs_trdvld: (u32, u32)) -> ValidTrace {
        let lt = (detect(runs_tvld.0), detect(runs_tvld.1));
        let lr = (detect(runs_trdvld.0), detect(runs_trdvld.1));
        let plan = derive_valid(lt, lr);
        ValidTrace {
            tvld_round: (true, false, ITERS),
            trdvld_round: (false, true, ITERS),
            runs_tvld,
            runs_trdvld,
            logged_tvld: lt,
            logged_trdvld: lr,
            plan,
            check: if plan == ValPlan::Repair { Some((true, false, true)) } else { None },
            trainerror: plan == ValPlan::TrainError,
        }
    }
}

/// The rules a Valid trace breaks.
pub fn check_valid(t: &ValidTrace) -> Vec<Rule> {
    let mut out = Vec::new();
    let mut add = |r: Rule| {
        if !out.contains(&r) {
            out.push(r)
        }
    };
    if t.tvld_round != (true, false, ITERS) || t.trdvld_round != (false, true, ITERS) {
        add(Rule::CrValPattern);
    }
    let lt = (detect(t.runs_tvld.0), detect(t.runs_tvld.1));
    let lr = (detect(t.runs_trdvld.0), detect(t.runs_trdvld.1));
    let want = derive_valid(t.logged_tvld, t.logged_trdvld);
    if t.logged_tvld != lt || t.logged_trdvld != lr || t.plan != want || t.trainerror != (want == ValPlan::TrainError) {
        add(Rule::CrValDecide);
    }
    match (want, t.check) {
        (ValPlan::Repair, Some((rvld, rrd, ok))) => {
            if ok != (rvld && !rrd) {
                add(Rule::CrValDecide);
            }
        }
        (ValPlan::Repair, None) => add(Rule::CrValDecide),
        (_, Some(_)) => add(Rule::CrValDecide),
        _ => {}
    }
    out
}
