// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two 256B-mode CXL.cachemem link layers back to back (the physical layer replay is not modelled: the wire is error free) with the 256B checker attached.

use crate::chk256::*;
use crate::flex::Dir;
use crate::flit256::*;
use std::collections::VecDeque;

pub struct Link256 {
    pub dn: Ll256,
    pub up: Ll256,
    pub chk: Chk256,
    wire: [VecDeque<[u8; BODY]>; 2],
    pub lopt: bool,
    owed: [usize; 2],
    pub time: u64,
}

pub const DEFAULT_CREDITS: u32 = 16;

fn credits() -> [u32; 12] {
    [DEFAULT_CREDITS; 12]
}

impl Link256 {
    pub fn new(lopt: bool, latency: usize) -> Link256 {
        let mut l = Link256 { dn: Ll256::new(Dir::Dn, lopt, credits()), up: Ll256::new(Dir::Up, lopt, credits()), chk: Chk256::new(lopt), wire: [VecDeque::new(), VecDeque::new()], lopt, owed: [0; 2], time: 0 };
        for _ in 0..latency {
            l.wire[0].push_back([0; BODY]);
            l.wire[1].push_back([0; BODY]);
        }
        l
    }

    pub fn step(&mut self) {
        self.time += 1;
        self.chk.r.now = self.time;
        let fa = self.dn.tx_flit();
        let fb = self.up.tx_flit();
        for (d, f) in [(Dir::Dn, fa), (Dir::Up, fb)] {
            let body = f.encode(d, self.lopt);
            self.chk.feed(X2Ev::Flit(d, Src::CacheMem, body));
            self.wire[d.idx()].push_back(body);
        }
        for d in [Dir::Dn, Dir::Up] {
            let Some(b) = self.wire[d.idx()].pop_front() else { continue };
            if b == [0; BODY] {
                continue; // wire fill
            }
            let (f, owed) = Flit::decode(&b, d, self.lopt, self.owed[d.idx()]);
            self.owed[d.idx()] = owed;
            match d {
                Dir::Dn => self.up.rx_flit(&f),
                Dir::Up => self.dn.rx_flit(&f),
            }
        }
    }

    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }
}
