// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CEC foreign modules: `HdmiCecNode` (a follower / responder, e.g. the TV at logical address 0) and `HdmiCecMon` (the line checker that also ends the run).
//! Both are combinational with a `wake` clock input; the open-drain line is a `cec_lo` pull-low output wire-ANDed by the testbench.
//!
//! `HdmiCecNode` ports: `wake`, `cec` (the resolved line) in, `cec_lo` out. Parameters: `ADDR` (logical address), `PHYS` (physical address A.B.C.D as 16 bits), `DEVTYPE`,
//! `WAKE_PS`, `TIME_UNIT_FS`. It answers <Give Physical Address> with <Report Physical Address>, <Give OSD Name> with <Set OSD Name>, <Get CEC Version> with
//! <CEC Version> and <Give Device Vendor ID> with <Device Vendor ID>. Plusarg `+CEC_FAULT=acklow` (acknowledge held low 1.2 ms instead of 1.3 .. 1.7 ms: CEC-T6; below 1.05 ms the checker reads the pulse as a logical 1).
//!
//! `HdmiCecMon` ports: `wake`, `cec`, `script_done` in (rising edge: the testbench's script is done), `viol[31:0]` out. Parameters: `EXPECT_RX` (messages the node(s) must have
//! received, counted process wide), `EXPECT_FRAMES` (frames the checker must have decoded).

use crate::common::{Reporter, TimeBase, bit, bump, count, finish, idx_in, idx_out, param};
use carcilator_rt::foreign::{Foreign, Init, Io};
use hdmi::cec::{CecChecker, CecNode, Msg};
use hdmi::{Ps, US};

pub struct HdmiCecNode {
    node: CecNode,
    tb: TimeBase,
    seen: usize,
    phys: u16,
    devtype: u8,
    wake: usize,
    line: usize,
    o_lo: usize,
}

impl Foreign for HdmiCecNode {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut node = CecNode::new(param(init, "ADDR", 0) as u8);
        if init.plusarg("CEC_FAULT=") == Some("acklow") {
            node.ack_low = 1_200 * US;
        }
        HdmiCecNode {
            node,
            tb: TimeBase::new(init),
            seen: 0,
            phys: param(init, "PHYS", 0) as u16,
            devtype: param(init, "DEVTYPE", 0) as u8,
            wake: idx_in(init, "wake"),
            line: idx_in(init, "cec"),
            o_lo: idx_out(init, "cec_lo"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_lo, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "HDMI CEC node", w);
        let t: Ps = self.tb.ps(io);
        let line = bit(io, self.line, true);
        let lo = self.node.eval(t, line);
        while self.seen < self.node.received.len() {
            let m = self.node.received[self.seen].clone();
            self.seen += 1;
            bump("cec_rx", 1);
            let me = self.node.addr;
            let reply = match (m.op, m.dest == me) {
                (Some(0x83), true) => Some(Msg::new(me, 15, 0x84, &[(self.phys >> 8) as u8, self.phys as u8, self.devtype])),
                (Some(0x46), true) => Some(Msg::new(me, m.init, 0x47, b"TV")),
                (Some(0x9F), true) => Some(Msg::new(me, m.init, 0x9E, &[5])),
                (Some(0x8C), true) => Some(Msg::new(me, 15, 0x87, &[0x00, 0x00, 0x0C])),
                _ => None,
            };
            if let Some(r) = reply {
                bump("cec_replies", 1);
                self.node.send(r);
            }
        }
        io.set_output(self.o_lo, u64::from(lo));
    }
}

pub struct HdmiCecMon {
    chk: CecChecker,
    rep: Reporter,
    tb: TimeBase,
    printed: usize,
    done: bool,
    prev_end: bool,
    expect_rx: u64,
    expect_frames: usize,
    wake: usize,
    line: usize,
    end: usize,
    o_viol: usize,
}

impl Foreign for HdmiCecMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        HdmiCecMon {
            chk: CecChecker::new(),
            rep: Reporter::new(init),
            tb: TimeBase::new(init),
            printed: 0,
            done: false,
            prev_end: false,
            expect_rx: param(init, "EXPECT_RX", 0) as u64,
            expect_frames: param(init, "EXPECT_FRAMES", 1) as usize,
            wake: idx_in(init, "wake"),
            line: idx_in(init, "cec"),
            end: idx_in(init, "script_done"),
            o_viol: idx_out(init, "viol"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "HDMI CEC monitor", w);
        let t = self.tb.ps(io);
        if !self.done {
            self.chk.eval(t, bit(io, self.line, true));
            while self.printed < self.chk.violations.len() {
                let v = &self.chk.violations[self.printed];
                let (id, line) = (v.rule.id(), format!("{v}"));
                self.printed += 1;
                self.rep.violation(io, "CEC", id, &line);
            }
            let end = bit(io, self.end, false);
            if end && !self.prev_end {
                self.done = true;
                // let the checker see the line idle long enough to close the last frame
                self.chk.eval(t + 20_000 * US, true);
                while self.printed < self.chk.violations.len() {
                    let v = &self.chk.violations[self.printed];
                    let (id, line) = (v.rule.id(), format!("{v}"));
                    self.printed += 1;
                    self.rep.violation(io, "CEC", id, &line);
                }
                let rx = count("cec_rx");
                let counters = format!("frames={} rx={} replies={}", self.chk.frames.len(), rx, count("cec_replies"));
                let mut why = Vec::new();
                if self.chk.frames.len() < self.expect_frames {
                    why.push(format!("only {} frames decoded (need {})", self.chk.frames.len(), self.expect_frames));
                }
                if rx < self.expect_rx {
                    why.push(format!("only {rx} messages received (need {})", self.expect_rx));
                }
                let name = self.rep.name.clone();
                let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
                finish(io, "CEC", &name, res);
            }
            self.prev_end = end;
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
    }
}
