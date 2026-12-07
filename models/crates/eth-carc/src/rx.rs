// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Carcilator monitors of the receive side state machines: a testbench is the line (and the remote end), a SystemVerilog reference receiver (rtl/eth_ref) is the device under test,
//! and the monitor compares what the receiver shows with the models and judges of crates/eth. They are CLOCKED and sample the stimulus and the receiver's outputs once per evaluation
//! (the signals the receiver saw at the clock edge and the state it shows after the previous edge); a mismatch reports the rule of the model (ETH-R8, R9, ...).
//!
//! * `EthAnRxMon`: backplane auto-negotiation, resolution of technology and FEC (ETH-A12, A13), the arbitration diagram (ETH-A14) and the transmission of next pages (ETH-A15) of `eth_an_rx.sv`.
//! * `EthEeeRxMon`: the LPI receive diagram of the 10GBASE-R PCS (ETH-E7) of `eth_eee_rx.sv`.
//! * `EthMlRxMon4` / `EthMlRxMon20`: the lane block lock, alignment marker lock and deskew status of the 40GBASE-R / 100GBASE-R PCS (ETH-L8, L6, L7) of `eth_ml_rx.sv`.
//! * `EthRsDecMon`: the RS(528,514) / RS(544,514) decoder (ETH-S8) and the 25GBASE-R decoder (ETH-Q5, `Q25 = 1`) of `eth_rs_dec.sv`.
//! * `EthFecRxMon`: the BASE-R FEC receive side (ETH-F4 error indication, ETH-F5 burst correction, ETH-F6 lock diagram) of `eth_fec_rx.sv`.
//! * `EthKrMon`: the 10GBASE-KR training frame lock (ETH-R8) and training diagram (ETH-R9, max_wait_timer 500 ms, wait_timer 100 .. 300 frames) of `eth_kr_fsm.sv`.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::an::{ArbInput, ArbJudge, ArbState, BasePage, Fec, NextPage, NextPageChecker, ResolutionJudge};
use eth::eee::{LpiRxJudge, RxInput};
use eth::fec74::{self, Outcome, Phy};
use eth::fecchk::FecRxJudge;
use eth::mlpcs::{Kind, RxJudge, RxSample, am_shape};
use eth::rsfec::RsRxJudge;
use eth::rsfec25::Rs25RxJudge;
use eth::pcs::Block;
use eth::rules::{Log, PinRule};
use eth::train::{TrainJudge, TrainState};

fn tstate(s: u64) -> TrainState {
    match s {
        0 => TrainState::Initialize,
        1 => TrainState::SendTraining,
        2 => TrainState::TrainLocal,
        3 => TrainState::TrainRemote,
        4 => TrainState::LinkReady,
        5 => TrainState::SendData,
        _ => TrainState::Failure,
    }
}

#[derive(Clone, Copy)]
struct KrIn {
    t: u64,
    enable: bool,
    mk: bool,
    trained: bool,
    ready: bool,
    lock: bool,
}

pub struct EthKrMon {
    rep: Reporter,
    judge: TrainJudge,
    prev: Option<KrIn>,
    pins: Log<PinRule>,
    printed: [usize; 3],
    i: [usize; 7],
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    transitions: u64,
    last_state: Option<u64>,
    ticks: u64,
    started: bool,
    done: bool,
}

impl Foreign for EthKrMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let wait = init.plusarg("WAITF=").and_then(|v| v.parse().ok()).unwrap_or(150);
        EthKrMon {
            rep: Reporter::new(init),
            judge: TrainJudge::new(wait),
            prev: None,
            pins: Log::default(),
            printed: [0; 3],
            i: [idx_in(init, "enable"), idx_in(init, "marker_valid"), idx_in(init, "rx_trained"), idx_in(init, "remote_ready"), idx_in(init, "state"), idx_in(init, "frame_lock"), idx_in(init, "ext_done")],
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 20) as u64,
            cool_left: None,
            transitions: 0,
            last_state: None,
            ticks: 0,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on a training signal".into());
                } else {
                    let v = |k: usize| io.input_u64(self.i[k]);
                    let (state, lock) = (v(4), v(5) & 1 == 1);
                    self.ticks += 1;
                    if self.last_state.is_some_and(|s| s != state) {
                        self.transitions += 1;
                    }
                    self.last_state = Some(state);
                    if let Some(p) = self.prev {
                        // the lock the receiver shows now is the effect of the marker it tested one frame ago, its state the effect of the inputs of that frame
                        self.judge.marker(t, p.mk, lock);
                        self.judge.step(p.t, p.enable, p.lock, p.trained, p.ready, true, tstate(state));
                    }
                    self.prev = Some(KrIn { t, enable: v(0) & 1 == 1, mk: v(1) & 1 == 1, trained: v(2) & 1 == 1, ready: v(3) & 1 == 1, lock });
                }
                report_new(io, &mut self.rep, &self.judge.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                if !x && io.input_u64(self.i[6]) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let st = self.last_state.unwrap_or(0);
                        let counters = format!("ticks={} transitions={} senddata={} failed={} rules=[{}]", self.ticks, self.transitions, u8::from(st == 5), u8::from(st == 6), self.rep.counts());
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the training signals ({counters})")) };
                        finish(io, "ETH", &name, res);
                    }
                    Some(n) => self.cool_left = Some(n - 1),
                    None => {}
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

// ------------------------------------------------------------------------------------------------ auto-negotiation

fn arb_state(s: u64) -> ArbState {
    match s {
        0 => ArbState::Enable,
        1 => ArbState::AbilityDetect,
        2 => ArbState::AckDetect,
        3 => ArbState::CompleteAck,
        4 => ArbState::NextPageWait,
        5 => ArbState::GoodCheck,
        6 => ArbState::Good,
        _ => ArbState::TransmitDisable,
    }
}

pub struct EthAnRxMon {
    rep: Reporter,
    kind: i64,
    res: ResolutionJudge,
    arb: ArbJudge,
    np: Option<NextPageChecker>,
    prev: Option<(u64, u64)>,
    pins: Log<PinRule>,
    printed: [usize; 4],
    i_in: usize,
    i_out: usize,
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    // counters
    n: u64,
    hcds: u32,
    fec: [u64; 3],
    states: u32,
    nulls: u64,
    started: bool,
    done: bool,
}

impl Foreign for EthAnRxMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthAnRxMon {
            rep: Reporter::new(init),
            kind: param(init, "KIND", 0),
            res: ResolutionJudge::new(),
            arb: ArbJudge::new(),
            np: None,
            prev: None,
            pins: Log::default(),
            printed: [0; 4],
            i_in: idx_in(init, "in0"),
            i_out: idx_in(init, "out0"),
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 40) as u64,
            cool_left: None,
            n: 0,
            hcds: 0,
            fec: [0; 3],
            states: 0,
            nulls: 0,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = io.input_has_x(self.i_in) || io.input_has_x(self.i_out) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on an auto-negotiation signal".into());
                } else {
                    let (inp, out) = (io.input_u64(self.i_in), io.input_u64(self.i_out));
                    if let Some((pin, ptime)) = self.prev {
                        self.n += 1;
                        // the outputs now are the effect of the inputs of the previous evaluation
                        match self.kind {
                            0 => {
                                let (local, lp) = ((pin & 0xFF_FFFF) as u32, (pin >> 24 & 0xFF_FFFF) as u32);
                                let (fl, fp) = ((pin >> 48 & 15) as u8, (pin >> 52 & 15) as u8);
                                let valid = out & 1 == 1;
                                let h = (out >> 1 & 31) as u8;
                                let f = match out >> 6 & 3 {
                                    0 => Fec::None,
                                    1 => Fec::BaseR,
                                    _ => Fec::Rs,
                                };
                                if valid {
                                    self.hcds |= 1 << h;
                                    self.fec[(out >> 6 & 3).min(2) as usize] += 1;
                                }
                                self.res.judge(ptime, local, lp, fl, fp, valid.then_some(h), f);
                            }
                            1 => {
                                let b = |i: u32| pin >> i & 1 == 1;
                                let i = ArbInput {
                                    ability_match: b(0),
                                    acknowledge_match: b(1),
                                    consistency_match: b(2),
                                    nonce_match: b(3),
                                    ack_nonce_match: false,
                                    ack_finished: b(4),
                                    np_rx: b(5),
                                    np_tx: b(6),
                                    an_receive_idle: b(7),
                                    hcd_link_ok: b(8),
                                    restart: b(9),
                                };
                                self.states |= 1 << (out & 15);
                                self.arb.step(ptime, &i, arb_state(out & 15));
                            }
                            _ => {
                                if out >> 48 & 1 == 1 {
                                    let page = NextPage::from_bits(out & 0xFFFF_FFFF_FFFF);
                                    let base = BasePage { selector: 1, echoed: 0, c: ((pin & 1) as u8) << 1, rf: false, ack: false, np: true, nonce: 0, tech: 0, fec: 0 };
                                    let chk = self.np.get_or_insert_with(|| NextPageChecker::new(&base));
                                    chk.page(t, &page, pin >> 1 & 1 == 1);
                                    if page.mp && page.code == 1 {
                                        self.nulls += 1;
                                    }
                                }
                            }
                        }
                    }
                    self.prev = Some((inp, t));
                }
                report_new(io, &mut self.rep, &self.res.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.arb.log, &mut self.printed[1]);
                if let Some(c) = &self.np {
                    report_new(io, &mut self.rep, &c.log, &mut self.printed[2]);
                }
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[3]);
                if !x && io.input_u64(self.i_ext) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let counters = format!(
                            "evals={} hcds={} fec_none={} fec_baser={} fec_rs={} states={} nulls={} rules=[{}]",
                            self.n,
                            self.hcds.count_ones(),
                            self.fec[0],
                            self.fec[1],
                            self.fec[2],
                            self.states.count_ones(),
                            self.nulls,
                            self.rep.counts()
                        );
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the auto-negotiation signals ({counters})")) };
                        finish(io, "ETH", &name, res);
                    }
                    Some(n) => self.cool_left = Some(n - 1),
                    None => {}
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

// ------------------------------------------------------------------------------------------------ EEE LPI receive

pub struct EthEeeRxMon {
    rep: Reporter,
    judge: LpiRxJudge,
    prev: Option<(u64, RxInput)>,
    pins: Log<PinRule>,
    printed: [usize; 2],
    i: [usize; 8],
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    last: (bool, bool, bool),
    evals: u64,
    sleeps: u64,
    quiets: u64,
    fails: u64,
    started: bool,
    done: bool,
}

impl Foreign for EthEeeRxMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthEeeRxMon {
            rep: Reporter::new(init),
            judge: LpiRxJudge::new(),
            prev: None,
            pins: Log::default(),
            printed: [0; 2],
            i: [
                idx_in(init, "energy"),
                idx_in(init, "lock"),
                idx_in(init, "li"),
                idx_in(init, "other"),
                idx_in(init, "lpi_active"),
                idx_in(init, "quiet"),
                idx_in(init, "block_lock"),
                idx_in(init, "ext_done"),
            ],
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 100) as u64,
            cool_left: None,
            last: (false, false, true),
            evals: 0,
            sleeps: 0,
            quiets: 0,
            fails: 0,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on an EEE signal".into());
                } else {
                    let v = |k: usize| io.input_u64(self.i[k]) & 1 == 1;
                    let (act, q, bl) = (v(4), v(5), v(6));
                    if let Some((pt, pi)) = self.prev {
                        self.evals += 1;
                        self.judge.sample(pt, &pi, act, q, bl);
                        if act && !self.last.0 {
                            self.sleeps += 1;
                        }
                        if q && !self.last.1 {
                            self.quiets += 1;
                        }
                        if !bl && self.last.2 {
                            self.fails += 1;
                        }
                    }
                    self.last = (act, q, bl);
                    self.prev = Some((t, RxInput { energy: v(0), block_lock: v(1), li: v(2), other: v(3) }));
                }
                report_new(io, &mut self.rep, &self.judge.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                if !x && io.input_u64(self.i[7]) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let counters = format!("evals={} sleeps={} quiets={} link_fails={} wake_errors={} rules=[{}]", self.evals, self.sleeps, self.quiets, self.fails, self.judge.model.wake_errors, self.rep.counts());
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the EEE signals ({counters})")) };
                        finish(io, "ETH", &name, res);
                    }
                    Some(n) => self.cool_left = Some(n - 1),
                    None => {}
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

// ------------------------------------------------------------------------------------------------ multi-lane PCS receive

pub struct EthMlRxMon<const N: usize> {
    rep: Reporter,
    kind: Kind,
    judge: RxJudge,
    pins: Log<PinRule>,
    printed: [usize; 2],
    i: [usize; 5],
    o_viol: usize,
    o_done: usize,
    max_rounds: u64,
    clocks: u64,
    prev: Option<Vec<(bool, Option<[u8; 3]>)>>,
    mt: Vec<u64>,
    fresh: Vec<bool>,
    numbers: Vec<Option<usize>>,
    last_aml: u64,
    last_bl: u64,
    rounds: u64,
    aligned: u64,
    am_locks: u64,
    am_unlocks: u64,
    bl_unlocks: u64,
    started: bool,
    done: bool,
}

pub type EthMlRxMon4 = EthMlRxMon<4>;
pub type EthMlRxMon20 = EthMlRxMon<20>;

impl<const N: usize> Foreign for EthMlRxMon<N> {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let kind = if N == 4 { Kind::G40 } else { Kind::G100 };
        EthMlRxMon {
            rep: Reporter::new(init),
            kind,
            judge: RxJudge::new(kind),
            pins: Log::default(),
            printed: [0; 2],
            i: [idx_in(init, "hdr"), idx_in(init, "data"), idx_in(init, "bl"), idx_in(init, "aml"), idx_in(init, "align")],
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            max_rounds: param(init, "MAXR", 100_000) as u64,
            clocks: 0,
            prev: None,
            mt: vec![0; N],
            fresh: vec![false; N],
            numbers: vec![None; N],
            last_aml: 0,
            last_bl: 0,
            rounds: 0,
            aligned: 0,
            am_locks: 0,
            am_unlocks: 0,
            bl_unlocks: 0,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the PCS lanes or the receiver outputs".into());
                } else {
                    let h = io.input_u64(self.i[0]);
                    let d: Vec<u64> = io.input(self.i[1]).val_plane().to_vec();
                    let (bl, aml, align) = (io.input_u64(self.i[2]), io.input_u64(self.i[3]), io.input_u64(self.i[4]) & 1 == 1);
                    if let Some(prev) = self.prev.take() {
                        // the receiver's outputs now are the effect of the blocks of the clock before
                        for (l, (sh_valid, am)) in prev.iter().enumerate() {
                            self.judge.sample(t, &RxSample { lane: l, sh_valid: *sh_valid, am: *am, block_lock: bl >> l & 1 == 1, am_lock: aml >> l & 1 == 1 });
                            if let Some(m) = am {
                                self.mt[l] = self.clocks - 1;
                                self.fresh[l] = true;
                                self.numbers[l] = self.kind.table().iter().position(|x| x == m);
                            }
                        }
                        if self.fresh.iter().all(|&f| f) {
                            let (lo, hi) = (self.mt.iter().min().copied().unwrap_or(0), self.mt.iter().max().copied().unwrap_or(0));
                            let locks: Vec<bool> = (0..N).map(|l| aml >> l & 1 == 1).collect();
                            self.judge.align(t, self.kind, &locks, &self.numbers, (hi - lo) * 66, align);
                            self.rounds += 1;
                            self.aligned += u64::from(align);
                            self.fresh.iter_mut().for_each(|f| *f = false);
                        }
                    }
                    self.am_locks += (aml & !self.last_aml).count_ones() as u64;
                    self.am_unlocks += (self.last_aml & !aml).count_ones() as u64;
                    self.bl_unlocks += (self.last_bl & !bl).count_ones() as u64;
                    (self.last_aml, self.last_bl) = (aml, bl);
                    self.prev = Some(
                        (0..N)
                            .map(|l| {
                                let hh = (h >> (2 * l) & 3) as u8;
                                let b = Block { hdr: hh, payload: d[l] };
                                ((hh & 1) != (hh >> 1 & 1), am_shape(&b).map(|(m, _)| m))
                            })
                            .collect(),
                    );
                    self.clocks += 1;
                }
                report_new(io, &mut self.rep, &self.judge.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                if self.clocks >= self.max_rounds {
                    self.done = true;
                    let counters = format!(
                        "clocks={} rounds={} aligned={} am_locks={} am_unlocks={} bl_unlocks={} rules=[{}]",
                        self.clocks,
                        self.rounds,
                        self.aligned,
                        self.am_locks,
                        self.am_unlocks,
                        self.bl_unlocks,
                        self.rep.counts()
                    );
                    let name = self.rep.name.clone();
                    let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the PCS lanes ({counters})")) };
                    finish(io, "ETH", &name, res);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

// ------------------------------------------------------------------------------------------------ RS-FEC decoder

pub struct EthRsDecMon {
    rep: Reporter,
    n: usize,
    q25: bool,
    s8: RsRxJudge,
    q5: Rs25RxJudge,
    pins: Log<PinRule>,
    printed: [usize; 3],
    i: [usize; 6],
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    words: u64,
    corrected: u64,
    flagged: u64,
    started: bool,
    done: bool,
}

fn syms(w: &[u64], count: usize) -> Vec<u16> {
    (0..count)
        .map(|i| {
            let bit = 10 * i;
            let (a, o) = (bit / 64, bit % 64);
            let lo = w.get(a).copied().unwrap_or(0) >> o;
            let hi = if o > 54 { w.get(a + 1).copied().unwrap_or(0) << (64 - o) } else { 0 };
            ((lo | hi) & 0x3FF) as u16
        })
        .collect()
}

impl Foreign for EthRsDecMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let n = param(init, "N", 528) as usize;
        EthRsDecMon {
            rep: Reporter::new(init),
            n,
            q25: param(init, "Q25", 0) != 0,
            s8: RsRxJudge::new(n),
            q5: Rs25RxJudge::new(),
            pins: Log::default(),
            printed: [0; 3],
            i: [idx_in(init, "sent"), idx_in(init, "rx"), idx_in(init, "msg"), idx_in(init, "flagged"), idx_in(init, "valid"), idx_in(init, "ext_done")],
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 20) as u64,
            cool_left: None,
            words: 0,
            corrected: 0,
            flagged: 0,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the decoder signals".into());
                } else if io.input_u64(self.i[4]) & 1 == 1 {
                    let w = |k: usize| -> Vec<u64> { io.input(self.i[k]).val_plane().to_vec() };
                    let (sent, rx, msg) = (syms(&w(0), 514), syms(&w(1), self.n), syms(&w(2), 514));
                    let flagged = io.input_u64(self.i[3]) & 1 == 1;
                    self.words += 1;
                    self.flagged += u64::from(flagged);
                    self.corrected += u64::from(!flagged && rx[..514] != sent[..]);
                    if self.q25 {
                        self.q5.codeword(t, &sent, &rx, &msg, flagged);
                    } else {
                        self.s8.codeword(t, &sent, &rx, &msg, flagged);
                    }
                }
                report_new(io, &mut self.rep, &self.s8.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.q5.log, &mut self.printed[1]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
                if !x && io.input_u64(self.i[5]) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let counters = format!("words={} corrected={} flagged={} rules=[{}]", self.words, self.corrected, self.flagged, self.rep.counts());
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the decoder signals ({counters})")) };
                        finish(io, "ETH", &name, res);
                    }
                    Some(n) => self.cool_left = Some(n - 1),
                    None => {}
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

// ------------------------------------------------------------------------------------------------ BASE-R FEC receive

pub struct EthFecRxMon {
    rep: Reporter,
    judge: FecRxJudge,
    pins: Log<PinRule>,
    printed: [usize; 2],
    i: [usize; 6],
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    blocks: u64,
    good: u64,
    corrected: u64,
    uncorrectable: u64,
    locks: u64,
    unlocks: u64,
    last_lock: bool,
    started: bool,
    done: bool,
}

fn bits_of(w: &[u64], count: usize) -> Vec<u8> {
    (0..count).map(|i| (w.get(i / 64).copied().unwrap_or(0) >> (i % 64) & 1) as u8).collect()
}

fn blocks_of(w: &[u64]) -> Vec<eth::pcs::Block> {
    let b = bits_of(w, 32 * 66);
    (0..32)
        .map(|k| {
            let c = &b[66 * k..66 * k + 66];
            let mut p = 0u64;
            for (i, &x) in c[2..].iter().enumerate() {
                p |= u64::from(x) << i;
            }
            eth::pcs::Block { hdr: c[0] | c[1] << 1, payload: p }
        })
        .collect()
}

impl Foreign for EthFecRxMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let phy = if init.plusarg("PHY=").is_some_and(|v| v == "1") { Phy::R40or100 } else { Phy::R10or25 };
        let ind = init.plusarg("IND=").is_none_or(|v| v != "0");
        EthFecRxMon {
            rep: Reporter::new(init),
            judge: FecRxJudge::new(phy, ind),
            pins: Log::default(),
            printed: [0; 2],
            i: [idx_in(init, "sent"), idx_in(init, "rx"), idx_in(init, "out"), idx_in(init, "lock"), idx_in(init, "valid"), idx_in(init, "ext_done")],
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 20) as u64,
            cool_left: None,
            blocks: 0,
            good: 0,
            corrected: 0,
            uncorrectable: 0,
            locks: 0,
            unlocks: 0,
            last_lock: false,
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the FEC signals".into());
                } else if io.input_u64(self.i[4]) & 1 == 1 {
                    let w = |k: usize| -> Vec<u64> { io.input(self.i[k]).val_plane().to_vec() };
                    let (sent, rx, out) = (blocks_of(&w(0)), bits_of(&w(1), 2112), blocks_of(&w(2)));
                    let lock = io.input_u64(self.i[3]) & 1 == 1;
                    let (outcome, _) = fec74::decode_bits(&rx);
                    match outcome {
                        Outcome::Good => self.good += 1,
                        Outcome::Corrected(_) => self.corrected += 1,
                        Outcome::Uncorrectable => self.uncorrectable += 1,
                    }
                    self.blocks += 1;
                    self.judge.block(t, &sent, &rx, &out);
                    self.judge.lock(t, outcome == Outcome::Good, lock);
                    self.locks += u64::from(lock && !self.last_lock);
                    self.unlocks += u64::from(!lock && self.last_lock);
                    self.last_lock = lock;
                }
                report_new(io, &mut self.rep, &self.judge.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                if !x && io.input_u64(self.i[5]) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let counters = format!(
                            "blocks={} good={} corrected={} uncorrectable={} locks={} unlocks={} rules=[{}]",
                            self.blocks,
                            self.good,
                            self.corrected,
                            self.uncorrectable,
                            self.locks,
                            self.unlocks,
                            self.rep.counts()
                        );
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the FEC signals ({counters})")) };
                        finish(io, "ETH", &name, res);
                    }
                    Some(n) => self.cool_left = Some(n - 1),
                    None => {}
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}
