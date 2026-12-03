// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two CXL.cachemem link layer endpoints back to back over a wire with latency and error injection, with the link layer checker attached.

use crate::flex::Dir;
use crate::ll::{Ll, LlCfg};
use crate::llchk::{LlChecker, LlChkCfg, LlEv};
use std::collections::{HashSet, VecDeque};

pub struct Link68 {
    /// The host side (transmits H2D / M2S).
    pub dn: Ll,
    /// The device side (transmits D2H / S2M).
    pub up: Ll,
    pub chk: LlChecker,
    wire_dn: VecDeque<Option<([u8; 66], bool)>>,
    wire_up: VecDeque<Option<([u8; 66], bool)>>,
    /// Corrupt the n-th transmitted flit (0 based, all kinds) of a direction.
    pub corrupt: HashSet<(Dir, u64)>,
    pub tx_count: [u64; 2],
    pub log: Vec<(Dir, [u8; 66])>,
    pub keep_log: bool,
    pub time: u64,
}

impl Link68 {
    pub fn new(dn: LlCfg, up: LlCfg, latency: usize) -> Link68 {
        let mut l = Link68 {
            dn: Ll::new(dn),
            up: Ll::new(up),
            chk: LlChecker::new(LlChkCfg::default()),
            wire_dn: VecDeque::new(),
            wire_up: VecDeque::new(),
            corrupt: HashSet::new(),
            tx_count: [0; 2],
            log: vec![],
            keep_log: false,
            time: 0,
        };
        for _ in 0..latency {
            l.wire_dn.push_back(None);
            l.wire_up.push_back(None);
        }
        l
    }

    /// One flit time.
    pub fn step(&mut self) {
        self.time += 1;
        let txa = self.dn.tx_next();
        let txb = self.up.tx_next();
        for (d, tx) in [(Dir::Dn, txa), (Dir::Up, txb)] {
            let w = if let Some(t) = tx {
                self.chk.r.now = self.time;
                self.chk.feed(LlEv::Tx(d, t.bytes));
                if self.keep_log {
                    self.log.push((d, t.bytes));
                }
                let n = self.tx_count[d.idx()];
                self.tx_count[d.idx()] += 1;
                Some((t.bytes, self.corrupt.contains(&(d, n))))
            } else {
                None
            };
            match d {
                Dir::Dn => self.wire_dn.push_back(w),
                Dir::Up => self.wire_up.push_back(w),
            }
        }
        let arr_dn = self.wire_dn.pop_front().flatten();
        let arr_up = self.wire_up.pop_front().flatten();
        if let Some((f, bad)) = arr_dn {
            self.chk.feed(LlEv::Rx(Dir::Dn, if bad { None } else { Some(f) }));
            self.up.rx_flit(if bad { None } else { Some(&f) });
        }
        if let Some((f, bad)) = arr_up {
            self.chk.feed(LlEv::Rx(Dir::Up, if bad { None } else { Some(f) }));
            self.dn.rx_flit(if bad { None } else { Some(&f) });
        }
        for (d, ll) in [(Dir::Dn, &mut self.dn), (Dir::Up, &mut self.up)] {
            if ll.retrain_requested {
                self.chk.feed(LlEv::Retrain(d));
                ll.phy_reinit_done();
            }
        }
    }

    pub fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.step();
        }
    }

    /// Run until `f` holds or `max` flit times passed.
    pub fn run_until(&mut self, max: usize, f: impl Fn(&Link68) -> bool) -> bool {
        for _ in 0..max {
            if f(self) {
                return true;
            }
            self.step();
        }
        f(self)
    }
}
