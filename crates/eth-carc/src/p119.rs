// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthP119Mon`: the PCS lanes of a 200GBASE-R / 400GBASE-R PCS, one flow of an 800GBASE-R PCS or both flows (IEEE 802.3-2022 Clause 119, 802.3df-2024 Clause 172) at the PMA service
//! interface, as sent by the SystemVerilog reference transmitter `eth_p119_tx.sv`. CLOCKED: one 10-bit symbol per PCS lane per clock (`sym[10l+9:10l]`, up to 32 lanes), `start` on the
//! first clock of a pair of codewords.
//!
//! The monitor judges the line with `Pcs119Checker` (ETH-N1 .. N5, per flow) and, for both flows, `Pcs800Checker` (N6, N7), and compares every symbol with the golden Rust transmitter
//! (`Pcs119Golden` / `Pcs800Golden`, fed with the same 66-bit block stream, the same marker period and the same status field): a symbol that differs is a failure of the run that is not
//! a rule of the standard (it ends the run as `ETH E2E FAIL` with the first differences). `CFG`: 0 200GBASE-R, 1 400GBASE-R, 2 800GBASE-R flow 0, 3 flow 1, 4 both flows (32 lanes);
//! `PAIRS` pairs end the run; `PERIOD` pairs between marker groups. Plusargs: `+SF=n` (tx_am_sf of the transmitter), `+XS=1` (the client is a PHY XS: tx_am_sf<1> may be set).

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::pcs119::{Cfg, G200, G400, G800_F0, G800_F1, Pcs119Checker, Pcs119Golden, Pcs800Checker, Pcs800Golden};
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

enum Golden {
    One(Box<Pcs119Golden>),
    Two(Box<Pcs800Golden>),
}

pub struct EthP119Mon {
    rep: Reporter,
    chk: Option<Pcs119Checker>,
    chk2: Option<Pcs800Checker>,
    golden: Golden,
    /// the golden symbols of the pair in flight: per clock, `lanes` symbols
    exp: VecDeque<u16>,
    lanes: usize,
    pins: Log<PinRule>,
    printed: [usize; 4],
    i_sym: usize,
    i_start: usize,
    o_viol: usize,
    o_done: usize,
    want: u64,
    mism: u64,
    first: Vec<String>,
    clocks: u64,
    synced: bool,
    started: bool,
    done: bool,
}

impl Foreign for EthP119Mon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let n = param(init, "CFG", 1);
        let period = param(init, "PERIOD", 0) as u64;
        let sf = init.plusarg("SF=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0);
        let sf3 = [sf & 1, sf >> 1 & 1, sf >> 2 & 1];
        let xs = init.plusarg("XS=").is_some_and(|v| v != "0");
        let (chk, chk2, golden, lanes) = if n == 4 {
            let mut g = Pcs800Golden::new();
            for f in 0..2 {
                g.flow[f].sf = sf3;
                if period > 0 {
                    g.flow[f].period = period;
                }
            }
            (None, Some(Pcs800Checker::new(xs)), Golden::Two(Box::new(g)), 32)
        } else {
            let cfg = cfg_of(n);
            let mut g = Pcs119Golden::new(cfg);
            g.tx.sf = sf3;
            if period > 0 {
                g.tx.period = period;
            }
            let mut c = Pcs119Checker::new(cfg);
            c.xs_client = xs;
            (Some(c), None, Golden::One(Box::new(g)), cfg.lanes)
        };
        EthP119Mon {
            rep: Reporter::new(init),
            chk,
            chk2,
            golden,
            exp: VecDeque::new(),
            lanes,
            pins: Log::default(),
            printed: [0; 4],
            i_sym: idx_in(init, "sym"),
            i_start: idx_in(init, "start"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            want: param(init, "PAIRS", 100) as u64,
            mism: 0,
            first: Vec::new(),
            clocks: 0,
            synced: false,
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
                    let start = io.input_u64(self.i_start) & 1 != 0;
                    self.clocks += 1;
                    self.compare(&syms, start);
                    match (&mut self.chk, &mut self.chk2) {
                        (Some(c), _) => c.symbols(t, &syms, start),
                        (_, Some(c)) => c.symbols(t, &syms, start),
                        _ => {}
                    }
                }
                if let Some(c) = &self.chk {
                    report_new(io, &mut self.rep, &c.log, &mut self.printed[0]);
                }
                if let Some(c) = &self.chk2 {
                    report_new(io, &mut self.rep, &c.flow[0].log, &mut self.printed[0]);
                    report_new(io, &mut self.rep, &c.flow[1].log, &mut self.printed[1]);
                    report_new(io, &mut self.rep, &c.log, &mut self.printed[2]);
                }
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[3]);
                let pairs = self.chk.as_ref().map(|c| c.pairs).or_else(|| self.chk2.as_ref().map(|c| c.flow[0].pairs)).unwrap_or(0);
                if pairs >= self.want {
                    self.done = true;
                    let am = self.chk.as_ref().map(|c| c.am_groups).or_else(|| self.chk2.as_ref().map(|c| c.flow[0].am_groups)).unwrap_or(0);
                    let blocks = self.chk2.as_ref().map_or(0, |c| c.blocks);
                    let counters = format!("pairs={pairs} am_groups={am} blocks={blocks} symbols={} rules=[{}]", self.clocks * self.lanes as u64, self.rep.counts());
                    let name = self.rep.name.clone();
                    let res = if !self.pins.is_empty() {
                        Err(format!("X / Z on the PCS lanes ({counters})"))
                    } else if self.mism > 0 {
                        Err(format!("the SystemVerilog transmitter differs from the Rust golden transmitter in {} symbols: {} ({counters})", self.mism, self.first.join("; ")))
                    } else {
                        Ok(counters)
                    };
                    finish(io, "ETH", &name, res);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl EthP119Mon {
    /// The symbols of this clock against the golden transmitter: a pair of the golden is made at every `start`.
    fn compare(&mut self, syms: &[u16], start: bool) {
        if start {
            self.synced = true;
            self.exp.clear();
            match &mut self.golden {
                Golden::One(g) => self.exp.extend(g.pair()),
                Golden::Two(g) => {
                    let [a, b] = g.pair();
                    // clock by clock: the 16 lanes of flow 0 then the 16 lanes of flow 1
                    for c in 0..1088 / 16 {
                        self.exp.extend(&a[c * 16..c * 16 + 16]);
                        self.exp.extend(&b[c * 16..c * 16 + 16]);
                    }
                }
            }
        }
        if !self.synced {
            return;
        }
        for (l, &s) in syms.iter().enumerate() {
            match self.exp.pop_front() {
                Some(e) if e == s => {}
                Some(e) => {
                    self.mism += 1;
                    if self.first.len() < 3 {
                        self.first.push(format!("clock {} lane {l}: RTL {s:#x}, golden {e:#x}", self.clocks));
                    }
                }
                None => {
                    self.mism += 1;
                }
            }
        }
    }
}
