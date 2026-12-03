// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthRsfecMon`: a transmitting RS-FEC of 100GBASE-R (IEEE 802.3-2022 Clause 91) at the PMA service interface. CLOCKED: the symbols of FEC lanes 0..3 as `sym[10i+9:10i]`, bit 0 of a
//! symbol first, and `start` on the first four symbols of a codeword. The monitor judges the stream with `RsChecker` (rules ETH-S1..S7) and the decoded blocks with the Clause 49
//! block rules; `N` is the code (528 or 544); it ends the run after `MAXC` codewords.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::rsfec::RsChecker;
use eth::rules::{Log, PinRule};

pub struct EthRsfecMon {
    rep: Reporter,
    chk: RsChecker,
    pins: Log<PinRule>,
    printed: [usize; 3],
    i_sym: usize,
    i_start: usize,
    o_viol: usize,
    o_done: usize,
    max_cw: u64,
    started: bool,
    done: bool,
}

impl Foreign for EthRsfecMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthRsfecMon {
            rep: Reporter::new(init),
            chk: RsChecker::new(param(init, "N", 528) as usize, true),
            pins: Log::default(),
            printed: [0; 3],
            i_sym: idx_in(init, "sym"),
            i_start: idx_in(init, "start"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            max_cw: param(init, "MAXC", 8300) as u64,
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
                    self.pins.report(PinRule::Unknown, t, "X / Z on the FEC lanes".into());
                } else {
                    let v = io.input_u64(self.i_sym);
                    let s = [(v & 0x3FF) as u16, (v >> 10 & 0x3FF) as u16, (v >> 20 & 0x3FF) as u16, (v >> 30 & 0x3FF) as u16];
                    self.chk.symbols(t, s, io.input_u64(self.i_start) & 1 != 0);
                }
                report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
                if self.chk.codewords >= self.max_cw {
                    self.done = true;
                    self.chk.finish();
                    let pv = self.chk.pcs_violations().clone();
                    report_new(io, &mut self.rep, &pv, &mut self.printed[1]);
                    let counters = format!("codewords={} am_groups={} blocks={} rules=[{}]", self.chk.codewords, self.chk.am_groups, self.chk.blocks, self.rep.counts());
                    let name = self.rep.name.clone();
                    let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the FEC lanes ({counters})")) };
                    finish(io, "ETH", &name, res);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

/// `EthRs25Mon`: a transmitting 25GBASE-R RS-FEC (Clause 108) at the PMA service interface; as `EthRsfecMon` with `Rs25Checker` (rules ETH-Q1..Q4).
pub struct EthRs25Mon {
    rep: Reporter,
    chk: eth::rsfec25::Rs25Checker,
    pins: Log<PinRule>,
    printed: [usize; 3],
    i_sym: usize,
    i_start: usize,
    o_viol: usize,
    o_done: usize,
    max_cw: u64,
    started: bool,
    done: bool,
}

impl Foreign for EthRs25Mon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthRs25Mon {
            rep: Reporter::new(init),
            chk: eth::rsfec25::Rs25Checker::new(),
            pins: Log::default(),
            printed: [0; 3],
            i_sym: idx_in(init, "sym"),
            i_start: idx_in(init, "start"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            max_cw: param(init, "MAXC", 2200) as u64,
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
                    self.pins.report(PinRule::Unknown, t, "X / Z on the symbol interface".into());
                } else {
                    let v = io.input_u64(self.i_sym);
                    let s = [(v & 0x3FF) as u16, (v >> 10 & 0x3FF) as u16, (v >> 20 & 0x3FF) as u16, (v >> 30 & 0x3FF) as u16];
                    self.chk.symbols(t, s, io.input_u64(self.i_start) & 1 != 0);
                }
                report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
                if self.chk.codewords >= self.max_cw {
                    self.done = true;
                    self.chk.finish();
                    let pv = self.chk.pcs_log.clone();
                    report_new(io, &mut self.rep, &pv, &mut self.printed[1]);
                    let counters = format!("codewords={} markers={} blocks={} rules=[{}]", self.chk.codewords, self.chk.markers, self.chk.blocks, self.rep.counts());
                    let name = self.rep.name.clone();
                    let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the symbol interface ({counters})")) };
                    finish(io, "ETH", &name, res);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}
