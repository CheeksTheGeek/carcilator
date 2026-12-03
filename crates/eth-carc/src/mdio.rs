// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthMdioPhy` and `EthMdioMon`: the PHY side of the MDIO interface (Clause 22 registers, Clause 45 PMA/PMD and PCS devices) and the bus monitor.
//!
//! * `EthMdioPhy`: CLOCKED on the rising edge of MDC (`carc_clock = "mdc"`): samples MDIO at the edge and says what the PHY drives for the next bit time (`oe`, `o`). The
//!   output follows the edge with no delay; the testbench adds the clock-to-output delay of the PHY (0 .. 300 ns, ETH-D6). The status registers follow the `link`,
//!   `block_lock` and `hi_ber` inputs. Parameter `PHYAD`.
//! * `EthMdioMon`: COMBINATIONAL (time of every input change): MDC and the resolved MDIO value with who drives it (`sta_oe`, `phy_oe`): the frame and timing rules
//!   ETH-D1..D8. When `stop` goes high it compares the decoded frames with the script (`tools/eth/mdio_script.txt`) and prints the closing lines.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::mdio::{MdioMon, MdioPhy, script};

pub struct EthMdioPhy {
    phy: MdioPhy,
    i_mdc: usize,
    i_mdio: usize,
    i_link: usize,
    i_lock: usize,
    i_ber: usize,
    i_cnt: usize,
    i_err: usize,
    o_oe: usize,
    o_o: usize,
    prev: bool,
}

impl Foreign for EthMdioPhy {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthMdioPhy {
            phy: MdioPhy::new(param(init, "PHYAD", 5) as u8),
            i_mdc: idx_in(init, "mdc"),
            i_mdio: idx_in(init, "mdio_i"),
            i_link: idx_in(init, "link"),
            i_lock: idx_in(init, "block_lock"),
            i_ber: idx_in(init, "hi_ber"),
            i_cnt: idx_in(init, "ber_cnt"),
            i_err: idx_in(init, "err_blocks"),
            o_oe: idx_out(init, "oe"),
            o_o: idx_out(init, "o"),
            prev: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_oe, 0);
        io.set_output(self.o_o, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let b = |i: usize| !io.input_has_x(i) && io.input_u64(i) & 1 != 0;
        // an unknown bus value reads as 1 (the pull-up); the monitor reports it
        let mdio = io.input_has_x(self.i_mdio) || io.input_u64(self.i_mdio) & 1 != 0;
        self.phy.status(b(self.i_link), b(self.i_lock), b(self.i_ber));
        self.phy.ber_cnt = io.input_u64(self.i_cnt) as u8;
        self.phy.err_blocks = io.input_u64(self.i_err) as u8;
        let _ = (self.i_mdc, self.prev);
        let d = self.phy.edge(mdio);
        io.set_output(self.o_oe, u64::from(d.is_some()));
        io.set_output(self.o_o, u64::from(d == Some(true)));
    }
}

pub struct EthMdioMon {
    rep: Reporter,
    mon: MdioMon,
    i: [usize; 5],
    o_viol: usize,
    o_done: usize,
    started: bool,
    done: bool,
    printed: [usize; 2],
    x_seen: u64,
}

impl Foreign for EthMdioMon {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        EthMdioMon {
            rep: Reporter::new(init),
            mon: MdioMon::new(),
            i: ["mdc", "bus", "sta_oe", "phy_oe", "stop"].map(|n| idx_in(init, n)),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            started: false,
            done: false,
            printed: [0; 2],
            x_seen: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let pins = &self.i[..4];
            let x = pins.iter().any(|&p| io.input_has_x(p));
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                let v = |n: usize| !io.input_has_x(pins[n]) && io.input_u64(pins[n]) & 1 != 0;
                self.mon.eval(t, v(0), v(1), v(2), v(3), !x);
                if x {
                    self.x_seen += 1;
                }
                report_new(io, &mut self.rep, &self.mon.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.mon.pins, &mut self.printed[1]);
                if !io.input_has_x(self.i[4]) && io.input_u64(self.i[4]) & 1 != 0 {
                    self.done = true;
                    self.conclude(io);
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl EthMdioMon {
    fn conclude(&mut self, io: &mut Io<'_>) {
        let want = script();
        let got = &self.mon.frames;
        let mut why = Vec::new();
        if got.len() != want.len() {
            why.push(format!("{} management frames decoded, the script has {}", got.len(), want.len()));
        }
        if let Some((i, (g, w))) = got.iter().zip(want.iter()).enumerate().find(|(_, (g, w))| g != w) {
            why.push(format!("frame {i}: seen {g:?}, scripted {w:?}"));
        }
        if self.x_seen > 0 {
            why.push(format!("{} evaluations with X / Z on MDC or MDIO", self.x_seen));
        }
        let c45 = got.iter().filter(|f| f.c45).count();
        let counters = format!("frames={} c45={} c22={} rules=[{}]", got.len(), c45, got.len() - c45, self.rep.counts());
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "ETH", &name, res);
    }
}
