// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DL rule checker (`OC-DL-*`). It watches both transmitters of one link at their pins as a sequence of beats with start times in picoseconds (`beat(dir, t, beat,
//! hit)`; direction 0 is host to device, 1 device to host). `hit` is the testbench's ground truth that the beat is corrupted on the wire: such a flit is a legal link
//! error, only the recovery (NACK, replay, ACKs) is judged. Every violation carries the start time of the beat that exposes it.
//!
//! The checker keeps, per direction: a parser of the transmitted stream (framing, CRC, run lengths, sequence numbers, replay streams), a shadow of the receiver at the
//! other end (replay pending, accepted TL flits, ACK accounting) and a model of what the transmitter has received (training counters, acknowledged position), fed
//! with the remote beats once they have arrived (start + duration). Callers present beats in nondecreasing time order.

use crate::flit::*;
use crate::pm::DEAD_PS;
use crate::mutation::{lim, limu, off};
use crate::rules::Rule;
use crate::train::*;
use periph::Ps;
use periph::rules::Violation;
use std::collections::VecDeque;

pub const H2D: usize = 0;
pub const D2H: usize = 1;

#[derive(Clone, Debug)]
pub struct ChkCfg {
    pub cat: Cat,
    pub short_idle: bool,
    /// short idle flits are enabled on the link but this direction's transmitter does not send them (its replay sequences need no prefix, its flits need no length discipline
    /// beyond the 64-byte one)
    pub no_short: [bool; 2],
    pub buf_depth: usize,
    pub t_a: Ps,
    pub t_b: Ps,
    pub fp_timeout: Ps,
    pub nack_window: Ps,
    pub replay_window: Ps,
    pub ack_window: Ps,
    /// power management enabled (DL 3.1): messages other than 0000 are legal
    pub pm_enabled: bool,
    /// recalibration is enabled (the host sends Recal Info 01 / 00 by lane and runs the procedure of 7.3)
    pub recal: bool,
    /// the link is x4 OL: four lanes to recalibrate
    pub x4ol: bool,
    /// echo window of a power management message (defined here)
    pub echo_window: Ps,
}

impl ChkCfg {
    pub fn new(cat: Cat) -> ChkCfg {
        ChkCfg {
            cat,
            short_idle: false,
            no_short: [false; 2],
            buf_depth: 128,
            t_a: US_1,
            t_b: US_1,
            fp_timeout: 50 * US_1,
            nack_window: 14 * SLOT_PS,
            replay_window: 32 * SLOT_PS,
            ack_window: 32 * SLOT_PS,
            pm_enabled: false,
            recal: false,
            x4ol: false,
            echo_window: 64 * SLOT_PS,
        }
    }
}

const US_1: Ps = 1_000_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ph {
    Off,
    A,
    B,
    Sync,
    T1,
    T2,
    T3,
    Run,
}

#[derive(Clone, Debug)]
enum Obs {
    A,
    B,
    Sync,
    Block(Blk),
    Data,
    AckCount(u64),
    AckSeq(u64),
    Nack,
}

#[derive(Default)]
struct Rx {
    a_since: Option<Ps>,
    b_since: Option<Ps>,
    sync: bool,
    blocks: bool,
    desk_run: u32,
    desk_last: Option<[u8; 3]>,
    ts2: u32,
    ts3: u32,
    data: bool,
    peer: Option<Desk>,
}

/// Shadow of the receiver at the far end of a stream.
#[derive(Default)]
struct Shadow {
    pending: bool,
    pend_since: Ps,
    pend_clear: Ps,
    run: u32,
    rem: u8,
    acc: Vec<Flit>,
    acc_hit: bool,
    cur: u64,
    count: u64,
    hist: Vec<(Ps, u64)>,
    nack_credit: Option<Ps>,
    nack_due: Option<Ps>,
    /// the receiver processed the latest flit as a good control / idle flit (its ACK count counts) or as a good replay flit (its acknowledge sequence number counts)
    accepted: bool,
    good_replay: bool,
}

struct Side {
    ph: Ph,
    idx: u32,
    prev_block: bool,
    prev_sync: bool,
    desk: Option<Desk>,
    // framing
    rem: u8,
    from_replay: bool,
    acc: Vec<Flit>,
    expect_dl: bool,
    /// a control flit announced a stall (or short flit next): a replay sequence may follow inside the run
    stall_ctx: bool,
    prev_sfn: bool,
    hist4: VecDeque<(u8, bool)>,
    // replay stream
    rrun: u32,
    rnack: bool,
    r_pen: Option<u64>,
    r_last: Option<(u64, u64)>,
    r_srl: u8,
    r_t_last: Ps,
    r_snap: u64,
    init_stream: bool,
    // sequence tracking
    hw: u64,
    cur: u64,
    orig: Vec<Vec<u8>>,
    // acknowledged position of this side's TL flits (by the remote), forward progress
    ack_obs: u64,
    last_prog: Ps,
    fp_reported: bool,
    // acknowledgements this side sent
    ack_sent: u64,
    ack_late: bool,
    // deadlines
    answer_due: Option<Ps>,
    // power management
    pm_last: Option<u8>,
    retrained_since_pm: bool,
    recal_cur: u8,
    pm_dead: Option<(Ps, Ps)>,
    rc_last_start: u8,
    rc_done: u32,
    rc_dev_done: bool,
    rx: Rx,
    q: VecDeque<(Ps, Ps, Obs)>,
}

impl Side {
    fn new() -> Side {
        Side {
            ph: Ph::Off,
            idx: 0,
            prev_block: false,
            prev_sync: false,
            desk: None,
            rem: 0,
            from_replay: false,
            acc: vec![],
            expect_dl: false,
            stall_ctx: false,
            prev_sfn: false,
            hist4: VecDeque::new(),
            rrun: 0,
            rnack: false,
            r_pen: None,
            r_last: None,
            r_srl: 0,
            r_t_last: 0,
            r_snap: 0,
            init_stream: false,
            hw: 0,
            cur: 0,
            orig: vec![],
            ack_obs: 0,
            last_prog: 0,
            fp_reported: false,
            ack_sent: 0,
            ack_late: false,
            answer_due: None,
            pm_last: None,
            retrained_since_pm: false,
            recal_cur: 0,
            pm_dead: None,
            rc_last_start: 0,
            rc_done: 0,
            rc_dev_done: false,
            rx: Rx::default(),
            q: VecDeque::new(),
        }
    }
}

pub struct Checker {
    pub cfg: ChkCfg,
    s: [Side; 2],
    sh: [Shadow; 2],
    pub v: Vec<Violation<Rule>>,
    /// number of beats seen per direction
    pub beats: [u64; 2],
    /// the last procedure message (switch / wake) the host sent and the one the device has still to echo: (due time, message)
    host_proc: Option<u8>,
    echo_due: Option<(Ps, u8)>,
    /// a wake retraining: two matching deskew markers are enough (7.1 step 12)
    quick: bool,
}

fn near(v: u64, reference: u64, m: u64) -> u64 {
    // the number congruent to v (mod m + 1) closest to `reference`
    let d = v.wrapping_sub(reference) & m;
    if d > m / 2 { reference.wrapping_sub(m + 1 - d) } else { reference + d }
}

impl Checker {
    pub fn new(cfg: ChkCfg) -> Checker {
        Checker { cfg, s: [Side::new(), Side::new()], sh: [Shadow::default(), Shadow::default()], v: vec![], host_proc: None, echo_due: None, quick: false, beats: [0; 2] }
    }

    /// Test helper: start both directions in the run state at time `t` (hand-built flit streams).
    pub fn assume_trained(&mut self, t: Ps) {
        for d in 0..2 {
            self.s[d].ph = Ph::Run;
            self.s[d].last_prog = t;
        }
    }

    /// Debug: TL flits of direction `d` the far end has acknowledged so far, as the checker saw it.
    pub fn acked(&self, d: usize) -> u64 {
        self.s[d].ack_obs
    }

    pub fn violations(&self) -> &[Violation<Rule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<Rule> {
        let mut r: Vec<Rule> = self.v.iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn rep(&mut self, rule: Rule, t: Ps, msg: String) {
        if off(rule.id()) {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    // ------------------------------------------------------------ remote observations

    fn drain(&mut self, d: usize, t: Ps) {
        while let Some(&(arr, st, _)) = self.s[d].q.front() {
            if arr > t {
                break;
            }
            let (_, st2, o) = self.s[d].q.pop_front().unwrap();
            debug_assert_eq!(st, st2);
            self.observe(d, st, o);
        }
    }

    fn observe(&mut self, d: usize, st: Ps, o: Obs) {
        let m = self.cfg.cat.seq_mask();
        let cat = self.cfg.cat;
        let s = &mut self.s[d];
        match o {
            Obs::A => {
                s.rx.a_since.get_or_insert(st);
            }
            Obs::B => {
                s.rx.b_since.get_or_insert(st);
            }
            Obs::Sync => s.rx.sync = true,
            Obs::Data => s.rx.data = true,
            Obs::Block(b) => {
                s.rx.blocks = true;
                match b {
                    Blk::Deskew(x) => {
                        if s.rx.desk_last == Some(x) {
                            s.rx.desk_run += 1;
                        } else {
                            s.rx.desk_run = 1;
                            s.rx.desk_last = Some(x);
                        }
                        s.rx.peer = Some(Desk::from_bytes(cat, x));
                    }
                    Blk::Ts1 => {
                        s.rx.ts2 = 0;
                        s.rx.ts3 = 0;
                    }
                    Blk::Ts2(_) => s.rx.ts2 += 1,
                    Blk::Ts3(_) => s.rx.ts3 += 1,
                    Blk::Bad => {}
                }
            }
            Obs::AckCount(k) => {
                let k = k.min(s.hw - s.ack_obs);
                if k > 0 {
                    s.ack_obs += k;
                    s.last_prog = st;
                    s.fp_reported = false;
                }
            }
            Obs::AckSeq(a) => {
                let target = if cat == Cat::Dl31 { a } else { (a + 1) & m };
                let delta = target.wrapping_sub(s.ack_obs) & m;
                if delta <= s.hw - s.ack_obs && delta > 0 {
                    s.ack_obs += delta;
                    s.last_prog = st;
                    s.fp_reported = false;
                }
            }
            Obs::Nack => {
                if s.answer_due.is_none() {
                    s.answer_due = Some(st + SLOT_PS + limu("replay_window", self.cfg.replay_window));
                }
            }
        }
    }

    fn push_obs(&mut self, to: usize, t: Ps, dur: Ps, o: Obs) {
        self.s[to].q.push_back((t + dur, t, o));
    }

    // ------------------------------------------------------------ beats

    pub fn beat(&mut self, d: usize, t: Ps, b: &Beat, hit: bool) {
        self.beats[d] += 1;
        self.drain(d, t);
        self.deadlines(d, t, matches!(b, Beat::Flit(_)));
        let dur = match b {
            Beat::Flit(f) if f.len == 16 => SHORT_PS,
            _ => SLOT_PS,
        };
        match b {
            Beat::Zeros => {
                self.s[d].ph = Ph::Off;
                self.s[d].prev_block = false;
                self.s[d].prev_sync = false;
            }
            Beat::A => {
                self.push_obs(1 - d, t, dur, Obs::A);
                self.s[d].ph = Ph::A;
                self.s[d].prev_block = false;
                self.s[d].prev_sync = false;
            }
            Beat::B(n) => {
                self.push_obs(1 - d, t, dur, Obs::B);
                self.pat_b(d, t, *n);
            }
            Beat::Sync => {
                self.push_obs(1 - d, t, dur, Obs::Sync);
                self.pat_sync(d, t);
            }
            Beat::Block(w) => {
                let k = classify(*w);
                self.push_obs(1 - d, t, dur, Obs::Block(k));
                self.block(d, t, *w, k);
            }
            Beat::Flit(f) => {
                self.push_obs(1 - d, t, dur, Obs::Data);
                self.flit(d, t, dur, f, hit);
            }
        }
        if !matches!(b, Beat::Flit(_)) {
            self.s[d].prev_sfn = false;
        }
    }

    // ---- training ----

    fn pat_b(&mut self, d: usize, t: Ps, n: u8) {
        let prev = self.s[d].ph;
        if (n as i64) < lim("b_repeat_min", B_REPEAT_MIN as i64) || (n as i64) > lim("b_repeat_max", B_REPEAT_MAX as i64) {
            self.rep(Rule::PatB, t, format!("pattern B with {n} repeats of x'FF00'"));
        }
        match prev {
            Ph::A => {
                let rx = &self.s[d].rx;
                let ok = rx.b_since.is_some() || rx.sync || rx.blocks || rx.a_since.is_some_and(|s| t >= s + limu("t_a", self.cfg.t_a));
                if !ok {
                    let since = rx.a_since;
                    self.rep(Rule::PatTime, t, format!("B after A received since {since:?}, time {} ps", self.cfg.t_a));
                }
                self.s[d].ph = Ph::B;
            }
            Ph::B => {}
            _ => {
                self.rep(Rule::TrOrder, t, format!("pattern B after {prev:?}"));
                self.s[d].ph = Ph::B;
            }
        }
        self.s[d].prev_block = false;
        self.s[d].prev_sync = false;
    }

    fn pat_sync(&mut self, d: usize, t: Ps) {
        let prev = self.s[d].ph;
        if self.s[d].prev_sync {
            self.rep(Rule::Sync, t, "second sync pattern".into());
        } else if prev == Ph::B {
            let rx = &self.s[d].rx;
            let ok = rx.sync || rx.blocks || rx.b_since.is_some_and(|s| t >= s + limu("t_b", self.cfg.t_b));
            if !ok {
                let since = rx.b_since;
                self.rep(Rule::PatTime, t, format!("sync after B received since {since:?}, time {} ps", self.cfg.t_b));
            }
        } else {
            self.rep(Rule::TrOrder, t, format!("sync pattern after {prev:?}"));
        }
        self.s[d].ph = Ph::Sync;
        self.s[d].prev_sync = true;
        self.s[d].prev_block = false;
    }

    fn retrain(&mut self, d: usize, t: Ps) {
        let s = &mut self.s[d];
        s.rem = 0;
        s.acc.clear();
        s.expect_dl = false;
        s.from_replay = false;
        s.hist4.clear();
        s.last_prog = t;
        s.fp_reported = false;
        s.answer_due = None;
        s.retrained_since_pm = true;
        // the receiver of this side starts counting again (the endpoint resets its deskew / TS2 / TS3 counts when it retrains)
        s.rx.desk_run = 0;
        s.rx.desk_last = None;
        s.rx.ts2 = 0;
        s.rx.ts3 = 0;
        s.rx.data = false;
        let o = &mut self.sh[1 - d];
        o.pending = false;
        o.rem = 0;
        o.acc.clear();
        o.acc_hit = false;
        o.run = 0;
        o.nack_credit = None;
        o.nack_due = None;
    }

    fn block(&mut self, d: usize, t: Ps, w: u64, k: Blk) {
        let cat = self.cfg.cat;
        let prev = self.s[d].ph;
        let prev_block = self.s[d].prev_block;
        let was_sync = self.s[d].prev_sync;
        if matches!(k, Blk::Bad) {
            self.rep(Rule::TsFormat, t, format!("malformed training block {w:#018x}"));
            if !self.s[d].prev_block {
                self.s[d].idx = 0;
            }
            self.s[d].idx += 1;
            self.s[d].prev_block = true;
            self.s[d].prev_sync = false;
            return;
        }
        // position in the 32-block deskew cycle
        if !prev_block {
            self.s[d].idx = 0;
        }
        let idx = self.s[d].idx;
        let is_desk = matches!(k, Blk::Deskew(_));
        let want_desk = idx % limu("deskew_period", DESKEW_PERIOD as u64) as u32 == 0;
        if is_desk != want_desk {
            self.rep(Rule::Deskew, t, format!("block {idx} is {}a deskew marker", if is_desk { "" } else { "not " }));
        }
        self.s[d].idx = idx + 1;
        self.s[d].prev_block = true;
        self.s[d].prev_sync = false;
        // entering the training sets
        let from_run = prev == Ph::Run;
        if from_run {
            self.retrain(d, t);
            self.s[d].ph = Ph::T1;
        } else if matches!(prev, Ph::Off | Ph::A | Ph::B) {
            self.rep(Rule::TrOrder, t, format!("training block after {prev:?}"));
            self.s[d].ph = Ph::T1;
        } else if prev == Ph::Sync || was_sync {
            self.s[d].ph = Ph::T1;
        }
        let ph = self.s[d].ph;
        match k {
            Blk::Deskew(b) => {
                let dk = Desk::from_bytes(cat, b);
                self.s[d].desk = Some(dk);
                let bad_ver = !version_valid(dk.version);
                let no_width = !dk.x8 && !(dk.x4ol && cat == Cat::Dl31);
                let x4_wrong = dk.x4ol && cat != Cat::Dl31;
                if bad_ver || no_width || dk.lane >= 8 || x4_wrong {
                    self.rep(Rule::DeskewFields, t, format!("deskew marker {dk:?}"));
                }
            }
            Blk::Ts1 => {
                if matches!(ph, Ph::T2 | Ph::T3) {
                    // retraining from a training state (not produced by the endpoint models)
                    self.s[d].ph = Ph::T1;
                }
            }
            Blk::Ts2(g) => {
                if !good_lane_ok(cat, g) {
                    self.rep(Rule::GoodLane, t, format!("good-lane word {g:#06x}"));
                }
                match ph {
                    Ph::T1 => {
                        let need = if self.quick { limu("n_blocks_quick", 2) } else { limu("n_blocks", N_BLOCKS as u64) };
                        if (self.s[d].rx.desk_run as u64) < need {
                            let n = self.s[d].rx.desk_run;
                            self.rep(Rule::Ts1Exit, t, format!("TS2 after {n} identical deskew markers"));
                        }
                        if let (Some(me), Some(peer)) = (self.s[d].desk, self.s[d].rx.peer) {
                            let (h, e) = if d == H2D { (me.version, peer.version) } else { (peer.version, me.version) };
                            if version_valid(h) && version_valid(e) && interop(h, e) == Interop::No {
                                self.rep(Rule::Version, t, format!("TS2 with host version {h} and endpoint version {e}"));
                            }
                        }
                        self.s[d].ph = Ph::T2;
                    }
                    Ph::T2 => {}
                    _ => {
                        self.rep(Rule::TrOrder, t, format!("TS2 in {ph:?}"));
                    }
                }
            }
            Blk::Ts3(g) => {
                if !good_lane_ok(cat, g) {
                    self.rep(Rule::GoodLane, t, format!("good-lane word {g:#06x}"));
                }
                match ph {
                    Ph::T2 => {
                        let rx = &self.s[d].rx;
                        let n = limu("n_blocks", N_BLOCKS as u64) as u32;
                        if rx.ts2 < n && rx.ts3 < n {
                            let (a, b) = (rx.ts2, rx.ts3);
                            self.rep(Rule::Ts2Exit, t, format!("TS3 after {a} TS2 and {b} TS3 blocks"));
                        }
                        self.s[d].ph = Ph::T3;
                    }
                    Ph::T3 => {}
                    _ => {
                        self.rep(Rule::TrOrder, t, format!("TS3 in {ph:?}"));
                    }
                }
            }
            _ => {}
        }
    }

    fn train_flit(&mut self, d: usize, t: Ps) {
        let prev = self.s[d].ph;
        match prev {
            Ph::Run => {}
            Ph::T3 => {
                let rx = &self.s[d].rx;
                if rx.ts3 < limu("n_blocks", N_BLOCKS as u64) as u32 && !rx.data {
                    let n = rx.ts3;
                    self.rep(Rule::Ts3Exit, t, format!("first flit after {n} TS3 blocks"));
                }
                self.s[d].ph = Ph::Run;
                if self.s[1 - d].ph == Ph::Run {
                    self.quick = false;
                }
                self.s[d].init_stream = true;
                self.s[d].last_prog = t;
                self.s[d].prev_block = false;
            }
            Ph::Sync => {
                self.rep(Rule::Sync, t, "flit right after the sync pattern".into());
                self.s[d].ph = Ph::Run;
                self.s[d].prev_block = false;
            }
            _ => {
                self.rep(Rule::TrOrder, t, format!("flit after {prev:?}"));
                self.s[d].ph = Ph::Run;
                self.s[d].prev_block = false;
            }
        }
    }

    // ---- flits ----

    fn flit(&mut self, d: usize, t: Ps, dur: Ps, f: &Flit, hit: bool) {
        let cat = self.cfg.cat;
        let kind = f.kind();
        if let Some((from, until)) = self.s[d].pm_dead
            && t >= from
            && t < until
            && f.len as usize == FLIT
        {
            // dead cycles (DL 2.0 7.2): arbitrary content the receiver ignores; a good idle or replay flit with a power management message is the transmitter ending them early
            if f.crc_ok(&[]) && matches!(kind, Kind::Idle | Kind::Replay) {
                let m = if kind == Kind::Replay { f.replay_pm() } else { f.fields(cat).pm };
                self.pm(d, t, m);
            }
            return;
        }
        self.train_flit(d, t);
        let dl = f.fields(cat);
        self.shadow(d, t, dur, f, hit);
        let replay_ok = kind == Kind::Replay && f.crc_ok(&[]);
        if !replay_ok && self.s[d].rrun > 0 {
            self.end_stream(d, t);
        }
        // is this flit a data flit of a run in progress?
        let rem = self.s[d].rem;
        let mut expect_dl = self.s[d].expect_dl;
        if expect_dl && !(matches!(kind, Kind::Idle | Kind::Replay | Kind::Reserved(_)) && f.crc_ok(&[])) {
            self.rep(Rule::Stall, t, "flit after data stalled is not a DL-to-DL flit".into());
            self.s[d].expect_dl = false;
            expect_dl = false;
        }
        let mut is_data = false;
        if rem > 0 && !expect_dl {
            // an all-zero flit has a zero CRC and is both a valid null control flit and a data flit of zeros: while data are owed it counts as data
            let looks_dl = f.b[..f.len as usize].iter().any(|&b| b != 0)
                && match kind {
                    Kind::Ctl(_) => f.crc_ok(&self.s[d].acc),
                    _ => f.crc_ok(&[]),
                };
            is_data = !looks_dl;
        }
        // flit length discipline (OC-DL-5)
        {
            let prev_sfn = self.s[d].prev_sfn;
            let mut bad = None;
            if !is_data && dl.sfn && !(self.cfg.short_idle && !self.cfg.no_short[d]) {
                bad = Some("short flit next set with short idles disabled");
            } else if prev_sfn && f.len != 16 {
                bad = Some("64-byte flit after short flit next");
            } else if !prev_sfn && f.len == 16 {
                bad = Some("16-byte flit without short flit next before it");
            } else if !is_data && f.len == 16 && kind != Kind::Idle {
                bad = Some("16-byte flit that is not an idle flit");
            }
            if let Some(m) = bad {
                self.rep(Rule::ShortFlit, t, m.into());
            }
        }
        if is_data {
            let s = &mut self.s[d];
            s.acc.push(*f);
            s.rem -= 1;
            s.stall_ctx = false;
            self.tl_flit(d, t, f);
            self.s[d].prev_sfn = false;
            self.push_hist(d, f);
            return;
        }
        // not data: a control flit or a DL-to-DL flit
        let was_expect = expect_dl;
        let prev_sfn_before = self.s[d].prev_sfn;
        self.s[d].expect_dl = false;
        match kind {
            Kind::Reserved(rl) => {
                self.rep(Rule::RunLen, t, format!("data run length x'{rl:X}'"));
            }
            Kind::Idle => {
                let chain = prev_sfn_before && f.len == 16;
                if rem > 0 && !was_expect && !self.s[d].stall_ctx && !chain {
                    self.rep(Rule::Frame, t, format!("idle flit with {rem} data flits owed"));
                } else {
                    self.idle(d, t, f, &dl, was_expect, chain);
                }
            }
            Kind::Replay => {
                if rem > 0 && !was_expect && !self.s[d].stall_ctx && dl.nack && self.s[d].rrun == 0 {
                    self.rep(Rule::Frame, t, "replay flit with NACK inside a data run".into());
                }
                self.replay(d, t, f, &dl);
            }
            Kind::Ctl(rl) => {
                if rem > 0 && !was_expect {
                    let rule = if self.s[d].from_replay { Rule::PrevRunLen } else { Rule::Frame };
                    self.rep(rule, t, format!("control flit with {rem} data flits owed"));
                }
                if !f.crc_ok(&self.s[d].acc) {
                    let c = f.crc_field();
                    self.rep(Rule::Crc, t, format!("control flit CRC field {c:#x} wrong over {} preceding data flits", self.s[d].acc.len()));
                }
                self.s[d].from_replay = false;
                self.s[d].acc.clear();
                self.s[d].rem = rl;
                self.s[d].expect_dl = dl.stalled;
                self.s[d].stall_ctx = dl.stalled || dl.sfn;
                self.tl_flit(d, t, f);
                self.acks(d, t, &dl);
                self.recal(d, t, &dl);
            }
        }
        self.s[d].prev_sfn = dl.sfn;
        self.push_hist(d, f);
    }

    fn push_hist(&mut self, d: usize, f: &Flit) {
        let sfn = f.fields(self.cfg.cat).sfn;
        let h = &mut self.s[d].hist4;
        h.push_back((f.len, sfn));
        if h.len() > 4 {
            h.pop_front();
        }
    }

    fn idle(&mut self, d: usize, t: Ps, f: &Flit, dl: &Dlc, was_expect: bool, chain: bool) {
        if !f.crc_ok(&[]) {
            self.rep(Rule::Crc, t, "idle flit CRC".into());
        }
        let rem = self.s[d].rem;
        if chain {
            // short idle flits after short flit next carry no stalled data run length (5.1.11: "and Short Flit Next is not set")
            self.s[d].expect_dl = false;
        } else if dl.srl > 8 {
            self.rep(Rule::Stall, t, format!("stalled data run length x'{:X}'", dl.srl));
        } else if was_expect {
            // end or continuation of a stall
            let ok = if dl.stalled { dl.srl == 0 } else { dl.srl == rem };
            if !ok {
                self.rep(Rule::Stall, t, format!("idle flit: stalled {}, stalled data run length {} with {rem} data flits owed", dl.stalled, dl.srl));
            }
            self.s[d].expect_dl = dl.stalled;
        } else if dl.srl != 0 && !dl.stalled {
            // stalled data run length is only meaningful after a stall
            self.rep(Rule::Stall, t, format!("stalled data run length {} without a stall", dl.srl));
        }
        if dl.stalled && !was_expect {
            self.s[d].expect_dl = true;
        }
        self.acks(d, t, dl);
        self.pm(d, t, dl.pm);
        self.recal(d, t, dl);
    }

    fn replay(&mut self, d: usize, t: Ps, f: &Flit, dl: &Dlc) {
        let cat = self.cfg.cat;
        let m = cat.seq_mask();
        if !f.crc_ok(&[]) {
            self.rep(Rule::Crc, t, "replay flit CRC".into());
        }
        if dl.srl > 8 {
            self.rep(Rule::PrevRunLen, t, format!("previous command run length x'{:X}'", dl.srl));
        }
        let r_nack = self.s[d].rnack;
        if self.s[d].rrun > 0 && r_nack != dl.nack {
            self.end_stream(d, t);
        }
        if self.s[d].rrun == 0 {
            // first flit of a stream
            self.s[d].rnack = dl.nack;
            self.s[d].r_snap = self.s[d].ack_obs;
            self.s[d].r_pen = None;
            if self.cfg.short_idle && !self.cfg.no_short[d] && !self.s[d].init_stream {
                let want = [(16u8, true), (16, true), (16, true), (16, false)];
                let h: Vec<(u8, bool)> = self.s[d].hist4.iter().copied().collect();
                if h != want {
                    self.rep(Rule::ShortPrefix, t, format!("replay sequence preceded by {h:?}"));
                }
            }
        }
        let start = f.replay_start(cat);
        let expect = if dl.nack {
            if self.s[d].cur < self.s[d].hw { self.s[d].cur } else { self.s[d].hw }
        } else {
            self.s[d].r_snap
        } & m;
        self.s[d].r_pen = self.s[d].r_last.map(|x| x.0);
        self.s[d].r_last = Some((start, expect));
        self.s[d].r_srl = dl.srl;
        self.s[d].r_t_last = t;
        self.s[d].rrun += 1;
        // acknowledge sequence number
        let want = self.shadow_count(1 - d, t);
        let want = if cat == Cat::Dl31 { want & m } else { want.wrapping_sub(1) & m };
        let got = f.replay_ack(cat);
        // a replay flit acknowledges everything received so far
        let good = self.shadow_count(1 - d, t);
        if self.s[d].ack_sent < good {
            self.s[d].ack_sent = good;
        }
        if got != want {
            self.rep(Rule::AckSeq, t, format!("acknowledge sequence number {got} (receiver sequence count says {want})"));
        }
        if dl.nack {
            // NACK without an error of the receiver of the same side
            let sh = &mut self.sh[1 - d];
            let consume = sh.nack_credit.is_some_and(|a| a <= t);
            let continuing = self.s[d].rrun > 1;
            if consume {
                sh.nack_credit = None;
                sh.nack_due = None;
            } else if !continuing {
                self.rep(Rule::NackSpurious, t, "NACK without a CRC error found by the receiver".into());
            }
        } else {
            self.s[d].answer_due = None;
        }
        if self.sh[d].good_replay {
            self.push_obs(1 - d, t, SLOT_PS, Obs::AckSeq(got));
            if dl.nack && self.s[d].rrun == 1 {
                self.push_obs(1 - d, t, SLOT_PS, Obs::Nack);
            }
        }
        self.pm(d, t, f.replay_pm());
        self.recal(d, t, dl);
    }

    fn end_stream(&mut self, d: usize, t: Ps) {
        let n = self.s[d].rrun;
        let cat = self.cfg.cat;
        let m = cat.seq_mask();
        if (n as u64) < limu("n_replay", N_REPLAY as u64) {
            self.rep(Rule::ReplayMin, t, format!("replay sequence of {n} flits"));
        }
        if n >= 2 {
            if let (Some(p), Some((l, _))) = (self.s[d].r_pen, self.s[d].r_last) {
                if p != l {
                    let tl = self.s[d].r_t_last;
                    self.rep(Rule::ReplayLast, tl, format!("starting sequence number {p} in the penultimate and {l} in the last replay flit"));
                }
            }
        }
        if let Some((l, e)) = self.s[d].r_last {
            if l != e {
                let tl = self.s[d].r_t_last;
                self.rep(Rule::ReplayStartSeq, tl, format!("last replay flit starts at {l}, expected {e} ({})", if self.s[d].rnack { "NACK" } else { "acknowledge pointer" }));
            }
        }
        let srl = self.s[d].r_srl;
        if let Some((l, _)) = self.s[d].r_last {
            if !self.s[d].rnack {
                let hw = self.s[d].hw;
                self.s[d].cur = near(l, hw, m).min(hw);
            }
        }
        // the flits after the sequence: previous command run length says how many data flits come first
        self.s[d].rem = srl.min(8);
        self.s[d].from_replay = srl > 0;
        self.s[d].acc.clear();
        self.s[d].expect_dl = false;
        self.s[d].rrun = 0;
        self.s[d].stall_ctx = false;
        self.s[d].r_last = None;
        self.s[d].r_pen = None;
        self.s[d].init_stream = false;
    }

    /// A TL flit (control or data) of the stream: first transmission or replay.
    fn tl_flit(&mut self, d: usize, t: Ps, f: &Flit) {
        let sig = tl_sig(f);
        let s = &mut self.s[d];
        let seq = s.cur as usize;
        if s.cur < s.hw {
            if s.orig[seq] != sig {
                self.rep(Rule::ReplayData, t, format!("replayed flit of sequence number {seq} differs from the original"));
            }
            self.s[d].cur += 1;
        } else {
            if s.hw == s.ack_obs {
                s.last_prog = t;
            }
            s.orig.push(sig);
            s.hw += 1;
            s.cur += 1;
            let out = s.hw - s.ack_obs;
            if out as i64 > lim("buf_depth", self.cfg.buf_depth as i64) {
                self.rep(Rule::BufFull, t, format!("{out} unacknowledged TL flits, replay buffer depth {}", self.cfg.buf_depth));
            }
        }
    }

    // ---- acknowledgements ----

    fn shadow_count(&self, sh: usize, t: Ps) -> u64 {
        self.sh[sh].hist.iter().rev().find(|(a, _)| *a <= t).map_or(0, |x| x.1)
    }

    fn acks(&mut self, d: usize, t: Ps, dl: &Dlc) {
        let k = dl.ack as u64;
        let good = self.shadow_count(1 - d, t);
        let sent = self.s[d].ack_sent + k;
        if sent > good {
            self.rep(Rule::AckOver, t, format!("{sent} flits acknowledged in total, {good} accepted"));
        }
        self.s[d].ack_sent = sent;
        // late acknowledgements
        let w = limu("ack_window", self.cfg.ack_window);
        let (pending, clear) = (self.sh[1 - d].pending, self.sh[1 - d].pend_clear);
        if !pending && t >= w && t - w >= clear {
            let due = self.shadow_count(1 - d, t - w);
            if due > sent {
                if !self.s[d].ack_late {
                    self.s[d].ack_late = true;
                    self.rep(Rule::AckLate, t, format!("{due} flits accepted by {} ps ago, {sent} acknowledged", w));
                }
            } else {
                self.s[d].ack_late = false;
            }
        }
        if self.sh[d].accepted {
            self.push_obs(1 - d, t, SLOT_PS, Obs::AckCount(k));
        }
    }

    // ---- deadlines evaluated at a beat of side d ----

    fn deadlines(&mut self, d: usize, t: Ps, is_flit: bool) {
        // NACK start (the receiver of the opposite stream found an error)
        if let Some(due) = self.sh[1 - d].nack_due {
            if t > due {
                self.sh[1 - d].nack_due = None;
                self.rep(Rule::NackStart, t, format!("no NACK replay sequence by {due} ps"));
            }
        }
        if let Some((due, code)) = self.echo_due
            && t > due
        {
            self.echo_due = None;
            self.rep(Rule::PmEcho, t, format!("no device echo of the power management message {code:04b} by {due} ps"));
        }
        if let Some(due) = self.s[d].answer_due {
            if t > due {
                self.s[d].answer_due = None;
                self.rep(Rule::ReplayAnswer, t, format!("no replay sequence without NACK by {due} ps"));
            }
        }
        if is_flit && self.s[d].ph == Ph::Run {
            let fp = limu("fp_timeout", self.cfg.fp_timeout);
            let s = &self.s[d];
            let unacked = s.hw > s.ack_obs;
            let sh = &self.sh[1 - d];
            if !s.fp_reported && ((unacked && t > s.last_prog + fp) || (sh.pending && t > sh.pend_since + fp)) {
                self.s[d].fp_reported = true;
                self.rep(Rule::FwdProgress, t, "no forward progress and no retraining".into());
            }
        }
    }

    // ---- shadow receiver ----

    fn shadow(&mut self, d: usize, t: Ps, dur: Ps, f: &Flit, hit: bool) {
        let cat = self.cfg.cat;
        let m = cat.seq_mask();
        let a = t + dur;
        let kind = f.kind();
        let window = limu("nack_window", self.cfg.nack_window);
        let sh = &mut self.sh[d];
        sh.accepted = false;
        sh.good_replay = false;
        if kind == Kind::Replay && !hit && f.crc_ok(&[]) {
            sh.good_replay = true;
            let dl = f.fields(cat);
            let mut update = !sh.pending;
            if sh.pending {
                if dl.nack {
                    sh.run = 0;
                } else {
                    sh.run += 1;
                    if sh.run >= N_REPLAY {
                        sh.pending = false;
                        sh.pend_clear = a;
                        update = true;
                    }
                }
            }
            if update {
                sh.cur = near(f.replay_start(cat), sh.count, m);
                sh.rem = dl.srl.min(8);
                sh.acc.clear();
                sh.acc_hit = false;
            }
            return;
        }
        if sh.pending {
            sh.run = 0;
            return;
        }
        if sh.rem > 0 {
            sh.acc.push(*f);
            sh.acc_hit |= hit;
            sh.rem -= 1;
            return;
        }
        let prior: Vec<Flit> = if matches!(kind, Kind::Ctl(_)) { sh.acc.clone() } else { vec![] };
        let bad = hit || (matches!(kind, Kind::Ctl(_)) && sh.acc_hit) || !f.crc_ok(&prior);
        if bad {
            sh.pending = true;
            sh.pend_since = t;
            sh.run = 0;
            sh.acc.clear();
            sh.acc_hit = false;
            sh.rem = 0;
            sh.nack_credit = Some(a);
            sh.nack_due = Some(a + window);
            return;
        }
        match kind {
            Kind::Ctl(rl) => {
                sh.accepted = true;
                let n = sh.acc.len() as u64;
                let seq = sh.cur + n;
                if seq + 1 > sh.count {
                    sh.count = seq + 1;
                    sh.hist.push((a, sh.count));
                }
                sh.cur = seq + 1;
                sh.acc.clear();
                sh.rem = rl;
            }
            Kind::Idle => {
                sh.accepted = true;
                let dl = f.fields(cat);
                if !dl.stalled && dl.srl > 0 && dl.srl <= 8 {
                    sh.rem = dl.srl;
                }
            }
            _ => {}
        }
    }

    // ---- power management and recalibration (DL 3.1) ----

    fn pm(&mut self, d: usize, t: Ps, code: u8) {
        if self.cfg.cat != Cat::Dl31 {
            return;
        }
        if code > 9 || (!self.cfg.pm_enabled && code != 0) {
            self.rep(Rule::PmCode, t, format!("power management message {code:04b}"));
            return;
        }
        let prev = self.s[d].pm_last;
        let retr = self.s[d].retrained_since_pm;
        // dead cycles after a switch message (7.2 Note 1): the running width message may not come before they are over
        if let Some((from, until)) = self.s[d].pm_dead
            && t >= from
            && t < until
            && matches!(code, 1..=3)
        {
            self.rep(Rule::PmDead, t, format!("running width message {code:04b} {} ps into dead cycles of {} ps", t - from, until - from));
        }
        if matches!(code, 8 | 9) && prev != Some(code) {
            self.s[d].pm_dead = Some((t + SLOT_PS, t + SLOT_PS + limu("pm_dead", DEAD_PS)));
        }
        let proc = matches!(code, 4 | 5 | 8 | 9);
        if d == D2H && proc && self.host_proc != Some(code) {
            self.rep(Rule::PmInit, t, format!("device sends {code:04b} but the host's last procedure message is {:?}", self.host_proc));
        }
        if d == H2D && proc && prev != Some(code) {
            self.host_proc = Some(code);
            self.echo_due = Some((t + SLOT_PS + limu("echo_window", self.cfg.echo_window), code));
            if self.cfg.recal && (matches!(self.s[H2D].recal_cur, 2 | 3) || self.s[D2H].recal_cur != 0) {
                self.rep(Rule::PmRecalExcl, t, format!("width change {code:04b} during a recalibration"));
            }
        }
        if d == D2H && self.echo_due.map(|e| e.1) == Some(code) {
            self.echo_due = None;
        }
        if d == D2H && matches!(code, 6 | 7) {
            self.quick = true;
        }
        if let Some(p) = prev {
            // legal successors (Table 5-3 and the examples of section 7)
            let ok = p == code
                || matches!((p, code), (3, 8) | (8, 2) | (2, 9) | (9, 1) | (1, 4) | (4, 6) | (6, 2) | (2, 5) | (5, 7) | (7, 3) | (0, 1..=3))
                || (code == 3 && retr)
                || (code == 2 && retr && matches!(p, 4 | 6));
            if !ok {
                self.rep(Rule::PmSeq, t, format!("power management message {p:04b} followed by {code:04b}"));
            }
        }
        self.s[d].pm_last = Some(code);
        self.s[d].retrained_since_pm = false;
    }

    fn recal(&mut self, d: usize, t: Ps, dl: &Dlc) {
        if self.cfg.cat != Cat::Dl31 {
            return;
        }
        let v = dl.recal;
        let prev = self.s[d].recal_cur;
        self.s[d].recal_cur = v;
        if d == D2H && v != 0 {
            let host = self.s[H2D].recal_cur;
            if !(matches!(host, 2 | 3) && v == host) {
                self.rep(Rule::Recal, t, format!("device Recal Info {:02b} while the host sends {:02b}", v, host));
            }
        }
        if !self.cfg.recal {
            return;
        }
        let active = |x: u8| matches!(x, 2 | 3);
        if d == D2H {
            if active(prev) && v == 0 {
                self.s[D2H].rc_dev_done = true;
            }
            return;
        }
        if !active(prev) && active(v) {
            if v == self.s[H2D].rc_last_start {
                self.rep(Rule::RecalSeq, t, format!("recalibration started with {v:02b} twice in a row"));
            }
            self.s[H2D].rc_last_start = v;
            self.s[D2H].rc_dev_done = false;
            if matches!(self.s[H2D].pm_last, Some(4 | 5 | 8 | 9)) || matches!(self.s[D2H].pm_last, Some(6 | 7)) {
                self.rep(Rule::PmRecalExcl, t, format!("recalibration started during a width change (host message {:?}, device message {:?})", self.s[H2D].pm_last, self.s[D2H].pm_last));
            }
        } else if active(prev) && !active(v) {
            if !self.s[D2H].rc_dev_done {
                self.rep(Rule::RecalSeq, t, "recalibration ended before the device sent 00".into());
            }
            self.s[H2D].rc_done += 1;
        }
        if !active(v) {
            let lanes = if self.cfg.x4ol { 4 } else { 8 };
            let want = if self.s[H2D].rc_done % lanes == 0 { 1 } else { 0 };
            if v != want {
                self.rep(Rule::RecalLane, t, format!("host sends Recal Info {v:02b} with {} recalibrations done (next lane {}): {want:02b} expected", self.s[H2D].rc_done, self.s[H2D].rc_done % lanes));
            }
        }
    }
}
