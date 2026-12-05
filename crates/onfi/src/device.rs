// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The target at the pins: data-interface layer over [`crate::nand::Nand`].
//!
//! Time contract (as the other carc-models pin models): `eval(t_ps, &PinsIn) -> PinsOut` is a function of the pin values and `t`.
//! The target acts on an input edge when it sees it and on a timer when `t` reaches the deadline it armed; `wake()` is the
//! earliest such deadline. Output delays are the table limits themselves (the worst case a conforming target may show, so the
//! checker's at-limit cases are exercised by the model); [`DevFault`](crate::cfg::DevFault) adds 1 ps to one of them.

use crate::Ps;
use crate::cfg::{Cfg, DevFault};
use crate::nand::Nand;
use crate::pins::{PinsIn, PinsOut};
use crate::spec::{Iface, Timing};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Ev {
    Dq(u8, u8),
    Oe(bool, u32),
    Dqs(bool, bool),
    DqsOe(bool, u32),
    Rel(u64),
}

pub struct Device {
    pub nand: Nand,
    pub tim: Timing,
    prev: PinsIn,
    out: PinsOut,
    ev: Vec<(Ps, Ev)>,
    gen_: u32,
    have_byte: bool,
    cur: u8,
    /// NV-DDR / NV-DDR2/3 data-output sequencing state
    pub(crate) dd: crate::ddr::DdrState,
    pub host_period: Option<Ps>,
}

impl Device {
    pub fn new(cfg: Cfg) -> Device {
        let nand = Nand::new(cfg);
        let mut nand = nand;
        let tim = Timing::new(nand.iface, nand.mode);
        nand.t_feat = tim.max("tFEAT");
        Device { nand, tim, prev: PinsIn::default(), out: PinsOut::default(), ev: Vec::new(), gen_: 0, have_byte: false, cur: 0, dd: Default::default(), host_period: None }
    }

    pub fn fault(&self) -> DevFault {
        self.nand.cfg.fault
    }

    fn f1(&self, f: DevFault) -> Ps {
        if self.fault() == f { self.nand.cfg.fault_ps } else { 0 }
    }

    pub fn wb_delay(&self) -> Ps {
        self.tim.max("tWB") + self.f1(DevFault::TwbLate)
    }

    pub(crate) fn push(&mut self, t: Ps, e: Ev) {
        self.ev.push((t, e));
        self.ev.sort_by_key(|x| x.0);
    }

    /// Earliest time the device wants an evaluation without an input change.
    pub fn wake(&self, t: Ps) -> Option<Ps> {
        let a = self.ev.iter().map(|e| e.0).filter(|&x| x > t).min();
        let b = self.nand.next_edge(t);
        match (a, b) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }

    fn apply_events(&mut self, t: Ps) {
        let mut i = 0;
        while i < self.ev.len() {
            if self.ev[i].0 <= t {
                let (_, e) = self.ev.remove(i);
                match e {
                    Ev::Dq(v, x) => {
                        self.out.dq = v;
                        self.out.dq_x = x;
                    }
                    Ev::Oe(o, g) => {
                        if g == self.gen_ {
                            self.out.dq_oe = o;
                        }
                    }
                    Ev::Dqs(v, x) => {
                        self.out.dqs = v;
                        self.out.dqs_x = x;
                    }
                    Ev::Rel(k) => {
                        if k == self.dd.rel_token {
                            self.out.dq_oe = false;
                            self.out.dqs_oe = false;
                            self.dd.dout = 0;
                        }
                    }
                    Ev::DqsOe(o, g) => {
                        if g == self.gen_ {
                            self.out.dqs_oe = o;
                        }
                    }
                }
            } else {
                i += 1;
            }
        }
    }

    pub fn eval(&mut self, t: Ps, p: &PinsIn) -> PinsOut {
        self.apply_events(t);
        self.nand.wp_n = p.wp_n;
        if p.ctl_x == 0 {
            match self.nand.iface {
                Iface::Sdr => self.eval_sdr(t, p),
                _ => crate::ddr::eval_ddr(self, t, p),
            }
        }
        self.prev = *p;
        self.out.rb_n = if self.fault() == DevFault::RdyStuck { true } else { self.nand.rb_n(t) };
        self.out
    }

    pub(crate) fn prev(&self) -> PinsIn {
        self.prev
    }

    pub(crate) fn bump(&mut self) -> u32 {
        self.gen_ += 1;
        self.gen_
    }

    pub(crate) fn push_dq(&mut self, t: Ps, v: u8, x: u8) {
        self.push(t, Ev::Dq(v, x));
    }

    pub(crate) fn push_oe(&mut self, t: Ps, o: bool) {
        let g = self.gen_;
        self.push(t, Ev::Oe(o, g));
    }

    pub(crate) fn push_dqs(&mut self, t: Ps, v: bool, x: bool) {
        self.push(t, Ev::Dqs(v, x));
    }

    pub(crate) fn push_rel(&mut self, t: Ps) {
        self.dd.rel_token += 1;
        let k = self.dd.rel_token;
        self.push(t, Ev::Rel(k));
    }

    pub(crate) fn push_dqs_oe(&mut self, t: Ps, o: bool) {
        let g = self.gen_;
        self.push(t, Ev::DqsOe(o, g));
    }

    pub(crate) fn apply_pending_iface(&mut self) {
        if let Some((i, m)) = self.nand.take_pending_iface() {
            let m = m.min(i.modes() - 1);
            self.nand.iface = i;
            self.nand.mode = m;
            self.tim = Timing::new(i, m);
            self.nand.t_feat = self.tim.max("tFEAT");
            if let Some(hp) = self.host_period {
                self.tim = Timing::new(i, m).at_period(hp);
            }
        }
    }

    /// SDR data interface (Section 4.20.1): WE_n rising edge latches, RE_n falling edge starts a read cycle.
    fn eval_sdr(&mut self, t: Ps, p: &PinsIn) {
        let q = self.prev;
        if q.ce_n && !p.ce_n {
            self.apply_pending_iface();
            if self.nand.iface != Iface::Sdr {
                return;
            }
            self.bump();
        }
        if !q.ce_n && p.ce_n {
            // CE_n high: outputs to Hi-Z within tCHZ
            self.bump();
            let d = self.tim.max("tCHZ") + self.f1(DevFault::TchzLate);
            self.push_oe(t + d, false);
            return;
        }
        if p.ce_n {
            return;
        }
        if !q.we_n && p.we_n {
            let wb = self.wb_delay();
            if p.cle && !p.ale {
                self.nand.cmd(t, p.dq, wb);
            } else if p.ale && !p.cle {
                self.nand.addr(t, p.dq);
            } else if !p.ale && !p.cle && self.nand.expects_din() {
                self.nand.din(t, p.dq, wb);
            }
        }
        if q.re_n && !p.re_n && !p.cle && !p.ale && self.nand.out_active() {
            self.bump();
            let byte = self.nand.dout(t);
            let trea = self.tim.max("tREA") + self.f1(DevFault::TreaLate);
            let rloh = if self.fault() == DevFault::TrlohEarly { self.tim.min("tRLOH").saturating_sub(self.nand.cfg.fault_ps) } else { self.tim.min("tRLOH") };
            let hold = self.have_byte && self.out.dq_oe && rloh > 0;
            self.out.dq_oe = true;
            self.out.dq_x = if hold { 0 } else { 0xFF };
            if hold {
                let old = self.cur;
                self.push_dq(t + rloh, old, 0xFF);
            }
            self.push_dq(t + trea, byte, 0);
            self.cur = byte;
            self.have_byte = true;
        }
        if !q.re_n && p.re_n && self.out.dq_oe {
            let g = self.bump();
            let _ = g;
            let d = self.tim.max("tRHZ") + self.f1(DevFault::TrhzLate);
            self.push_oe(t + d, false);
        }
    }
}
