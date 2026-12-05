// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthFecMon`: a transmitting BASE-R FEC (IEEE 802.3-2022 Clause 74) at the PMA service interface. CLOCKED. The FEC block of 2112 bits is delivered as 32 chunks of 66 bits per
//! clock (`w_hdr[1:0]` the first two bits of the chunk, `w_data[63:0]` the next 64, bit 0 first), `start` marks the first chunk of a block. The monitor judges every block with the FEC rules
//! ETH-F1..F3, decodes the 64B/66B blocks, judges them with the 10GBASE-R block rules, assembles the frames and compares them bit for bit with the schedule of station A
//! (`tools/eth/sched.txt`); it ends the run after `FRAMES` frames and `COOL` further blocks.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::fecchk::FecChecker;
use eth::rules::{Log, PinRule};
use eth::sched::{Sched, Who};
use eth::xgmii::{XgmiiCfg, XgmiiChecker};

pub struct EthFecMon {
    rep: Reporter,
    sched: Sched,
    fec: FecChecker,
    xg: XgmiiChecker,
    pins: Log<PinRule>,
    printed: [usize; 4],
    i_hdr: usize,
    i_data: usize,
    i_start: usize,
    o_viol: usize,
    o_done: usize,
    want: usize,
    seen: usize,
    cool: u64,
    max_blocks: u64,
    cool_left: Option<u64>,
    why: Vec<String>,
    bits: Vec<u8>,
    chunks: u32,
    aligned: bool,
    started: bool,
    done: bool,
}

impl Foreign for EthFecMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthFecMon {
            rep: Reporter::new(init),
            sched: Sched::load().with_seed(crate::common::seed(init)),
            fec: FecChecker::new(),
            xg: XgmiiChecker::new(XgmiiCfg::default()),
            pins: Log::default(),
            printed: [0; 4],
            i_hdr: idx_in(init, "w_hdr"),
            i_data: idx_in(init, "w_data"),
            i_start: idx_in(init, "start"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            want: param(init, "FRAMES", 1) as usize,
            seen: 0,
            cool: param(init, "COOL", 100) as u64,
            max_blocks: param(init, "MAXB", 400) as u64,
            cool_left: None,
            why: Vec::new(),
            bits: Vec::new(),
            chunks: 0,
            aligned: false,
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
            let x = io.input_has_x(self.i_hdr) || io.input_has_x(self.i_data) || io.input_has_x(self.i_start);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the FEC block interface".into());
                } else {
                    let start = io.input_u64(self.i_start) & 1 != 0;
                    if start {
                        self.aligned = true;
                        self.chunks = 0;
                        self.bits.clear();
                    }
                    if self.aligned {
                        let h = io.input_u64(self.i_hdr);
                        let d = io.input_u64(self.i_data);
                        self.bits.push((h & 1) as u8);
                        self.bits.push((h >> 1 & 1) as u8);
                        for i in 0..64 {
                            self.bits.push((d >> i & 1) as u8);
                        }
                        self.chunks += 1;
                        if self.chunks == 32 {
                            self.fec.block(t, &self.bits);
                            self.bits.clear();
                            self.chunks = 0;
                            for (tc, col) in std::mem::take(&mut self.fec.pcs.cols) {
                                self.xg.step(tc, col);
                            }
                            let frames: Vec<_> = self.xg.frames.drain(..).collect();
                            for f in frames {
                                let i = self.seen;
                                self.seen += 1;
                                match self.sched.frame(Who::A, i) {
                                    Some(w) if w.octets() == f.body => {}
                                    Some(_) => self.why.push(format!("frame {i} differs from the schedule ({} octets seen)", f.body.len())),
                                    None => self.why.push(format!("frame {i} decoded, the schedule has {}", self.sched.rows(Who::A).len())),
                                }
                            }
                            if self.fec.blocks >= self.max_blocks {
                                self.cool_left = Some(0);
                            }
                            match self.cool_left {
                                None if self.seen >= self.want => self.cool_left = Some(self.cool),
                                Some(n) if n > 0 => self.cool_left = Some(n - 1),
                                _ => {}
                            }
                        }
                    }
                }
                report_new(io, &mut self.rep, &self.fec.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
                if self.cool_left == Some(0) {
                    self.done = true;
                    self.conclude(io);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl EthFecMon {
    fn conclude(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.fec.finish(t);
        report_new(io, &mut self.rep, &self.fec.log, &mut self.printed[0]);
        // the block and character rules of a stream the transcoder has made undecodable are consequences of ETH-F3, not further violations
        if !self.fec.log.v.iter().any(|v| v.rule == eth::rules::FecRule::Transcode) {
            report_new(io, &mut self.rep, &self.fec.pcs.log, &mut self.printed[1]);
            report_new(io, &mut self.rep, &self.xg.log, &mut self.printed[3]);
        }
        let mut why = std::mem::take(&mut self.why);
        if self.seen != self.want {
            why.push(format!("{} frames decoded, {} expected", self.seen, self.want));
        }
        if !self.pins.is_empty() {
            why.push("X / Z on the block interface".into());
        }
        let counters = format!("frames={} fec_blocks={} good={} rules=[{}]", self.seen, self.fec.blocks, self.fec.good, self.rep.counts());
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "ETH", &name, res);
    }
}
