// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthT136Mon` and `EthT136Tick`: the Carcilator monitors of the PAM4 link training (IEEE 802.3-2022 136.8.11, variant 802.3ck 162.8.11), rules ETH-K1 .. K23 of `eth::train136`.
//!
//! * `EthT136Mon` (CLOCKED, one PAM4 symbol of each of the two directions per UI clock): finds the frame markers, runs the training frame lock diagram per direction, `TrainChecker136`
//!   on every frame (K1 .. K8), and per frame pair `Handshake136` (K10, K11, K13), the lock bit judge (K9) and the `ResponseModel` (K12) of each node. Parameters `V162`, `LANE_A`, `LANE_B`
//!   (the polynomial identifiers), `COOL`; plusarg `+WIN=n` (the response window in frames, default 3).
//! * `EthT136Tick` (CLOCKED, one evaluation per training frame): the state of both PMD control functions and what they exchange; `PmdJudge` (K15 .. K19, K22, K23), `LockJudge` (K14),
//!   `RemoteRuns` (K20), `LockDeadline` (K21, Clause 162 only), the handshake, lock bit and response judges as above (K9 .. K13). Time comes from the simulation (`io.time()`), the frame
//!   clock period is a plusarg of the testbench. Ends `COOL` frames after both nodes are in SEND_DATA or TRAINING_FAILED.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::rules::{Log, PinRule, Train136Rule};
use eth::train136::*;

fn variant(init: &Init<'_>) -> Variant {
    if param(init, "V162", 0) != 0 { Variant::Cl162 } else { Variant::Cl136 }
}

fn win(init: &Init<'_>) -> u64 {
    init.plusarg("WIN=").and_then(|v| v.parse().ok()).unwrap_or(3)
}

fn marker_syms() -> Vec<u8> {
    (0..MARKER_SYM).map(|i| if i < 16 { 3 } else { 0 }).collect()
}

/// One direction of the symbol level monitor: marker search, the lock diagram per frame, the frame checker.
struct SymDir {
    buf: Vec<u8>,
    aligned: bool,
    lock: FrameLock136,
    chk: TrainChecker136,
    frames: Vec<Parsed>,
    lock_after: Vec<bool>,
    times: Vec<u64>,
}

impl SymDir {
    fn new(v: Variant, lane: usize) -> SymDir {
        SymDir { buf: Vec::new(), aligned: false, lock: FrameLock136::default(), chk: TrainChecker136::new(v, lane, default_seed(lane)), frames: Vec::new(), lock_after: Vec::new(), times: Vec::new() }
    }

    fn push(&mut self, t: u64, s: u8) {
        self.buf.push(s);
        if !self.aligned {
            if self.buf.len() > MARKER_SYM {
                self.buf.remove(0);
            }
            if self.buf.len() == MARKER_SYM && self.buf == marker_syms() {
                self.aligned = true;
            }
            return;
        }
        if self.buf.len() == FRAME_SYM {
            let valid = self.buf[..MARKER_SYM] == marker_syms()[..];
            let slip = self.lock.marker(valid);
            self.lock_after.push(self.lock.frame_lock);
            let p = self.chk.frame(t, &self.buf);
            self.frames.push(p);
            self.times.push(t);
            self.buf.clear();
            if slip {
                self.aligned = false;
            }
        }
    }
}

pub struct EthT136Mon {
    rep: Reporter,
    d: [SymDir; 2],
    hs: [Handshake136; 2],
    model: [ResponseModel; 2],
    last_ctl: [u16; 2],
    log: Log<Train136Rule>,
    win: u64,
    paired: usize,
    checked: u64,
    pins: Log<PinRule>,
    printed: [usize; 7],
    i_sym: [usize; 2],
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
}

impl Foreign for EthT136Mon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let v = variant(init);
        EthT136Mon {
            rep: Reporter::new(init),
            d: [SymDir::new(v, param(init, "LANE_A", 0) as usize), SymDir::new(v, param(init, "LANE_B", 1) as usize)],
            hs: [Handshake136::new(v), Handshake136::new(v)],
            model: [ResponseModel::new(v), ResponseModel::new(v)],
            last_ctl: [0; 2],
            log: Log::default(),
            win: win(init),
            paired: 0,
            checked: 0,
            pins: Log::default(),
            printed: [0; 7],
            i_sym: [idx_in(init, "sym_a"), idx_in(init, "sym_b")],
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 3000) as u64,
            cool_left: None,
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
            let x = self.i_sym.iter().any(|&p| io.input_has_x(p)) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on a training symbol stream".into());
                } else {
                    for n in 0..2 {
                        let s = io.input_u64(self.i_sym[n]) as u8 & 3;
                        self.d[n].push(t, s);
                    }
                    while self.paired < self.d[0].frames.len().min(self.d[1].frames.len()) {
                        self.pair(self.paired);
                        self.paired += 1;
                    }
                }
                let mut k = 0;
                for n in 0..2 {
                    report_new(io, &mut self.rep, &self.d[n].chk.log, &mut self.printed[k]);
                    k += 1;
                    report_new(io, &mut self.rep, &self.hs[n].log, &mut self.printed[k]);
                    k += 1;
                }
                report_new(io, &mut self.rep, &self.log, &mut self.printed[4]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[5]);
                if !x && io.input_u64(self.i_ext) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let count = |m: Mode| self.d.iter().flat_map(|d| d.frames.iter()).filter(|f| f.pattern == Some(m)).count();
                        let counters = format!(
                            "frames_a={} frames_b={} handshakes={} checked={} pam2={} pam4={} precoded={} lock_a={} lock_b={} rules=[{}]",
                            self.d[0].frames.len(),
                            self.d[1].frames.len(),
                            self.hs[0].handshakes + self.hs[1].handshakes,
                            self.checked,
                            count(Mode::Pam2),
                            count(Mode::Pam4),
                            count(Mode::Pam4Pre),
                            u8::from(self.d[0].lock.frame_lock),
                            u8::from(self.d[1].lock.frame_lock),
                            self.rep.counts()
                        );
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the training symbol streams ({counters})")) };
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

impl EthT136Mon {
    /// Frame `n` of both directions is complete.
    fn pair(&mut self, n: usize) {
        let t = self.d[0].times[n].max(self.d[1].times[n]);
        let (a, b) = (self.d[0].frames[n].clone(), self.d[1].frames[n].clone());
        if a.coding_ok && b.coding_ok {
            self.hs[0].frame(t, a.ctl, b.sts);
            self.hs[1].frame(t, b.ctl, a.sts);
        }
        for x in 0..2 {
            let y = 1 - x;
            let me = self.d[x].frames[n].clone();
            // the receiver of node x locks on the stream of y: its lock after the frames n - 2 and n - 1 bounds the lock bit of the status field of frame n (the status of a frame is composed
            // from the lock known one frame period earlier)
            let la = |m: usize| self.d[y].lock_after.get(m).copied().unwrap_or(false);
            let ok = (n >= 1 && la(n - 1)) || (n >= 2 && la(n - 2));
            if me.coding_ok {
                lock_bit(&mut self.log, t, me.sts, ok);
            }
            if n >= 1 {
                let part = self.d[y].frames[n - 1].clone();
                if part.coding_ok {
                    self.last_ctl[x] = part.ctl;
                }
                let lk = n >= 2 && la(n - 2);
                self.model[x].step(self.last_ctl[x], lk);
                if me.coding_ok {
                    self.model[x].check(&mut self.log, t, me.sts, self.win);
                    self.checked += 1;
                }
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------ the frame level monitor

#[derive(Clone, Copy, Default)]
struct S {
    ctl: u16,
    sts: u16,
    state: u8,
    lock: bool,
    rlock: bool,
    rready: bool,
    trained: bool,
    rmode: u16,
    tpm: u16,
    uq: bool,
    txm: u8,
    txpre: bool,
    rxpre: bool,
    mku: bool,
    mk: bool,
    rst: bool,
    enable: bool,
}

fn unpack(ctl: u64, sts: u64, pm: u64) -> S {
    let b = |i: u32| pm >> i & 1 == 1;
    S {
        ctl: ctl as u16,
        sts: sts as u16,
        state: (pm & 15) as u8,
        lock: b(4),
        rlock: b(5),
        rready: b(6),
        trained: b(7),
        rmode: (pm >> 8 & 3) as u16,
        tpm: (pm >> 10 & 3) as u16,
        uq: b(12),
        txm: (pm >> 13 & 3) as u8,
        txpre: b(15),
        rxpre: b(16),
        mku: b(17),
        mk: b(18),
        rst: b(19),
        enable: b(20),
    }
}

fn pstate(s: u8) -> PmdState {
    match s {
        0 => PmdState::Initialize,
        1 => PmdState::SendTf,
        2 => PmdState::TrainLocal,
        3 => PmdState::TrainRemote,
        4 => PmdState::LinkReady,
        5 => PmdState::SendData,
        6 => PmdState::Timeout,
        7 => PmdState::Quiet,
        _ => PmdState::TrainingFailed,
    }
}

fn tx_en(s: &S) -> bool {
    matches!(s.state, 1..=4 | 6)
}

struct Node {
    pmd: PmdJudge,
    lockj: LockJudge,
    remote: RemoteRuns,
    deadline: LockDeadline,
    hs: Handshake136,
    model: ResponseModel,
    log: Log<Train136Rule>,
    last_ctl: u16,
    model_lock: bool,
    dut_lock: bool,
    prev: Option<S>,
    quiets: u64,
    timeouts: u64,
}

impl Node {
    fn new(v: Variant) -> Node {
        Node {
            pmd: PmdJudge::new(v),
            lockj: LockJudge::default(),
            remote: RemoteRuns::default(),
            deadline: LockDeadline::default(),
            hs: Handshake136::new(v),
            model: ResponseModel::new(v),
            log: Log::default(),
            last_ctl: 0,
            model_lock: false,
            dut_lock: false,
            prev: None,
            quiets: 0,
            timeouts: 0,
        }
    }
}

pub struct EthT136Tick {
    rep: Reporter,
    v: Variant,
    n: [Node; 2],
    win: u64,
    ticks: u64,
    pins: Log<PinRule>,
    printed: [usize; 16],
    i_a: [usize; 3],
    i_b: [usize; 3],
    i_restart: usize,
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
}

impl Foreign for EthT136Tick {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let v = variant(init);
        EthT136Tick {
            rep: Reporter::new(init),
            v,
            n: [Node::new(v), Node::new(v)],
            win: win(init),
            ticks: 0,
            pins: Log::default(),
            printed: [0; 16],
            i_a: [idx_in(init, "a_ctl"), idx_in(init, "a_sts"), idx_in(init, "a_pm")],
            i_b: [idx_in(init, "b_ctl"), idx_in(init, "b_sts"), idx_in(init, "b_pm")],
            i_restart: idx_in(init, "restart"),
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 100) as u64,
            cool_left: None,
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
            let ports = [self.i_a, self.i_b];
            let x = ports.iter().any(|p| p.iter().any(|&i| io.input_has_x(i))) || io.input_has_x(self.i_restart) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on a PMD signal".into());
                } else {
                    let s = [unpack(io.input_u64(self.i_a[0]), io.input_u64(self.i_a[1]), io.input_u64(self.i_a[2])), unpack(io.input_u64(self.i_b[0]), io.input_u64(self.i_b[1]), io.input_u64(self.i_b[2]))];
                    let restart = io.input_u64(self.i_restart) & 1 == 1;
                    self.step(t, &s, restart);
                }
                let mut k = 0;
                for n in 0..2 {
                    for log in [&self.n[n].pmd.log, &self.n[n].lockj.log, &self.n[n].remote.log, &self.n[n].deadline.log, &self.n[n].hs.log, &self.n[n].log] {
                        report_new(io, &mut self.rep, log, &mut self.printed[k]);
                        k += 1;
                    }
                }
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[12]);
                if !x && io.input_u64(self.i_ext) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let last = [self.n[0].prev.unwrap_or_default().state, self.n[1].prev.unwrap_or_default().state];
                        let counters = format!(
                            "ticks={} transitions={} handshakes={} senddata={} failed={} quiets={} timeouts={} rules=[{}]",
                            self.ticks,
                            self.n[0].pmd.transitions + self.n[1].pmd.transitions,
                            self.n[0].hs.handshakes + self.n[1].hs.handshakes,
                            last.iter().filter(|&&s| s == 5).count(),
                            last.iter().filter(|&&s| s == 8).count(),
                            self.n[0].quiets + self.n[1].quiets,
                            self.n[0].timeouts + self.n[1].timeouts,
                            self.rep.counts()
                        );
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the PMD signals ({counters})")) };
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

impl EthT136Tick {
    fn step(&mut self, t: u64, s: &[S; 2], restart: bool) {
        self.ticks += 1;
        let (v, win) = (self.v, self.win);
        if !s[0].rst || !s[1].rst {
            // the PMDs are in reset: nothing is judged until they run
            self.n = [Node::new(v), Node::new(v)];
            return;
        }
        let prev = [self.n[0].prev, self.n[1].prev];
        for x in 0..2 {
            let (me, pe) = (s[x], s[1 - x]);
            let n = &mut self.n[x];
            let i = PmdIn {
                enable: me.enable,
                restart,
                local_tf_lock: me.lock,
                remote_tf_lock: me.rlock,
                local_trained: me.trained,
                remote_not_pam2: me.rmode != 0,
                remote_rx_ready: me.rready,
                use_quiet: me.uq,
                local_pre: me.tpm == 3,
                remote_pre: me.rmode == 3,
            };
            let o = PmdObs { state: pstate(me.state), tx: match me.txm { 0 => TxMode::Training, 1 => TxMode::Quiet, _ => TxMode::Data }, tx_precode: me.txpre, rx_precode: me.rxpre };
            n.pmd.tick(t, &i, &o);
            if me.state == 7 && n.prev.is_none_or(|p| p.state != 7) {
                n.quiets += 1;
            }
            if me.state == 6 && n.prev.is_none_or(|p| p.state != 6) {
                n.timeouts += 1;
            }
            // K14: the lock the PMD shows now is the effect of the marker it used one period ago (mk_used)
            let was_locked = n.dut_lock;
            n.dut_lock = me.lock;
            n.lockj.marker(t, me.mku, me.lock);
            n.model_lock = n.lockj.lock.frame_lock;
            // K20: what the PMD showed it received one period ago
            if let (Some(p), Some(q)) = (n.prev, prev[1 - x]) {
                let rx = if p.mk { q.sts } else { 0 };
                n.remote.frame(t, rx, me.rlock, me.rready);
            }
            if v == Variant::Cl162 {
                n.deadline.frame(t, me.mk, me.lock);
            }
            // K9: the status on the line was composed from the lock the PMD itself showed one period earlier (what makes the lock itself right is K14)
            lock_bit(&mut n.log, t, me.sts, was_locked);
            // K10, K11, K13: the requests of this node against the status of the other
            if tx_en(&me) && tx_en(&pe) {
                n.hs.frame(t, me.ctl, pe.sts);
            }
            // K12: the status shown now is the effect of the requests seen one period ago
            if tx_en(&me) {
                n.model.check(&mut n.log, t, me.sts, win);
            }
            if me.mk {
                n.last_ctl = pe.ctl;
            }
            n.model.step(n.last_ctl, n.model_lock);
            if restart {
                n.model = ResponseModel::new(v);
                n.lockj = LockJudge::default();
            }
            n.prev = Some(me);
        }
    }
}
