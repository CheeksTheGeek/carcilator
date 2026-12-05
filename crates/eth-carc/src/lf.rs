// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthLfMon`: the link fault response of a Reconciliation Sublayer (IEEE 802.3-2022 46.3.4, Figure 46-11) at the XGMII. CLOCKED. It takes the 64-bit column the RS
//! receives and the one it transmits, runs `LinkFaultTx` (rules ETH-X9 / ETH-X10) and an XGMII character checker on the transmit stream; it ends the run when the
//! injector signals `ext_done` and a cooldown has passed. The counters of the PASS line show that every response state was exercised (transfers judged per link_fault state,
//! clear-downs, transfers kept in Local Fault between ordered sets).

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::rules::{Log, PinRule};
use eth::xgmii::{Col, LinkFault, LinkFaultFsm, LinkFaultTx, XgmiiCfg, XgmiiChecker};

pub struct EthLfMon {
    rep: Reporter,
    lf: LinkFaultTx,
    xg: XgmiiChecker,
    pins: Log<PinRule>,
    printed: [usize; 3],
    i_rx: [usize; 2],
    i_tx: [usize; 2],
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
    prev: LinkFault,
    cnt: [u64; 3],
    recovered: u64,
    kept: u64,
}

impl Foreign for EthLfMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthLfMon {
            rep: Reporter::new(init),
            lf: LinkFaultTx::new(),
            xg: XgmiiChecker::new(XgmiiCfg::default()),
            pins: Log::default(),
            printed: [0; 3],
            i_rx: [idx_in(init, "rx_d"), idx_in(init, "rx_c")],
            i_tx: [idx_in(init, "tx_d"), idx_in(init, "tx_c")],
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 100) as u64,
            cool_left: None,
            started: false,
            done: false,
            prev: LinkFault::Ok,
            cnt: [0; 3],
            recovered: 0,
            kept: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = [self.i_rx, self.i_tx].iter().any(|p| io.input_has_x(p[0]) || io.input_has_x(p[1])) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on an XGMII pin".into());
                } else {
                    let rx = Col { d: io.input_u64(self.i_rx[0]), c: io.input_u64(self.i_rx[1]) as u8 };
                    let tx = Col { d: io.input_u64(self.i_tx[0]), c: io.input_u64(self.i_tx[1]) as u8 };
                    self.lf.step(t, rx, tx);
                    self.xg.step(t, tx);
                    let st = self.lf.fsm.link_fault;
                    match st {
                        LinkFault::Local => self.cnt[0] += 2,
                        LinkFault::Remote => self.cnt[1] += 2,
                        LinkFault::LinkInterruption => self.cnt[2] += 2,
                        LinkFault::Ok => {}
                    }
                    if self.prev == LinkFault::Local && st == LinkFault::Ok {
                        self.recovered += 1;
                    }
                    if st == LinkFault::Local {
                        self.kept += [0usize, 4].iter().filter(|&&b| LinkFaultFsm::seq_of(&rx, b).is_none()).count() as u64;
                    }
                    self.prev = st;
                }
                report_new(io, &mut self.rep, &self.lf.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.xg.log, &mut self.printed[1]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
                let ready = !x && io.input_u64(self.i_ext) & 1 != 0;
                match self.cool_left {
                    None if ready => self.cool_left = Some(self.cool),
                    Some(0) => {
                        self.done = true;
                        let counters = format!("local={} remote={} li={} recovered={} kept={} rules=[{}]", self.cnt[0], self.cnt[1], self.cnt[2], self.recovered, self.kept, self.rep.counts());
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the XGMII pins ({counters})")) };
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
