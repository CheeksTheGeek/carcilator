// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthGmiiMon` and `EthMiiMon`: monitors of the byte-wide (GMII, Clause 35) and nibble-wide (MII, Clause 22) transmit or receive pins of station A. COMBINATIONAL (no
//! `carc_clock`): evaluated on every input change with `io.time()`, so the clock edges and the instants the data pins move are known to the picosecond and the setup,
//! hold, clock-to-output and clock-shape rules are exact. They assemble the frames, run the MAC checker (rules `ETH-M*`; here the interpacket gap rule ETH-M9 applies:
//! 96 bit times at 1 Gb/s, 100 Mb/s or 10 Mb/s), compare every frame bit for bit with the schedule of station A (`tools/eth/sched.txt`) and end the run after `FRAMES`
//! frames and `COOL` further clocks.
//!
//! Parameters: `FRAMES`, `MAXSZ` (0 basic, 1 Q-tagged, 2 envelope), `COOL`; MII: `RATE` (100 or 10 Mb/s), `SIDE` (0 transmit pins, 1 receive pins); `TIME_UNIT_FS`.

use crate::common::{Reporter, TimeBase, bit, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::gmii::GmiiMon;
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize, WireFrame};
use eth::mii::{MiiMon, Side};
use eth::ptp::{PtpCfg, PtpChecker};
use eth::sched::{Sched, Who};

/// The part both monitors share: MAC checking, schedule comparison, the closing lines.
struct Run {
    rep: Reporter,
    sched: Sched,
    mac: MacChecker,
    ptp: Option<PtpChecker>,
    want: usize,
    seen: usize,
    cool: u64,
    last: u64,
    why: Vec<String>,
    printed: [usize; 5],
    done: bool,
    started: bool,
    o_viol: usize,
    o_done: usize,
    tb: TimeBase,
}

impl Run {
    fn new(init: &Init<'_>, bit_ps: u64, rx: bool) -> Run {
        let mut cfg = MacCfg::new(bit_ps);
        cfg.max = match param(init, "MAXSZ", 2) {
            0 => MaxSize::Basic,
            1 => MaxSize::QTagged,
            _ => MaxSize::Envelope,
        };
        cfg.exact_preamble = !rx;
        Run {
            rep: Reporter::new(init),
            sched: Sched::load().with_seed(crate::common::seed(init)),
            mac: MacChecker::one(cfg),
            ptp: (param(init, "PTP", 0) != 0).then(|| PtpChecker::new(PtpCfg::default())),
            want: param(init, "FRAMES", 1) as usize,
            seen: 0,
            cool: param(init, "COOL", 40) as u64,
            last: 0,
            why: Vec::new(),
            printed: [0; 5],
            done: false,
            started: false,
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            tb: TimeBase::new(init),
        }
    }

    fn frames(&mut self, frames: Vec<WireFrame>, cycles: u64) {
        for f in frames {
            self.mac.frame(&f, Dir::Tx);
            self.last = cycles;
            let i = self.seen;
            self.seen += 1;
            if let Some(p) = &mut self.ptp {
                p.frame(&f);
                continue;
            }
            match self.sched.frame(Who::A, i) {
                Some(want) if want.octets() == f.body => {}
                Some(_) => self.why.push(format!("frame {i} differs from the schedule ({} octets seen)", f.body.len())),
                None => self.why.push(format!("frame {i} sent, the schedule has {}", self.sched.rows(Who::A).len())),
            }
        }
    }

    /// Finish the run once the frames are in and the line was quiet for `cool` clocks.
    fn finished(&mut self, io: &mut Io<'_>, cycles: u64, counters: String, extra: Vec<String>) {
        // the PTP run ends when the line has been quiet for `cool` clocks (a fault may drop a frame); the plain run when the scheduled frames are in
        let enough = if self.ptp.is_some() { self.seen > 0 } else { self.seen >= self.want };
        if self.done || !enough || cycles < self.last + self.cool {
            return;
        }
        self.done = true;
        let mut counters = counters;
        if let Some(p) = &mut self.ptp {
            p.finish(u64::MAX / 2);
            counters.push_str(&format!(" sync={} sync2={} followup={}", p.counts[0], p.counts[1], p.counts[2]));
        }
        if let Some(p) = &self.ptp {
            report_new(io, &mut self.rep, &p.log, &mut self.printed[4]);
        }
        let mut why = std::mem::take(&mut self.why);
        why.extend(extra);
        if self.ptp.is_none() && self.seen != self.want {
            why.push(format!("{} frames seen, {} expected", self.seen, self.want));
        }
        let counters = format!("frames={} {counters} rules=[{}]", self.seen, self.rep.counts());
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "ETH", &name, res);
    }

    /// Print the PTP violations not yet printed (the run has no frame to compare, the checker is the verdict).
    fn ptp_report(&mut self, io: &mut Io<'_>) {
        if let Some(p) = &self.ptp {
            report_new(io, &mut self.rep, &p.log, &mut self.printed[4]);
        }
    }

    fn outputs(&self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

pub struct EthGmiiMon {
    run: Run,
    mon: GmiiMon,
    i: [usize; 4],
}

impl Foreign for EthGmiiMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        EthGmiiMon { run: Run::new(init, 1000, false), mon: GmiiMon::new(), i: [idx_in(init, "clk"), idx_in(init, "en"), idx_in(init, "er"), idx_in(init, "d")] }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.run.outputs(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.run.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.run.started = true;
            }
            if self.run.started {
                let t = self.run.tb.ps(io);
                let d = io.input_u64(self.i[3]) as u8;
                let (clk, en, er) = (bit(io, self.i[0], false), bit(io, self.i[1], false), bit(io, self.i[2], false));
                self.mon.eval(t, clk, en, er, d, !x);
                if en {
                    self.run.last = self.mon.cycles;
                }
                let fr = self.mon.take_frames();
                self.run.frames(fr, self.mon.cycles);
                let r = &mut self.run;
                report_new(io, &mut r.rep, &r.mac.log, &mut r.printed[0]);
                report_new(io, &mut r.rep, &self.mon.log, &mut r.printed[1]);
                report_new(io, &mut r.rep, &self.mon.pins, &mut r.printed[2]);
                self.run.ptp_report(io);
                let extra = if self.mon.pins.is_empty() { vec![] } else { vec!["X / Z on the GMII pins".to_string()] };
                self.run.finished(io, self.mon.cycles, format!("clocks={}", self.mon.cycles), extra);
            }
        }
        self.run.outputs(io);
    }
}

pub struct EthMiiMon {
    run: Run,
    mon: MiiMon,
    i: [usize; 4],
}

impl Foreign for EthMiiMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let rate = param(init, "RATE", 100) as u64;
        let side = if param(init, "SIDE", 0) != 0 { Side::Rx } else { Side::Tx };
        let bit_ps = if rate == 100 { 10_000 } else { 100_000 };
        EthMiiMon { run: Run::new(init, bit_ps, side == Side::Rx), mon: MiiMon::new(side, rate), i: [idx_in(init, "clk"), idx_in(init, "en"), idx_in(init, "er"), idx_in(init, "d")] }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.run.outputs(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.run.done {
            let x = self.i.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.run.started = true;
            }
            if self.run.started {
                let t = self.run.tb.ps(io);
                let d = io.input_u64(self.i[3]) as u8;
                let (clk, en, er) = (bit(io, self.i[0], false), bit(io, self.i[1], false), bit(io, self.i[2], false));
                self.mon.eval(t, clk, en, er, d, !x);
                if en {
                    self.run.last = self.mon.cycles;
                }
                let fr = self.mon.take_frames();
                self.run.frames(fr, self.mon.cycles);
                let r = &mut self.run;
                report_new(io, &mut r.rep, &r.mac.log, &mut r.printed[0]);
                report_new(io, &mut r.rep, &self.mon.log, &mut r.printed[1]);
                report_new(io, &mut r.rep, &self.mon.pins, &mut r.printed[2]);
                self.run.ptp_report(io);
                let extra = if self.mon.pins.is_empty() { vec![] } else { vec!["X / Z on the MII pins".to_string()] };
                self.run.finished(io, self.mon.cycles, format!("clocks={}", self.mon.cycles), extra);
            }
        }
        self.run.outputs(io);
    }
}
