// SPDX-License-Identifier: GPL-3.0-or-later
//! The equalization and margining flows of a PIPE MAC over the message bus (Rev 7.1 9.7 .. 9.10): it reads the PHY's preset coefficients with
//! GetLocalPresetCoefficients (and LocalFS / LF) and installs them as the local transmitter source of the LTSSM core
//! ([`pcievhost::specphy::train::LocalEq`]), writes `TxDeemph` whenever the transmitter setting changes, and runs every receiver evaluation of
//! the equalization requester as RxEqEval / Link Evaluation Feedback (with RxEqInProgress and InvalidRequest), so that the model's own
//! `train::preset_coef` / `FS` / `LF` / `score` are not used. One [`EqHost`] drives one lane's bus.

use crate::mbagent::MacBus;
use crate::mbreg::{self, mac, phy};
use pcievhost::specphy::train::{Coef, LocalEq, LocalRate};
use pcievhost::specphy::trainnode::TrainNode;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
enum Job {
    /// GetLocalPresetCoefficients for (rate, preset).
    Get(u8, u8),
    /// Write TxDeemph.
    Deemph(u8, Coef),
    /// RxEqEval of a coefficient set; `answer`: the result goes to the LTSSM core (false: an InvalidRequest re-evaluation, the result is dropped).
    Eval { c: Coef, answer: bool, invalid: bool },
    /// RxEqEval deasserted (the evaluation is over).
    EvalEnd { invalid: bool },
    /// RxEqInProgress deasserted: the equalization is over.
    ProgressEnd,
    /// A register write group of the caller, then (optionally) the PHY's committed write of `wait`.
    Raw(Vec<(u16, u8)>, Option<u16>),
}

#[derive(Clone, Debug)]
enum Cur {
    /// Waiting for the write_ack of the group just sent, then for the PHY's commit of `addr` (`n0`: commits of it before the request).
    Wait { job: Job, addr: Option<u16>, n0: u32, t0: u64 },
}

/// Faults of a MAC's use of the message bus (each is one rule's violation, for the checker's fault matrix).
#[derive(Clone, Debug, Default)]
pub struct HostFaults {
    /// Assert RxEqEval without RxEqInProgress (`PIPE-REG-09`).
    pub eval_without_inprogress: bool,
    /// Write a TxDeemph that breaks rule b of 4.2.4.1 (`PIPE-REG-11`).
    pub bad_deemph: bool,
    /// Keep RxEqInProgress set after the equalization (`PIPE-REG-10`).
    pub keep_inprogress: bool,
}

pub struct EqHost {
    pub lane: usize,
    pub bus: MacBus,
    jobs: VecDeque<Job>,
    cur: Option<Cur>,
    /// Rates to fetch (PIPE `Rate` encodings) before the link trains.
    rates: Vec<u8>,
    tables: [Option<([Coef; 11], u8, u8)>; 6],
    fetched: usize,
    fetch_total: usize,
    last_deemph: Option<(u8, Coef)>,
    in_progress: bool,
    seen_rej: u32,
    eval_open: bool,
    pub faults: HostFaults,
    pub n_get: u32,
    pub n_eval: u32,
    pub n_deemph: u32,
    pub n_invalid: u32,
    /// (cycle, PIPE rate, coefficients) of every TxDeemph written.
    pub deemph_log: Vec<(u64, u8, Coef)>,
    /// Missing PHY answers: a request not answered in `timeout` PCLK.
    pub timeouts: u32,
    pub timeout: u64,
    /// The answers of finished [`EqHost::raw`] / margining jobs: the address waited for and Rx Margin Status0 / 1 / 2 as they were then.
    pub results: Vec<(u16, [u8; 3])>,
    /// Margining controls as the host last wrote them (Control0, Control1).
    margin_ctl: (u8, u8),
}

impl EqHost {
    pub fn new(lane: usize, max_rate: u8) -> Self {
        let rates: Vec<u8> = (2..=max_rate.min(5)).collect();
        let mut h = EqHost {
            lane,
            bus: MacBus::default(),
            jobs: VecDeque::new(),
            cur: None,
            fetch_total: rates.len() * 11,
            rates,
            tables: [None; 6],
            fetched: 0,
            last_deemph: None,
            in_progress: false,
            seen_rej: 0,
            eval_open: false,
            faults: HostFaults::default(),
            n_get: 0,
            n_eval: 0,
            n_deemph: 0,
            n_invalid: 0,
            deemph_log: Vec::new(),
            timeouts: 0,
            timeout: 4000,
            results: Vec::new(),
            margin_ctl: (0, 0),
        };
        h.queue_fetch();
        h
    }

    fn queue_fetch(&mut self) {
        for &r in &self.rates.clone() {
            for p in 0..=10u8 {
                self.jobs.push_back(Job::Get(r, p));
            }
        }
        self.tables = [None; 6];
        self.fetched = 0;
    }

    /// Every preset of every rate has been read.
    pub fn fetch_done(&self) -> bool {
        self.fetched >= self.fetch_total && self.cur.is_none() && self.jobs.is_empty() && self.bus.idle()
    }

    pub fn idle(&self) -> bool {
        self.cur.is_none() && self.jobs.is_empty() && self.bus.idle()
    }

    /// The local transmitter source read from the PHY, per PIPE rate.
    pub fn table(&self, rate: u8) -> Option<LocalRate> {
        self.tables.get(rate as usize).copied().flatten().map(|(presets, fs, lf)| LocalRate { presets, fs, lf })
    }

    /// Install what was read into the LTSSM core (and switch the evaluation of the requester to the PHY's Figure of Merit).
    pub fn install(&self, node: &mut TrainNode) {
        let mut le = LocalEq { ext_eval: true, ..Default::default() };
        for r in 2..6usize {
            le.rates[r] = self.table(r as u8);
        }
        node.core.local = le;
    }

    fn finish_get(&mut self, rate: u8, preset: u8) {
        let b = &self.bus;
        let c = Coef {
            pre: b.reg(mac::TX_ST0) & 0x3f,
            cur: b.reg(mac::TX_ST1) & 0x3f,
            post: b.reg(mac::TX_ST2) & 0x3f,
            pre2: if rate >= 5 { b.reg(mac::TX_ST7) & 0x3f } else { 0 },
        };
        let (fa, la) = mbreg::fs_lf_addr(rate).unwrap();
        let (fs, lf) = (b.reg(fa) & 0x3f, b.reg(la) & 0x3f);
        let t = self.tables[rate as usize].get_or_insert(([Coef::default(); 11], fs, lf));
        t.0[preset as usize] = c;
        t.1 = fs;
        t.2 = lf;
        self.fetched += 1;
    }

    /// One PCLK. `rate`: the PIPE rate the link runs at; returns the byte for M2P_MessageBus.
    pub fn step(&mut self, p2m: u8, node: &mut TrainNode, rate: u8, poll: bool, go: bool) -> u8 {
        let out = self.bus.step(p2m);
        // ---- progress of the current job
        if let Some(Cur::Wait { job, addr, n0, t0 }) = self.cur.clone() {
            let acked = !self.bus.write_outstanding();
            let answered = match addr {
                None => true,
                Some(a) => self.bus.commits_of(a) > n0 || self.bus.faults.no_wait_response,
            };
            if acked && answered {
                match job {
                    Job::Get(r, p) => self.finish_get(r, p),
                    Job::Raw(_, wait) => {
                        if let Some(a) = wait {
                            self.results.push((a, [self.bus.reg(mac::RX_MARGIN_ST0), self.bus.reg(mac::RX_MARGIN_ST1), self.bus.reg(mac::RX_MARGIN_ST2)]));
                        }
                    }
                    Job::Eval { c, answer, .. } => {
                        let addr = if rate >= 5 { mac::LINK_EVAL3 } else { mac::LINK_EVAL1 };
                        let _ = addr;
                        if answer {
                            let fom = self.bus.reg(mac::LINK_EVAL0);
                            node.core.eval_response(self.lane, c, mbreg::score_of(fom));
                        }
                        self.eval_open = true;
                    }
                    _ => {}
                }
                self.cur = None;
            } else if self.bus.cycle.saturating_sub(t0) > self.timeout {
                // the PHY never answered: give up on the job (the LTSSM core keeps waiting; the checker reports the missing answer)
                self.timeouts += 1;
                self.cur = None;
            }
        }
        // ---- start the next job
        if go && self.cur.is_none() && self.bus.idle() {
            if let Some(job) = self.jobs.pop_front() {
                self.start(job, rate);
            }
        }
        // ---- what the LTSSM core wants
        if poll && self.fetch_done() {
            self.poll(node, rate);
        }
        out
    }

    fn start(&mut self, job: Job, rate: u8) {
        let t0 = self.bus.cycle;
        let (addr, n0): (Option<u16>, u32);
        match job.clone() {
            Job::Get(r, p) => {
                let idx = mbreg::preset_index(r, p).expect("preset index");
                self.bus.write(&[(phy::TX_CTL5, phy::GET_LOCAL_PRESET | idx)]);
                self.n_get += 1;
                addr = Some(mac::TX_ST2);
                n0 = self.bus.commits_of(mac::TX_ST2);
            }
            Job::Deemph(r, c) => {
                let mut w = mbreg::deemph_writes(r, c);
                if self.faults.bad_deemph {
                    w[1].1 ^= 0x3f;
                }
                self.bus.write(&w);
                self.n_deemph += 1;
                self.deemph_log.push((self.bus.cycle, r, c));
                addr = None;
                n0 = 0;
            }
            Job::Eval { invalid, .. } => {
                let mut v = phy::RXEQ_EVAL | phy::RXEQ_INPROGRESS;
                if self.faults.eval_without_inprogress {
                    v = phy::RXEQ_EVAL;
                }
                if invalid {
                    v |= phy::INVALID_REQUEST;
                    self.n_invalid += 1;
                }
                self.bus.write(&[(phy::RX_CTL3, v)]);
                self.in_progress = !self.faults.eval_without_inprogress;
                self.n_eval += 1;
                let a = if rate >= 5 { mac::LINK_EVAL3 } else { mac::LINK_EVAL1 };
                addr = Some(a);
                n0 = self.bus.commits_of(a);
            }
            Job::EvalEnd { invalid } => {
                let mut v = if self.in_progress { phy::RXEQ_INPROGRESS } else { 0 };
                if invalid {
                    v |= phy::INVALID_REQUEST;
                }
                self.bus.write(&[(phy::RX_CTL3, v)]);
                self.eval_open = false;
                addr = None;
                n0 = 0;
            }
            Job::Raw(w, wait) => {
                self.bus.write(&w);
                addr = wait;
                n0 = wait.map_or(0, |a| self.bus.commits_of(a));
            }
            Job::ProgressEnd => {
                if !self.faults.keep_inprogress {
                    self.bus.write(&[(phy::RX_CTL3, 0)]);
                } else {
                    self.bus.write(&[(phy::RX_CTL3, phy::RXEQ_INPROGRESS)]);
                }
                self.in_progress = false;
                addr = None;
                n0 = 0;
            }
        }
        self.cur = Some(Cur::Wait { job, addr, n0, t0 });
    }

    /// Transmitter setting changes, evaluation requests and the end of the equalization.
    fn poll(&mut self, node: &mut TrainNode, rate: u8) {
        if rate < 2 {
            return;
        }
        let l = self.lane;
        // an evaluation finished: deassert RxEqEval (before anything else uses the register)
        if self.eval_open && self.cur.is_none() && self.jobs.is_empty() {
            self.jobs.push_back(Job::EvalEnd { invalid: false });
            self.eval_open = false;
        }
        if let Some(c) = node.core.eval_request(l) {
            let queued = self.jobs.iter().any(|j| matches!(j, Job::Eval { c: cc, answer: true, .. } if *cc == c))
                || matches!(&self.cur, Some(Cur::Wait { job: Job::Eval { c: cc, answer: true, .. }, .. }) if *cc == c);
            if !queued {
                self.jobs.push_back(Job::Eval { c, answer: true, invalid: false });
            }
        }
        let rej = node.core.eval_rejects(l);
        if rej > self.seen_rej {
            self.seen_rej = rej;
            // 7.1.7 InvalidRequest: the feedback requested a setting that was out of range: ask the PHY for an evaluation of the last valid setting again
            self.jobs.push_back(Job::EvalEnd { invalid: true });
            self.jobs.push_back(Job::Eval { c: Coef::default(), answer: false, invalid: true });
            self.jobs.push_back(Job::EvalEnd { invalid: false });
        }
        if self.in_progress && node.core.eq_phase().is_none() && self.jobs.is_empty() && self.cur.is_none() {
            self.jobs.push_back(Job::ProgressEnd);
        }
        let (_, c) = node.core.tx_setting(l);
        if self.last_deemph != Some((rate, c)) {
            self.last_deemph = Some((rate, c));
            self.jobs.push_back(Job::Deemph(rate, c));
        }
    }

    /// Queue a register write group of the caller and, if `wait` is given, wait for the PHY's committed write of that register (a posted-to-posted
    /// request and its answer).
    pub fn raw(&mut self, w: &[(u16, u8)], wait: Option<u16>) {
        self.jobs.push_back(Job::Raw(w.to_vec(), wait));
    }

    /// Start margining (Table 8-10, "Start Margining", independent error sampler): Margin Offset and Direction in Control1, then Control0 with
    /// Start Margin, the Error and Sample Count Resets and the voltage / timing select. Answered by Rx Margin Status0.
    pub fn margin_start(&mut self, timing: bool, dir: bool, offset: u8) {
        let c0 = 0x0d | (u8::from(timing) << 1);
        let c1 = (u8::from(dir) << 7) | (offset & 0x7f);
        self.margin_ctl = (c0, c1);
        self.raw(&[(phy::RX_MARGIN_CTL1, c1), (phy::RX_MARGIN_CTL0, c0)], Some(mac::RX_MARGIN_ST0));
    }

    /// Change the offset while margining ("Offset Change": Control0 with the count clears first, Control1 commits).
    pub fn margin_offset(&mut self, offset: u8) {
        let (c0, c1) = self.margin_ctl;
        let c1 = (c1 & 0x80) | (offset & 0x7f);
        self.margin_ctl = (c0, c1);
        self.raw(&[(phy::RX_MARGIN_CTL0, c0), (phy::RX_MARGIN_CTL1, c1)], Some(mac::RX_MARGIN_ST0));
    }

    /// Clear the error count while margining ("Clear Error": answered by Rx Margin Status2).
    pub fn margin_clear_error(&mut self) {
        let (c0, _) = self.margin_ctl;
        self.raw(&[(phy::RX_MARGIN_CTL0, (c0 & 0x03) | 0x04)], Some(mac::RX_MARGIN_ST2));
    }

    /// Stop margining ("Stop Margining": Control1 then Control0 = 0). Answered by Rx Margin Status0 with the final counts.
    pub fn margin_stop(&mut self) {
        let (_, c1) = self.margin_ctl;
        self.margin_ctl = (0, c1);
        self.raw(&[(phy::RX_MARGIN_CTL1, c1), (phy::RX_MARGIN_CTL0, 0)], Some(mac::RX_MARGIN_ST0));
    }

    /// Reset of the PHY: forget the bus state; the presets are read again.
    pub fn reset(&mut self) {
        self.bus.reset();
        self.cur = None;
        self.jobs.clear();
        self.last_deemph = None;
        self.in_progress = false;
        self.eval_open = false;
        self.seen_rej = 0;
        self.queue_fetch();
    }
}
