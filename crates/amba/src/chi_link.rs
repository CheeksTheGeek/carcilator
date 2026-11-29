// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHI link layer at the pins of one node: one [`Ep`] per link end, shared by every node model (`chi_nodes`) and by the pin-level RN-I
//! twin (`chi_fabric::ChiRni`), plus the pin monitor ([`PinMon`]) that turns the pins of one link into [`crate::chi`] checker events.
//!
//! What an `Ep` does, per IHI0050 E.b chapter 14:
//! * `LINKACTIVEREQ` / `ACK` handshakes in both directions (the transmit request goes up a few cycles after reset, the receive acknowledge
//!   follows the peer's request; shutdown returns every held L-credit with link flits and then drops the request);
//! * L-credits: the receiver issues `CAP` credits when its direction reaches RUN and one more for every flit it consumes (`LCRDV` pulses,
//!   one per channel per cycle); the transmitter spends one per flit and may use a credit from the cycle after it is received;
//! * `FLITPEND` / `FLITV`: a flit is chosen (and its credit spent) one cycle before it is driven; `FLITPEND` is high in that cycle and
//!   `FLITV` with the flit in the next (E.b 14.4: asserted exactly one cycle before a flit is sent).
//!
//! The pin values passed to `clock` are those of the cycle that ends at the edge (the contract of `types.rs`); what a model drives is
//! registered (`out`), so the result never depends on the order in which the two ends of a link are evaluated.

use std::collections::VecDeque;

use crate::chi::{Ch, Dir, Ev, Flit};

/// Initial L-credits per channel.
pub const CAP: u32 = 4;
pub const N_CH: usize = 4;

/// One channel of one direction: `FLITPEND`, `FLITV`, the flit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChanOut {
    pub pend: bool,
    pub v: bool,
    pub flit: Flit,
}

/// What one end of a link drives (index = [`Ch`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkOut {
    pub tx: [ChanOut; N_CH],
    /// `RX*LCRDV`: credits this end gives the peer's transmitter.
    pub rx_lcrdv: [bool; N_CH],
    pub txlinkactivereq: bool,
    pub rxlinkactiveack: bool,
    pub txsactive: bool,
}

/// What one end of a link reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkIn {
    pub rx: [ChanOut; N_CH],
    pub tx_lcrdv: [bool; N_CH],
    pub rxlinkactivereq: bool,
    pub txlinkactiveack: bool,
    pub rxsactive: bool,
}

impl LinkIn {
    /// The inputs of an end whose peer drives `peer`.
    pub fn from_peer(peer: &LinkOut) -> LinkIn {
        LinkIn { rx: peer.tx.clone(), tx_lcrdv: peer.rx_lcrdv, rxlinkactivereq: peer.txlinkactivereq, txlinkactiveack: peer.rxlinkactiveack, rxsactive: peer.txsactive }
    }
}

/// A fault of the link layer, injected once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EpFault {
    /// Lose one L-credit of a channel without sending a flit (rule LNK-6 when the link stops).
    LoseCredit(Ch),
    /// Drive the next flit of a channel without the `FLITPEND` of the cycle before (rule LNK-8).
    NoPend(Ch),
    /// Send one flit of a channel while holding no L-credit for it (rule LNK-1).
    NoCredit(Ch),
}

pub struct Ep {
    tx_en: [bool; N_CH],
    rx_en: [bool; N_CH],
    q: [VecDeque<Flit>; N_CH],
    cr: [u32; N_CH],
    stage: [Option<Flit>; N_CH],
    pend_lcrd: [u32; N_CH],
    rx: [VecDeque<Flit>; N_CH],
    tx_run: bool,
    rx_run: bool,
    stopped: bool,
    cyc: u64,
    start: u64,
    pub out: LinkOut,
    pub fault: Option<EpFault>,
    /// The fault is applied once `armed` is set (by the node, at its fault cycle).
    pub armed: bool,
    pub fault_done: bool,
}

impl Ep {
    /// `tx` / `rx`: the channels this end transmits / receives. `start`: the cycle after reset at which the transmit request is raised.
    pub fn new(tx: &[Ch], rx: &[Ch], start: u64) -> Ep {
        let mut e = Ep {
            tx_en: [false; N_CH],
            rx_en: [false; N_CH],
            q: Default::default(),
            cr: [0; N_CH],
            stage: Default::default(),
            pend_lcrd: [0; N_CH],
            rx: Default::default(),
            tx_run: false,
            rx_run: false,
            stopped: false,
            cyc: 0,
            start,
            out: LinkOut::default(),
            fault: None,
            armed: false,
            fault_done: false,
        };
        for c in tx {
            e.tx_en[*c as usize] = true;
        }
        for c in rx {
            e.rx_en[*c as usize] = true;
        }
        e.out.txsactive = true;
        e
    }

    /// Queue a flit for transmission.
    pub fn send(&mut self, f: Flit) {
        debug_assert!(self.tx_en[f.ch as usize], "{:?} is not a transmit channel of this end", f.ch);
        self.q[f.ch as usize].push_back(f);
    }

    /// Next received protocol flit of a channel; consuming it returns its L-credit.
    pub fn pop(&mut self, ch: Ch) -> Option<Flit> {
        let f = self.rx[ch as usize].pop_front()?;
        self.pend_lcrd[ch as usize] += 1;
        Some(f)
    }

    /// Both directions are in RUN.
    pub fn up(&self) -> bool {
        self.tx_run && self.rx_run
    }

    /// The transmit direction has completed its shutdown.
    pub fn stopped(&self) -> bool {
        self.stopped
    }

    /// Nothing of channel `ch` is waiting to be driven or on the pins (its flit has been visible for at least one cycle).
    pub fn drained(&self, ch: Ch) -> bool {
        let c = ch as usize;
        self.q[c].is_empty() && self.stage[c].is_none() && !self.out.tx[c].v
    }

    /// Everything this end transmits has left.
    pub fn tx_idle(&self) -> bool {
        Ch::ALL.iter().all(|c| !self.tx_en[*c as usize] || self.drained(*c))
    }

    pub fn credits(&self, ch: Ch) -> u32 {
        self.cr[ch as usize]
    }

    /// Nothing is queued, in flight or waiting to be consumed (credit pulses still to be given count as pending).
    pub fn quiet(&self) -> bool {
        self.tx_idle() && self.rx.iter().all(VecDeque::is_empty) && self.pend_lcrd.iter().all(|n| *n == 0)
    }

    /// One clock edge. `deact`: shut the transmit direction down (return every credit with link flits, then drop the request).
    pub fn clock(&mut self, inp: &LinkIn, deact: bool) {
        self.cyc += 1;
        let prev = self.out.clone();
        let mut o = LinkOut { txlinkactivereq: prev.txlinkactivereq, rxlinkactiveack: prev.rxlinkactiveack, txsactive: true, ..LinkOut::default() };
        // ----- receive
        for c in 0..N_CH {
            if self.rx_en[c] && inp.rx[c].v && inp.rx[c].flit.opcode != 0 {
                self.rx[c].push_back(inp.rx[c].flit.clone());
            }
            if self.tx_en[c] && inp.tx_lcrdv[c] {
                self.cr[c] += 1;
            }
        }
        // ----- handshakes
        if self.cyc >= self.start && !self.stopped && !deact {
            o.txlinkactivereq = true;
        }
        self.tx_run = prev.txlinkactivereq && inp.txlinkactiveack;
        if inp.rxlinkactivereq && !self.rx_run {
            o.rxlinkactiveack = true;
        }
        if inp.rxlinkactivereq && prev.rxlinkactiveack && !self.rx_run {
            self.rx_run = true;
            for c in 0..N_CH {
                if self.rx_en[c] {
                    self.pend_lcrd[c] = CAP;
                }
            }
        }
        if !inp.rxlinkactivereq {
            o.rxlinkactiveack = false;
            self.rx_run = false;
        }
        // ----- shutdown: return every credit with a link flit (opcode 0), then drop the request
        if deact && self.tx_run {
            for c in 0..N_CH {
                if self.tx_en[c] && (self.q[c].len() as u32) < self.cr[c] {
                    self.q[c].push_back(Flit { ch: Ch::ALL[c], opcode: 0, ..Flit::default() });
                }
            }
            if (0..N_CH).all(|c| !self.tx_en[c] || (self.cr[c] == 0 && self.q[c].is_empty() && self.stage[c].is_none())) && prev.tx.iter().all(|c| !c.v) {
                o.txlinkactivereq = false;
                self.stopped = true;
            }
        }
        // ----- transmit: the flit chosen one cycle ago goes out now, the next one is chosen (credit spent, FLITPEND high)
        for c in 0..N_CH {
            if !self.tx_en[c] {
                continue;
            }
            if let Some(f) = self.stage[c].take() {
                o.tx[c].v = true;
                o.tx[c].flit = f;
            }
            if self.armed && !self.fault_done && self.fault == Some(EpFault::LoseCredit(Ch::ALL[c])) && self.cr[c] > 1 {
                self.cr[c] -= 1;
                self.fault_done = true;
            }
            let nocredit = self.armed && !self.fault_done && self.fault == Some(EpFault::NoCredit(Ch::ALL[c])) && self.cr[c] == 0 && self.tx_run;
            if self.tx_run && (self.cr[c] > 0 || nocredit) && !self.q[c].is_empty() {
                let f = self.q[c].pop_front().unwrap();
                if nocredit {
                    self.fault_done = true;
                }
                self.cr[c] = self.cr[c].saturating_sub(1);
                self.stage[c] = Some(f);
                o.tx[c].pend = true;
                if self.armed && !self.fault_done && self.fault == Some(EpFault::NoPend(Ch::ALL[c])) && f_is_protocol(&self.stage[c]) {
                    // the flit goes out without FLITPEND in the cycle before it
                    o.tx[c].pend = false;
                    self.fault_done = true;
                }
            }
        }
        // ----- credits given to the peer: one pulse per channel per cycle
        for c in 0..N_CH {
            if self.rx_en[c] && self.rx_run && self.pend_lcrd[c] > 0 {
                self.pend_lcrd[c] -= 1;
                o.rx_lcrdv[c] = true;
            }
        }
        self.out = o;
    }
}

fn f_is_protocol(f: &Option<Flit>) -> bool {
    f.as_ref().is_some_and(|f| f.opcode != 0)
}

/// Pins of one link -> checker events. `a` is the end that sends REQ (direction `AtoB`), `b` the other.
#[derive(Clone, Debug, Default)]
pub struct PinMon {
    state: [(bool, bool); 2],
    ever_up: [bool; 2],
    pub flits: u64,
    pub credits: u64,
}

impl PinMon {
    /// The events of one cycle, in causal order: `LINKACTIVE` changes, `LCRDV` pulses, `FLITPEND`, flits.
    pub fn events(&mut self, link: usize, a: &LinkOut, b: &LinkOut) -> Vec<Ev> {
        let mut ev = Vec::new();
        for (d, now) in [(Dir::AtoB, (a.txlinkactivereq, b.rxlinkactiveack)), (Dir::BtoA, (b.txlinkactivereq, a.rxlinkactiveack))] {
            if self.state[d as usize] != now {
                self.state[d as usize] = now;
                self.ever_up[d as usize] |= now == (true, true);
                ev.push(Ev::Active { link, dir: d, req: now.0, ack: now.1 });
            }
        }
        for c in Ch::ALL {
            let i = c as usize;
            if b.rx_lcrdv[i] {
                ev.push(Ev::Lcrd { link, dir: Dir::AtoB, ch: c });
                self.credits += 1;
            }
            if a.rx_lcrdv[i] {
                ev.push(Ev::Lcrd { link, dir: Dir::BtoA, ch: c });
                self.credits += 1;
            }
        }
        for c in Ch::ALL {
            let i = c as usize;
            if a.tx[i].pend {
                ev.push(Ev::Pend { link, dir: Dir::AtoB, ch: c });
            }
            if b.tx[i].pend {
                ev.push(Ev::Pend { link, dir: Dir::BtoA, ch: c });
            }
        }
        for c in Ch::ALL {
            let i = c as usize;
            if a.tx[i].v {
                ev.push(Ev::Flit { link, dir: Dir::AtoB, flit: a.tx[i].flit.clone() });
                self.flits += 1;
            }
            if b.tx[i].v {
                ev.push(Ev::Flit { link, dir: Dir::BtoA, flit: b.tx[i].flit.clone() });
                self.flits += 1;
            }
        }
        ev
    }

    /// Both directions went through RUN and are in STOP again.
    pub fn stopped_after_run(&self) -> bool {
        self.state == [(false, false); 2] && self.ever_up == [true; 2]
    }
}
