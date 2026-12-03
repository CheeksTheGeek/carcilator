// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthP119Src` and `EthP119Mon`: the PCS lanes of a 200GBASE-R / 400GBASE-R PCS or one flow of an 800GBASE-R PCS (IEEE 802.3-2022 Clause 119, 802.3df Clause 172) at the PMA service
//! interface. CLOCKED: one 10-bit symbol per PCS lane per clock (`sym[10l+9:10l]`), `start` on the first clock of a pair of codewords.
//!
//! * `EthP119Src`: the golden transmitter of `eth::pcs119` (checked against Annex 119A and 172A in the unit tests; the reference of this run is that model, not an independent
//!   SystemVerilog implementation) with the faults selected by `+FAULT=n`: 170 ETH-N1 (a marker bit of the second group), 171 ETH-N2 (marker groups one pair late), 172 ETH-N3
//!   (a pad bit), 173 ETH-N4 (a symbol error), 174 ETH-N5 (the A / B order not swapped). `CFG`: 0 200GBASE-R, 1 400GBASE-R, 2 800GBASE-R flow 0, 3 flow 1; it ends after `PAIRS` pairs.
//! * `EthP119Mon`: `Pcs119Checker` (rules ETH-N1 .. N5); ends the run after `PAIRS` pairs.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::pcs119::{Cfg, G200, G400, G800_F0, G800_F1, Pcs119Checker, Pcs119Tx};
use eth::rules::{Log, PinRule};
use std::collections::VecDeque;

fn cfg_of(n: i64) -> Cfg {
    match n {
        0 => G200,
        1 => G400,
        2 => G800_F0,
        _ => G800_F1,
    }
}

pub struct EthP119Src {
    cfg: Cfg,
    tx: Pcs119Tx,
    fault: u64,
    q: VecDeque<u16>,
    fresh: bool,
    pairs: u64,
    want: u64,
    n: u64,
    o_sym: usize,
    o_start: usize,
    o_done: usize,
}

impl Foreign for EthP119Src {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = cfg_of(param(init, "CFG", 1));
        let fault = init.plusarg("FAULT=").and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut tx = Pcs119Tx::new(cfg, 0x155_5555_5555_5555);
        let period = param(init, "PERIOD", cfg.period_pairs() as i64) as u64;
        tx.period = period;
        if fault == 170 {
            let p = cfg.period_pairs();
            tx.tweak = Some(Box::new(move |n, b| {
                if n == p {
                    b[190] ^= 1;
                }
            }));
        }
        if fault == 172 {
            let off = cfg.am_blocks * 257 - cfg.pad - 3 + 20;
            tx.tweak = Some(Box::new(move |n, b| {
                if n == 0 {
                    b[off] ^= 1;
                }
            }));
        }
        EthP119Src {
            cfg,
            tx,
            fault,
            q: VecDeque::new(),
            fresh: false,
            pairs: 0,
            want: param(init, "PAIRS", 100) as u64,
            n: 0,
            o_sym: idx_out(init, "sym"),
            o_start: idx_out(init, "start"),
            o_done: idx_out(init, "done"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_start, 0);
        io.set_output(self.o_done, 0);
        io.set_output_planes(self.o_sym, &[0, 0, 0], &[0, 0, 0]);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.pairs <= self.want {
            if self.q.is_empty() {
                let mut n = self.n;
                let mut out = self.tx.pair(|| {
                    n += 1;
                    (0..257).map(|i| ((n * 0x9E37_79B9 + i as u64 * 31) >> 7 & 1) as u8).collect::<Vec<u8>>()
                });
                self.n = n;
                if self.fault == 173 && self.pairs == 7 {
                    out[500] ^= 0x155;
                }
                if self.fault == 174 {
                    let per = if self.cfg.lanes == 8 { 4 } else { 8 };
                    for g in (1..544 / per).step_by(2) {
                        for j in 0..per {
                            out.swap(2 * (g * per + j), 2 * (g * per + j) + 1);
                        }
                    }
                }
                self.q.extend(out);
                self.fresh = true;
                self.pairs += 1;
            }
            let mut words = [0u64; 3];
            for l in 0..self.cfg.lanes {
                let s = u64::from(self.q.pop_front().unwrap());
                let bit = 10 * l;
                words[bit / 64] |= s << (bit % 64);
                if bit % 64 > 54 {
                    words[bit / 64 + 1] |= s >> (64 - bit % 64);
                }
            }
            io.set_output_planes(self.o_sym, &words, &[0, 0, 0]);
            io.set_output(self.o_start, u64::from(self.fresh));
            self.fresh = false;
        } else {
            io.set_output(self.o_start, 0);
            io.set_output_planes(self.o_sym, &[0, 0, 0], &[0, 0, 0]);
        }
        io.set_output(self.o_done, u64::from(self.pairs > self.want));
    }
}

pub struct EthP119Mon {
    rep: Reporter,
    chk: Pcs119Checker,
    lanes: usize,
    pins: Log<PinRule>,
    printed: [usize; 2],
    i_sym: usize,
    i_start: usize,
    o_viol: usize,
    o_done: usize,
    want: u64,
    started: bool,
    done: bool,
}

impl Foreign for EthP119Mon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let cfg = cfg_of(param(init, "CFG", 1));
        EthP119Mon {
            rep: Reporter::new(init),
            chk: Pcs119Checker::new(cfg),
            lanes: cfg.lanes,
            pins: Log::default(),
            printed: [0; 2],
            i_sym: idx_in(init, "sym"),
            i_start: idx_in(init, "start"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            want: param(init, "PAIRS", 100) as u64,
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
            let x = io.input_has_x(self.i_sym) || io.input_has_x(self.i_start);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the PCS lanes".into());
                } else {
                    let w: Vec<u64> = io.input(self.i_sym).val_plane().to_vec();
                    let get = |bit: usize| -> u16 {
                        let (i, o) = (bit / 64, bit % 64);
                        let lo = w.get(i).copied().unwrap_or(0) >> o;
                        let hi = if o > 54 { w.get(i + 1).copied().unwrap_or(0) << (64 - o) } else { 0 };
                        ((lo | hi) & 0x3FF) as u16
                    };
                    let syms: Vec<u16> = (0..self.lanes).map(|l| get(10 * l)).collect();
                    self.chk.symbols(t, &syms, io.input_u64(self.i_start) & 1 != 0);
                }
                report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                if self.chk.pairs >= self.want {
                    self.done = true;
                    let counters = format!("pairs={} am_groups={} rules=[{}]", self.chk.pairs, self.chk.am_groups, self.rep.counts());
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
