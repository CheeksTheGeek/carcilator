// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthPdMon`: IEEE 1588-2019 peer delay (11.4) between two stations at the XGMII (64-bit columns, 156.25 MHz). CLOCKED: it takes four buses: the transmit buses of station A (the
//! requester) and station B (the responder) and the two buses as they arrive at the other station (`b_rx` is `a_tx` through the testbench's link delay line, `a_rx` is `b_tx`): the frames of
//! the two planes carry the timestamp points t1 .. t4 (the sampling plane of the monitor, `WireFrame::t_ts`). It runs the XGMII and MAC checkers on the two transmit buses (ETH-X*, ETH-M*),
//! the PTP header checker on every message (ETH-T1 .. T8), and `PdelayChecker` (ETH-T9 .. T12): the Pdelay_Req of A at t1, its arrival at B at t2, the responses of B at t3 and the
//! arrival of the Pdelay_Resp at A at t4. The requester reports the meanLinkDelay it computed (`mld`, ps, signed, `mld_n` counts the completed exchanges); the monitor compares it with the
//! value the response messages and the observed t1 / t4 give (ETH-T11), and counts how many equal the link delay of the testbench (`LINK_PS`).
//!
//! Parameters: `LINK_PS` (the delay of the link in ps), `MININT_PS` (the minimum Pdelay_Req interval, ETH-T12), `COOL` (columns). Plusarg `+ETH_QUIET`.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::frame;
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize};
use eth::pdelay::{Pd, PdelayCfg, PdelayChecker, parse, turnaround};
use eth::ptp::{PDELAY_REQ, PDELAY_RESP, PDELAY_RESP_FOLLOW_UP, PtpCfg, PtpChecker};
use eth::rules::{Log, PinRule};
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};
use std::collections::VecDeque;

pub struct EthPdMon {
    rep: Reporter,
    chk: [XgmiiChecker; 4],
    xprinted: [usize; 4],
    mac: MacChecker,
    mac_printed: usize,
    ptp: PtpChecker,
    ptp_printed: usize,
    pd: PdelayChecker,
    pd_printed: usize,
    pins: Log<PinRule>,
    pins_printed: usize,
    i_bus: [[usize; 2]; 4],
    i_mld: usize,
    i_mld_n: usize,
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    link_ps: i128,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
    clocks: u64,
    // the exchange in flight
    t1: Option<u64>,
    last_t1: Option<u64>,
    min_int: u64,
    resp: Option<(Pd, u64)>,
    completed: VecDeque<(u64, i128)>,
    reported: VecDeque<i128>,
    last_n: u64,
    counts: [u64; 4],
    link_ok: u64,
    why: Vec<String>,
}

impl Foreign for EthPdMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = MacCfg::new(100);
        cfg.max = MaxSize::Envelope;
        cfg.ipg_bits = None;
        let pdcfg = PdelayCfg { link_delay: None, min_interval: param(init, "MININT_PS", 0) as u64, tolerance: 2 };
        EthPdMon {
            rep: Reporter::new(init),
            chk: [XgmiiChecker::new(XgmiiCfg::default()), XgmiiChecker::new(XgmiiCfg::default()), XgmiiChecker::new(XgmiiCfg::default()), XgmiiChecker::new(XgmiiCfg::default())],
            xprinted: [0; 4],
            mac: MacChecker::one(cfg),
            mac_printed: 0,
            ptp: PtpChecker::new(PtpCfg::default()),
            ptp_printed: 0,
            pd: PdelayChecker::new(pdcfg),
            pd_printed: 0,
            pins: Log::default(),
            pins_printed: 0,
            i_bus: [[idx_in(init, "a_tx_d"), idx_in(init, "a_tx_c")], [idx_in(init, "b_rx_d"), idx_in(init, "b_rx_c")], [idx_in(init, "b_tx_d"), idx_in(init, "b_tx_c")], [idx_in(init, "a_rx_d"), idx_in(init, "a_rx_c")]],
            i_mld: idx_in(init, "mld"),
            i_mld_n: idx_in(init, "mld_n"),
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            link_ps: param(init, "LINK_PS", 0) as i128,
            cool: param(init, "COOL", 400) as u64,
            cool_left: None,
            started: false,
            done: false,
            clocks: 0,
            t1: None,
            last_t1: None,
            min_int: u64::MAX,
            resp: None,
            completed: VecDeque::new(),
            reported: VecDeque::new(),
            last_n: 0,
            counts: [0; 4],
            link_ok: 0,
            why: Vec::new(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = self.i_bus.iter().any(|p| io.input_has_x(p[0]) || io.input_has_x(p[1])) || io.input_has_x(self.i_mld) || io.input_has_x(self.i_mld_n) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                self.clocks += 1;
                let t = io.time();
                for n in 0..4 {
                    let p = self.i_bus[n];
                    let col = if x { Col::IDLE } else { Col { d: io.input_u64(p[0]), c: io.input_u64(p[1]) as u8 } };
                    self.chk[n].step(t, col);
                }
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on an XGMII pin or the reported meanLinkDelay".into());
                } else {
                    let n = io.input_u64(self.i_mld_n);
                    while self.last_n < n {
                        self.last_n += 1;
                        self.reported.push_back(io.input_u64(self.i_mld) as i64 as i128);
                    }
                }
                self.drain(t);
                report_new(io, &mut self.rep, &self.mac.log, &mut self.mac_printed);
                report_new(io, &mut self.rep, &self.ptp.log, &mut self.ptp_printed);
                report_new(io, &mut self.rep, &self.pd.log, &mut self.pd_printed);
                report_new(io, &mut self.rep, &self.pins, &mut self.pins_printed);
                for n in 0..4 {
                    if n % 2 == 0 {
                        report_new(io, &mut self.rep, &self.chk[n].log, &mut self.xprinted[n]);
                    }
                }
                if !x && io.input_u64(self.i_ext) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let counters = format!(
                            "clocks={} req={} resp={} followup={} complete={} reported={} link_ok={} min_int={} rules=[{}]",
                            self.clocks,
                            self.counts[0],
                            self.counts[1],
                            self.counts[2],
                            self.counts[3],
                            self.last_n,
                            self.link_ok,
                            self.min_int,
                            self.rep.counts()
                        );
                        if self.why.is_empty() && self.completed.len() + self.reported.len() > 1 && self.completed.len() != self.reported.len() {
                            self.why.push(format!("{} completed exchanges, {} reported meanLinkDelays", self.counts[3], self.last_n));
                        }
                        if self.pins.is_empty() && self.why.is_empty() {
                            let name = self.rep.name.clone();
                            finish(io, "ETH", &name, Ok(counters));
                        } else {
                            let name = self.rep.name.clone();
                            finish(io, "ETH", &name, Err(format!("{} ({counters})", self.why.join("; "))));
                        }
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

impl EthPdMon {
    fn drain(&mut self, _t: u64) {
        for n in 0..4 {
            let frames: Vec<_> = self.chk[n].frames.drain(..).collect();
            for f in frames {
                let Ok(p) = frame::parse(&f.body) else { continue };
                let msg = (p.ltype == 0x88F7).then(|| p.data.clone());
                if n == 0 || n == 2 {
                    self.mac.frame(&f, if n == 0 { Dir::Tx } else { Dir::Rx });
                    self.ptp.frame(&f);
                }
                let Some(m) = msg else { continue };
                let ty = m.first().map_or(0xFF, |b| b & 0x0F);
                match (n, ty) {
                    (0, PDELAY_REQ) => {
                        self.pd.req_sent(f.t_ts, &m);
                        if let Some(p) = self.last_t1 {
                            self.min_int = self.min_int.min(f.t_ts - p);
                        }
                        self.last_t1 = Some(f.t_ts);
                        self.t1 = Some(f.t_ts);
                        self.resp = None;
                        self.counts[0] += 1;
                    }
                    (1, PDELAY_REQ) => self.pd.req_received(f.t_ts),
                    (2, PDELAY_RESP) | (2, PDELAY_RESP_FOLLOW_UP) => {
                        self.pd.resp_sent(f.t_ts, &m);
                    }
                    (3, PDELAY_RESP) => {
                        self.counts[1] += 1;
                        if let Some(pdm) = parse(&m) {
                            if pdm.h.flags[0] & eth::ptp::FLAG_TWO_STEP == 0 {
                                self.complete(f.t_ts, &pdm, None);
                            } else {
                                self.resp = Some((pdm, f.t_ts));
                            }
                        }
                    }
                    (3, PDELAY_RESP_FOLLOW_UP) => {
                        self.counts[2] += 1;
                        if let (Some((r, t4)), Some(fu)) = (self.resp.take(), parse(&m)) {
                            self.complete(t4, &r, Some(&fu));
                        }
                    }
                    _ => {}
                }
            }
        }
        while !self.completed.is_empty() && !self.reported.is_empty() {
            let (t4, turn) = self.completed.pop_front().unwrap();
            let rep = self.reported.pop_front().unwrap();
            self.pd.response_reported(t4, turn, rep);
            if (rep - self.link_ps).abs() <= 2 {
                self.link_ok += 1;
            }
        }
    }

    fn complete(&mut self, t4: u64, resp: &Pd, fu: Option<&Pd>) {
        self.counts[3] += 1;
        self.completed.push_back((t4, turnaround(0, resp, fu)));
    }
}
