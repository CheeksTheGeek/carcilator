// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `TsnPortMon`: the Carcilator monitor of a transmitting TSN Bridge Port at a 10 Gb/s XGMII. CLOCKED on the XGMII clock (`carc_clock = "clk"`).
//!
//! Inputs: the 64-bit / 8-bit XGMII column the Port launched (`d`, `c`), the side bands of the Port (`gate`: OperGateStates, `ovr`: TransmissionOverrun, `ccerr`: ConfigChangeError;
//! `enq_*`: the frame queued in this column). Everything is attributed to the instant it was launched: a column sampled at the edge at time t was launched one clock earlier.
//! The frames are assembled by the `eth` XGMII checker (character rules `ETH-X*`) and judged by the `eth` MAC checker and [`tsn::port::PortChecker`] against the scenario
//! `SCN` of `tools/tsn/sched.txt` (rules `TSN-G*`, `TSN-S*`, `TSN-C*`). The checker computes the gate states and the credit itself; the side bands are only compared with its values.
//!
//! The run ends `COOL` columns after the last scenario frame was queued and nothing was on the line, or at `MAXC` columns (a failure). Parameters: `SCN`, `COOL`, `CLK_PS`, `MAXC`.
//! Plusarg `+SEED=n` shifts the schedule like the reference (`tsn::sched::shift_cols`).

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new, report_new_eth, seed};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::mac::{Dir, MacCfg, MacChecker, MaxSize};
use eth::rules::PinRule as EthPin;
use eth::xgmii::{Col, XgmiiCfg, XgmiiChecker};
use tsn::port::PortChecker;
use tsn::rules::{Log, PinRule};
use tsn::sched::{self, Scenario};

pub struct TsnPortMon {
    rep: Reporter,
    scn: Scenario,
    seed: usize,
    chk: PortChecker,
    xg: XgmiiChecker,
    mac: MacChecker,
    pins: Log<PinRule>,
    _eth_pin: Option<EthPin>,
    printed: [usize; 7],
    i_d: usize,
    i_c: usize,
    i_gate: usize,
    i_ovr: usize,
    i_ccerr: usize,
    i_enq: [usize; 4],
    o_viol: usize,
    o_done: usize,
    clk_ps: u64,
    cool: u64,
    maxc: u64,
    idle_cols: u64,
    cols: u64,
    enq_seen: usize,
    frames: u64,
    expected: usize,
    last_ovr: u64,
    last_ccerr: u64,
    x_cols: u64,
    started: bool,
    trace: bool,
    done: bool,
    why: Vec<String>,
}

impl Foreign for TsnPortMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let name = init.param_int("SCN").unwrap_or(0);
        let scn = sched::load_index(name as usize);
        let sd = seed(init);
        let scn_cool = scn.cool;
        let mut mc = MacCfg::new(100);
        mc.max = MaxSize::QTagged;
        mc.ipg_bits = None;
        let expected = scn.enq.iter().filter(|e| !(scn.sdu[e.prio as usize] > 0 && e.len - 22 > scn.sdu[e.prio as usize])).count();
        TsnPortMon {
            rep: Reporter::new(init),
            chk: PortChecker::new(scn.port_cfg(sd)),
            scn,
            seed: sd,
            xg: XgmiiChecker::new(XgmiiCfg::default()),
            mac: MacChecker::one(mc),
            pins: Log::default(),
            _eth_pin: None,
            printed: [0; 7],
            i_d: idx_in(init, "d"),
            i_c: idx_in(init, "c"),
            i_gate: idx_in(init, "gate"),
            i_ovr: idx_in(init, "ovr"),
            i_ccerr: idx_in(init, "ccerr"),
            i_enq: ["enq_v", "enq_prio", "enq_len", "enq_id"].map(|n| idx_in(init, n)),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            clk_ps: param(init, "CLK_PS", 6400) as u64,
            cool: (param(init, "COOL", 100) as u64).max(scn_cool),
            maxc: param(init, "MAXC", 200000) as u64,
            idle_cols: 0,
            cols: 0,
            enq_seen: 0,
            frames: 0,
            expected,
            last_ovr: 0,
            last_ccerr: 0,
            x_cols: 0,
            started: false,
            trace: init.test_plusarg("TSN_TRACE"),
            done: false,
            why: Vec::new(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let pins = [self.i_d, self.i_c, self.i_gate, self.i_ovr, self.i_ccerr, self.i_enq[0], self.i_enq[1], self.i_enq[2], self.i_enq[3]];
            let x = pins.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                self.cols += 1;
                let now = io.time();
                let t = now.saturating_sub(self.clk_ps);
                if x {
                    self.x_cols += 1;
                    self.pins.report(PinRule::Unknown, t, "X / Z on a pin of the Port".into());
                    self.xg.step(t, Col::IDLE);
                } else {
                    if io.input_u64(self.i_enq[0]) & 1 == 1 {
                        let (prio, len, id) = (io.input_u64(self.i_enq[1]) as u8, io.input_u64(self.i_enq[2]) as u32, io.input_u64(self.i_enq[3]) as u32);
                        self.chk.enq(t, id, prio, len);
                        self.enq_seen += 1;
                        self.idle_cols = 0;
                    }
                    let col = Col { d: io.input_u64(self.i_d), c: io.input_u64(self.i_c) as u8 };
                    let before = self.xg.in_frame();
                    self.xg.step(t, col);
                    if before || self.xg.in_frame() {
                        self.idle_cols = 0;
                    } else {
                        self.idle_cols += 1;
                    }
                    self.chk.gate_obs(t, io.input_u64(self.i_gate) as u8);
                    self.last_ovr = io.input_u64(self.i_ovr);
                    self.last_ccerr = io.input_u64(self.i_ccerr);
                }
                self.drain(io);
                let all_queued = self.enq_seen >= self.scn.enq.len();
                if all_queued && self.idle_cols >= self.cool {
                    self.done = true;
                    self.conclude(io, t);
                } else if self.cols >= self.maxc {
                    self.done = true;
                    self.why.push(format!("watchdog: {} columns without the scenario finishing ({} of {} frames queued, {} transmitted)", self.cols, self.enq_seen, self.scn.enq.len(), self.frames));
                    self.conclude(io, t);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl TsnPortMon {
    fn drain(&mut self, io: &mut Io<'_>) {
        let frames: Vec<_> = self.xg.frames.drain(..).collect();
        for f in frames {
            self.mac.frame(&f, Dir::Tx);
            self.frames += 1;
            if self.trace {
                io.print(&format!("TSN FRAME t={} ps len={} id={:?}\n", f.t_first, f.body.len(), sched::identify(&f.body).map(|x| x.0)));
            }
            match sched::identify(&f.body) {
                Some((id, prio, len)) => self.chk.tx(f.t_first, id, prio, len),
                None => self.why.push(format!("a frame of {} octets without the scenario's tag at {} ps", f.body.len(), f.t_first)),
            }
            let want = self.scn.frames(self.seed).iter().find(|x| Some(x.0) == sched::identify(&f.body).map(|y| y.0)).copied();
            if let Some((id, _, prio, len)) = want {
                if sched::frame_octets(self.seed, id, prio, len) != f.body {
                    self.why.push(format!("frame {id} differs from the scenario's octets"));
                }
            }
        }
        report_new_eth(io, &mut self.rep, &self.xg.log, &mut self.printed[0]);
        report_new_eth(io, &mut self.rep, &self.mac.log, &mut self.printed[1]);
        report_new(io, &mut self.rep, &self.pins, &mut self.printed[2]);
        report_new(io, &mut self.rep, &self.chk.logs.gcl, &mut self.printed[3]);
        report_new(io, &mut self.rep, &self.chk.logs.sel, &mut self.printed[4]);
        report_new(io, &mut self.rep, &self.chk.logs.cbs, &mut self.printed[5]);
    }

    fn conclude(&mut self, io: &mut Io<'_>, t: u64) {
        let ccerr = if self.scn.cycle_ns > 0 { Some(self.last_ccerr) } else { None };
        self.chk.finish(t, Some(self.last_ovr), ccerr);
        self.drain(io);
        let mut why = std::mem::take(&mut self.why);
        if self.x_cols > 0 {
            why.push(format!("{} columns with X / Z on the pins", self.x_cols));
        }
        if self.frames as usize != self.expected {
            why.push(format!("{} frames were transmitted, the scenario queues {} that are not discarded", self.frames, self.expected));
        }
        let counters = format!(
            "scenario={} seed={} frames={} enq={} expected={} gate_obs={} overruns={} cols={} rules=[{}]",
            self.scn.name,
            self.seed,
            self.frames,
            self.enq_seen,
            self.expected,
            self.chk.gate_obs,
            self.chk.overruns,
            self.cols,
            self.rep.counts()
        );
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "TSN", &name, res);
    }
}
