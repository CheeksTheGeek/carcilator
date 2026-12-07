// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two ARB/MUX models back to back with the ARB/MUX checker attached (tests and fault scenarios).

use crate::armux::*;
use crate::flex::Dir;
use periph::Ps;
use std::collections::VecDeque;

pub struct AmLink {
    pub dn: ArbMux,
    pub up: ArbMux,
    pub chk: ArbMuxChecker,
    wire: [VecDeque<(Ps, Almp)>; 2],
    pub t: Ps,
    pub dt: Ps,
    pub delay: Ps,
    last: [[Vlsm; 2]; 2],
    pub log: Vec<(Ps, Dir, Almp)>,
}

impl AmLink {
    pub fn new(f256: bool) -> AmLink {
        let mut dn = ArbMux::new(Dir::Dn, f256);
        let mut up = ArbMux::new(Dir::Up, f256);
        dn.link_ready = true;
        up.link_ready = true;
        AmLink { dn, up, chk: ArbMuxChecker::new(f256), wire: [VecDeque::new(), VecDeque::new()], t: 0, dt: 100_000, delay: 200_000, last: [[Vlsm::Reset; 2]; 2], log: vec![] }
    }

    pub fn step(&mut self) {
        self.t += self.dt;
        self.chk.r.now = self.t;
        self.dn.now = self.t;
        self.up.now = self.t;
        // deliveries
        for d in [Dir::Dn, Dir::Up] {
            while self.wire[d.idx()].front().is_some_and(|(due, _)| *due <= self.t) {
                let (_, a) = self.wire[d.idx()].pop_front().expect("almp");
                self.chk.feed(AmEv::Rx(d, a.bytes(), true));
                match d {
                    Dir::Dn => {
                        self.up.seen_nonphy = true;
                        self.up.rx_almp(a);
                    }
                    Dir::Up => self.dn.rx_almp(a),
                }
            }
        }
        for d in [Dir::Dn, Dir::Up] {
            let port = if d == Dir::Dn { &mut self.dn } else { &mut self.up };
            while let Some(a) = port.tx_almp() {
                self.chk.feed(AmEv::Tx(d, a.bytes(), true));
                self.log.push((self.t, d, a));
                self.wire[d.idx()].push_back((self.t + self.delay, a));
            }
        }
        for d in [Dir::Dn, Dir::Up] {
            let port = if d == Dir::Dn { &self.dn } else { &self.up };
            for i in 0..2 {
                let s = port.v[i];
                if s != self.last[d.idx()][i] {
                    self.chk.feed(AmEv::State(d, if i == 0 { INST_IO } else { INST_CACHEMEM }, s));
                    self.last[d.idx()][i] = s;
                }
            }
        }
        self.chk.feed(AmEv::Tick);
    }

    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    pub fn active(&self) -> bool {
        self.dn.v == [Vlsm::Active; 2] && self.up.v == [Vlsm::Active; 2]
    }

    /// Both link layers ask for Active on both interfaces and the exchange is run to completion.
    pub fn bring_up(&mut self) {
        for i in 0..2 {
            self.dn.ll_request(i, Want::Active);
            self.up.ll_request(i, Want::Active);
        }
        self.run(40);
    }
}
