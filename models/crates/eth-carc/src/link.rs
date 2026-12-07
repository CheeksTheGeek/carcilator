// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthXgmiiLink`: both directions of a 10 Gb/s link at the XGMII (64-bit columns, 156.25 MHz). CLOCKED (`carc_clock = "clk"`): on each rising edge it takes the
//! two 64-bit / 8-bit control pairs, runs the XGMII checker on each direction (character rules `ETH-X*`, frame assembly) and feeds the frames to the MAC checker (A to B
//! is the transmit side of station A, B to A its receive side, so a PAUSE or PFC sent by B inhibits the frames of A). After `FRAMES_A` / `FRAMES_B` frames and a
//! cooldown it compares every frame bit for bit with the schedule (`tools/eth/sched.txt`) and prints the closing lines (`ETH E2E PASS|FAIL`, `ETH RULES [..] ids`).
//!
//! `PTP` = 1: the PTP run (sections [PA] / [PB] of the schedule): the frames are not compared bit for bit (their timestamps depend on the time) but judged by the PTP checker
//! (rules ETH-T*); the run ends when the stations signal `ext_done`. Parameters: `FRAMES_A`, `FRAMES_B` (frames each station sends), `MAXSZ` (0 basic, 1 Q-tagged, 2 envelope), `RXB` (1: judge the B to A direction with the receive side
//! gap rule ETH-X8 instead of the deficit idle count), `COOL` (columns of cooldown), `TIME_UNIT_FS`. Plusarg `+ETH_QUIET`.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::frame;
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize};
use eth::ptp::{PtpCfg, PtpChecker};
use eth::rules::{Log, PinRule};
use eth::sched::{Sched, Who};
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};

pub struct EthXgmiiLink {
    rep: Reporter,
    sched: Sched,
    chk: [XgmiiChecker; 2],
    xprinted: [usize; 2],
    pins: Log<PinRule>,
    pins_printed: usize,
    mac: MacChecker,
    ptp: Option<PtpChecker>,
    ptp_printed: usize,
    i_ext: usize,
    done: bool,
    started: bool,
    i_a: [usize; 2],
    i_b: [usize; 2],
    o_viol: usize,
    o_done: usize,
    want: [usize; 2],
    seen: [usize; 2],
    cool: u64,
    cool_left: Option<u64>,
    why: Vec<String>,
    mac_printed: usize,
    pause_frames: u64,
    pfc_frames: u64,
    clocks: u64,
    x_cols: u64,
}

impl Foreign for EthXgmiiLink {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = MacCfg::new(100);
        cfg.max = match param(init, "MAXSZ", 2) {
            0 => MaxSize::Basic,
            1 => MaxSize::QTagged,
            _ => MaxSize::Envelope,
        };
        // XGMII: the gap between frames is judged by the XGMII rules (the Deficit Idle Count may shorten it by up to three octets, 46.3.1.4)
        cfg.ipg_bits = None;
        EthXgmiiLink {
            rep: Reporter::new(init),
            sched: Sched::load().with_seed(crate::common::seed(init)),
            chk: [XgmiiChecker::new(XgmiiCfg::default()), XgmiiChecker::new(XgmiiCfg { rx_side: param(init, "RXB", 0) != 0, lpi: false })],
            xprinted: [0; 2],
            pins: Log::default(),
            pins_printed: 0,
            mac: MacChecker::one(cfg),
            ptp: (param(init, "PTP", 0) != 0).then(|| PtpChecker::new(PtpCfg::default())),
            ptp_printed: 0,
            i_ext: idx_in(init, "ext_done"),
            done: false,
            started: false,
            i_a: [idx_in(init, "a_d"), idx_in(init, "a_c")],
            i_b: [idx_in(init, "b_d"), idx_in(init, "b_c")],
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            want: [param(init, "FRAMES_A", 1) as usize, param(init, "FRAMES_B", 1) as usize],
            seen: [0; 2],
            cool: param(init, "COOL", 400) as u64,
            cool_left: None,
            why: Vec::new(),
            mac_printed: 0,
            pause_frames: 0,
            pfc_frames: 0,
            clocks: 0,
            x_cols: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let ports = [self.i_a, self.i_b];
            let x = ports.iter().any(|p| io.input_has_x(p[0]) || io.input_has_x(p[1]));
            if !x {
                self.started = true;
            }
            if self.started {
                self.clocks += 1;
                let t = io.time();
                for (n, p) in ports.iter().enumerate() {
                    let col = if x { Col::IDLE } else { Col { d: io.input_u64(p[0]), c: io.input_u64(p[1]) as u8 } };
                    self.chk[n].step(t, col);
                }
                if x {
                    self.x_cols += 1;
                    self.pins.report(PinRule::Unknown, t, "X / Z on an XGMII pin".into());
                }
                self.drain(io);
                let ready = if self.ptp.is_some() { !io.input_has_x(self.i_ext) && io.input_u64(self.i_ext) & 1 != 0 } else { self.seen[0] >= self.want[0] && self.seen[1] >= self.want[1] };
                match self.cool_left {
                    None if ready => self.cool_left = Some(self.cool),
                    Some(0) => {
                        self.done = true;
                        self.conclude(io);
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

impl EthXgmiiLink {
    fn drain(&mut self, io: &mut Io<'_>) {
        for n in 0..2 {
            let who = if n == 0 { Who::A } else { Who::B };
            let frames: Vec<_> = self.chk[n].frames.drain(..).collect();
            for f in frames {
                self.mac.frame(&f, if n == 0 { Dir::Tx } else { Dir::Rx });
                let i = self.seen[n];
                self.seen[n] += 1;
                if let Ok(p) = frame::parse(&f.body)
                    && p.ltype == frame::TYPE_MAC_CONTROL
                {
                    match p.data.get(0..2) {
                        Some([0, 1]) => self.pause_frames += 1,
                        Some([1, 1]) => self.pfc_frames += 1,
                        _ => {}
                    }
                }
                if let Some(p) = &mut self.ptp {
                    p.frame(&f);
                    continue;
                }
                match self.sched.frame(who, i) {
                    Some(want) if want.octets() == f.body => {}
                    Some(_) => self.why.push(format!("station {who:?} frame {i} differs from the schedule ({} octets seen)", f.body.len())),
                    None => self.why.push(format!("station {who:?} sent frame {i}, the schedule has {}", self.sched.rows(who).len())),
                }
            }
            report_new(io, &mut self.rep, &self.chk[n].log, &mut self.xprinted[n]);
        }
        report_new(io, &mut self.rep, &self.mac.log, &mut self.mac_printed);
        report_new(io, &mut self.rep, &self.pins, &mut self.pins_printed);
        if let Some(p) = &self.ptp {
            report_new(io, &mut self.rep, &p.log, &mut self.ptp_printed);
        }
    }

    fn conclude(&mut self, io: &mut Io<'_>) {
        let mut why = std::mem::take(&mut self.why);
        let mut ptp_counts = String::new();
        if let Some(p) = &mut self.ptp {
            p.finish(u64::MAX / 2);
            report_new(io, &mut self.rep, &p.log, &mut self.ptp_printed);
            ptp_counts = format!(" sync={} sync2={} followup={} delay_req={} delay_resp={}", p.counts[0], p.counts[1], p.counts[2], p.counts[3], p.counts[4]);
        }
        for n in 0..2 {
            if self.ptp.is_none() && self.seen[n] != self.want[n] {
                why.push(format!("station {} sent {} frames, expected {}", if n == 0 { 'A' } else { 'B' }, self.seen[n], self.want[n]));
            }
        }
        if self.x_cols > 0 {
            why.push(format!("{} columns with X / Z on the pins", self.x_cols));
        }
        let counters = format!("a_frames={} b_frames={} pause={} pfc={} clocks={} {} rules=[{}]", self.seen[0], self.seen[1], self.pause_frames, self.pfc_frames, self.clocks, ptp_counts, self.rep.counts());
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "ETH", &name, res);
    }
}
