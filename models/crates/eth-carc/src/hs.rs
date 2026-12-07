// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthEeeMon`, `EthMergeMon` and `EthAnMon`: the Carcilator monitors of Energy-Efficient Ethernet (LPI transmit state diagram of the 10GBASE-R PCS), the MAC Merge sublayer
//! (mPackets of both directions at the XGMII, verify / respond) and backplane auto-negotiation (DME pages at the pins, base page exchange).
//!
//! * `EthEeeMon` (CLOCKED): one sample per clock of the PCS's LPI state, tx_mode, LPI request and block; `LpiTxChecker` (ETH-E1 .. E6); ends `COOL` clocks after `ext_done`.
//! * `EthMergeMon` (CLOCKED): both XGMII directions assembled into mPackets, `MergeChecker` per direction (ETH-V1 .. V5), `VerifyChecker` (ETH-V6, verifyTime 1 ms: defined here).
//! * `EthAnMon` (COMBINATIONAL): two DME signals; `DmeChecker` per signal (ETH-A1 .. A8) and, for the exchange script, `AnChecker` over the decoded base pages (ETH-A9 .. A11).

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::an::{AnChecker, DmeChecker};
use eth::eee::{LpiTxChecker, Mode, TxSample, TxState};
use eth::merge::{MergeChecker, VerifyChecker};
use eth::pcs::Block;
use eth::rules::{Log, PinRule};
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};
use periph::MS;

pub struct EthEeeMon {
    rep: Reporter,
    chk: LpiTxChecker,
    pins: Log<PinRule>,
    printed: [usize; 2],
    i: [usize; 7],
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
}

impl Foreign for EthEeeMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthEeeMon {
            rep: Reporter::new(init),
            chk: LpiTxChecker::new(),
            pins: Log::default(),
            printed: [0; 2],
            i: ["st", "mode", "lpi_req", "hdr", "data", "valid", "ext_done"].map(|n| idx_in(init, n)),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 100) as u64,
            cool_left: None,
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
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the LPI interface".into());
                } else {
                    let state = match io.input_u64(self.i[0]) {
                        0 => TxState::Active,
                        1 => TxState::Sleep,
                        2 => TxState::Quiet,
                        3 => TxState::Alert,
                        _ => TxState::Wake,
                    };
                    let mode = match io.input_u64(self.i[1]) {
                        0 => Mode::Data,
                        1 => Mode::Quiet,
                        _ => Mode::Alert,
                    };
                    let block = (io.input_u64(self.i[5]) & 1 == 1).then(|| Block { hdr: io.input_u64(self.i[3]) as u8 & 3, payload: io.input_u64(self.i[4]) });
                    self.chk.sample(t, &TxSample { state, mode, lpi_req: io.input_u64(self.i[2]) & 1 == 1, block });
                }
                report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                if !x && io.input_u64(self.i[6]) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let c = &self.chk;
                        let counters = format!("sleeps={} quiets={} refreshes={} wakes={} lpi_blocks={} rules=[{}]", c.sleeps, c.quiets, c.refreshes, c.wakes, c.lpi_blocks, self.rep.counts());
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the LPI interface ({counters})")) };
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

pub struct EthMergeMon {
    rep: Reporter,
    xg: [XgmiiChecker; 2],
    mc: [MergeChecker; 2],
    vc: VerifyChecker,
    pins: Log<PinRule>,
    printed: [usize; 5],
    i: [[usize; 2]; 2],
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
}

impl Foreign for EthMergeMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthMergeMon {
            rep: Reporter::new(init),
            xg: [XgmiiChecker::new(XgmiiCfg::default()), XgmiiChecker::new(XgmiiCfg::default())],
            mc: [MergeChecker::new(0), MergeChecker::new(0)],
            vc: VerifyChecker::new(param(init, "VERIFY_MS", 1) as u64 * MS),
            pins: Log::default(),
            printed: [0; 5],
            i: [[idx_in(init, "a_d"), idx_in(init, "a_c")], [idx_in(init, "b_d"), idx_in(init, "b_c")]],
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 300) as u64,
            cool_left: None,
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
            let x = self.i.iter().any(|p| io.input_has_x(p[0]) || io.input_has_x(p[1])) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on an XGMII pin".into());
                } else {
                    for n in 0..2 {
                        let col = Col { d: io.input_u64(self.i[n][0]), c: io.input_u64(self.i[n][1]) as u8 };
                        self.xg[n].step(t, col);
                        let frames: Vec<_> = self.xg[n].frames.drain(..).collect();
                        for f in frames {
                            let mut v = f.pre.clone();
                            v.push(f.sfd);
                            v.extend_from_slice(&f.body);
                            self.mc[n].mpacket(f.t_first, &v);
                            // verify / respond mPackets: SMD at octet 7
                            match v.get(7).copied() {
                                Some(eth::merge::SMD_V) if n == 0 => self.vc.verify_sent(f.t_first),
                                Some(eth::merge::SMD_R) if n == 1 => {
                                    self.vc.respond_sent(f.t_first);
                                    self.vc.verified();
                                }
                                _ => {}
                            }
                        }
                    }
                }
                report_new(io, &mut self.rep, &self.mc[0].log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.mc[1].log, &mut self.printed[1]);
                report_new(io, &mut self.rep, &self.xg[0].log, &mut self.printed[2]);
                report_new(io, &mut self.rep, &self.xg[1].log, &mut self.printed[3]);
                report_new(io, &mut self.rep, &self.vc.log, &mut self.printed[4]);
                if !x && io.input_u64(self.i_ext) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        self.vc.finish(t);
                        report_new(io, &mut self.rep, &self.vc.log, &mut self.printed[4]);
                        let (a, b) = (&self.mc[0], &self.mc[1]);
                        let counters = format!(
                            "preemptable={} express={} continuations={} verifies={} responds={} rules=[{}]",
                            a.preemptable + b.preemptable,
                            a.express + b.express,
                            a.continuations + b.continuations,
                            a.verifies + b.verifies,
                            a.responds + b.responds,
                            self.rep.counts()
                        );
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

pub struct EthAnMon {
    rep: Reporter,
    dme: [DmeChecker; 2],
    prev: [Option<bool>; 2],
    pins: Log<PinRule>,
    printed: [usize; 3],
    i: [usize; 2],
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    exchange: bool,
    done: bool,
}

impl Foreign for EthAnMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        EthAnMon {
            rep: Reporter::new(init),
            dme: [DmeChecker::new(), DmeChecker::new()],
            prev: [None; 2],
            pins: Log::default(),
            printed: [0; 3],
            i: [idx_in(init, "dme_a"), idx_in(init, "dme_b")],
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            exchange: param(init, "EXCHANGE", 0) != 0,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let t = io.time();
            for n in 0..2 {
                if io.input_has_x(self.i[n]) {
                    if t > 1_000_000 {
                        self.pins.report(PinRule::Unknown, t, "X / Z on a DME signal".into());
                    }
                    continue;
                }
                let v = io.input_u64(self.i[n]) & 1 == 1;
                if self.prev[n].is_some_and(|p| p != v) {
                    self.dme[n].edge(t);
                }
                self.prev[n] = Some(v);
            }
            report_new(io, &mut self.rep, &self.dme[0].log, &mut self.printed[0]);
            report_new(io, &mut self.rep, &self.dme[1].log, &mut self.printed[1]);
            report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
            if !io.input_has_x(self.i_ext) && io.input_u64(self.i_ext) & 1 == 1 {
                self.done = true;
                let mut an = AnChecker::new();
                if self.exchange {
                    let mut pages: Vec<(u64, usize, u64)> = Vec::new();
                    for w in 0..2 {
                        for p in &self.dme[w].pages {
                            pages.push((p.start, w, p.bits));
                        }
                    }
                    pages.sort();
                    for (ts, w, bits) in pages {
                        an.base(ts, w, bits);
                    }
                    an.finish(t);
                }
                let mut printed = 0;
                report_new(io, &mut self.rep, &an.log, &mut printed);
                let counters = format!("pages_a={} pages_b={} rules=[{}]", self.dme[0].pages.len(), self.dme[1].pages.len(), self.rep.counts());
                let name = self.rep.name.clone();
                let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on a DME signal ({counters})")) };
                finish(io, "ETH", &name, res);
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

use eth::train::{FRAME_UI, FrameLock, HandshakeChecker, Parsed, TrainChecker, marker};

/// One direction of the training monitor: frame search, the frame lock diagram, the frame checker.
struct TrainDir {
    buf: Vec<u8>,
    aligned: bool,
    lock: FrameLock,
    chk: TrainChecker,
    parsed: Vec<Parsed>,
}

impl TrainDir {
    fn new() -> TrainDir {
        TrainDir { buf: Vec::new(), aligned: false, lock: FrameLock::default(), chk: TrainChecker::new(), parsed: Vec::new() }
    }

    fn push(&mut self, t: u64, b: u8) {
        self.buf.push(b);
        if !self.aligned {
            if self.buf.len() > 32 {
                self.buf.remove(0);
            }
            if self.buf.len() == 32 && self.buf == marker() {
                self.aligned = true;
            }
            return;
        }
        if self.buf.len() == FRAME_UI {
            let valid = self.buf[..32] == marker()[..];
            let slip = self.lock.marker(valid);
            let p = self.chk.frame(t, &self.buf);
            self.parsed.push(p);
            self.buf.clear();
            if slip {
                self.aligned = false;
            }
        }
    }
}

/// `EthTrainMon`: the training frames of two stations, one bit per UI clock; the frame lock diagram and `TrainChecker` per direction (ETH-R1 .. R5) and `HandshakeChecker` for
/// the requests of each station against the status of the other (ETH-R6, R7).
pub struct EthTrainMon {
    rep: Reporter,
    d: [TrainDir; 2],
    hs: [HandshakeChecker; 2],
    paired: usize,
    pins: Log<PinRule>,
    printed: [usize; 7],
    i_bit: [usize; 2],
    i_ext: usize,
    o_viol: usize,
    o_done: usize,
    cool: u64,
    cool_left: Option<u64>,
    started: bool,
    done: bool,
}

impl Foreign for EthTrainMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthTrainMon {
            rep: Reporter::new(init),
            d: [TrainDir::new(), TrainDir::new()],
            hs: [HandshakeChecker::new(), HandshakeChecker::new()],
            paired: 0,
            pins: Log::default(),
            printed: [0; 7],
            i_bit: [idx_in(init, "bit_a"), idx_in(init, "bit_b")],
            i_ext: idx_in(init, "ext_done"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            cool: param(init, "COOL", 5000) as u64,
            cool_left: None,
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
            let x = self.i_bit.iter().any(|&p| io.input_has_x(p)) || io.input_has_x(self.i_ext);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on a training bit stream".into());
                } else {
                    for n in 0..2 {
                        let b = io.input_u64(self.i_bit[n]) as u8 & 1;
                        self.d[n].push(t, b);
                    }
                    while self.paired < self.d[0].parsed.len().min(self.d[1].parsed.len()) {
                        let (a, b) = (self.d[0].parsed[self.paired].clone(), self.d[1].parsed[self.paired].clone());
                        if a.coding_ok && b.coding_ok {
                            self.hs[0].frame(t, &a.cu, &b.st);
                            self.hs[1].frame(t, &b.cu, &a.st);
                        }
                        self.paired += 1;
                    }
                }
                report_new(io, &mut self.rep, &self.d[0].chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.d[1].chk.log, &mut self.printed[1]);
                report_new(io, &mut self.rep, &self.hs[0].log, &mut self.printed[2]);
                report_new(io, &mut self.rep, &self.hs[1].log, &mut self.printed[3]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[4]);
                if !x && io.input_u64(self.i_ext) & 1 == 1 && self.cool_left.is_none() {
                    self.cool_left = Some(self.cool);
                }
                match self.cool_left {
                    Some(0) => {
                        self.done = true;
                        let counters = format!(
                            "frames_a={} frames_b={} handshakes={} lock_a={} lock_b={} rules=[{}]",
                            self.d[0].parsed.len(),
                            self.d[1].parsed.len(),
                            self.hs[0].handshakes + self.hs[1].handshakes,
                            u8::from(self.d[0].lock.frame_lock),
                            u8::from(self.d[1].lock.frame_lock),
                            self.rep.counts()
                        );
                        let name = self.rep.name.clone();
                        let res = if self.pins.is_empty() { Ok(counters) } else { Err(format!("X / Z on the training bit streams ({counters})")) };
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
