// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RRAP monitor of the SSIC testbench (`rtl/usb3_ref/tb_ssic.sv`, README 7.53): reads the two serial lines of the defined-here interface (one bit per clock, a packet is 32 consecutive valid
//! bits, byte 0 first, bit 0 first), hands each packet to `usb3::ssic::RrapChecker` (rules `SSIC-1 .. SSIC-6`) with the time of its last bit, and ends the run once the Master is done.

use carcilator_rt::foreign::{Foreign, Init, Io};
use usb3::ssic::RrapChecker;

pub struct SsicMon {
    v: [usize; 2],
    d: [usize; 2],
    mdone: usize,
    mbad: usize,
    n: [u32; 2],
    w: [u32; 2],
    chk: RrapChecker,
    cmds: u64,
    rsps: u64,
    cyc: u64,
    done_at: Option<u64>,
    quiet: bool,
    reported: bool,
}

impl Foreign for SsicMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let i = |n: &str| crate::idx_in(init, n);
        SsicMon {
            v: [i("m2t_v"), i("t2m_v")],
            d: [i("m2t_d"), i("t2m_d")],
            mdone: i("mdone"),
            mbad: i("mbad"),
            n: [0; 2],
            w: [0; 2],
            chk: RrapChecker::new(),
            cmds: 0,
            rsps: 0,
            cyc: 0,
            done_at: None,
            quiet: init.test_plusarg("USB3_QUIET"),
            reported: false,
        }
    }

    fn reset(&mut self, _io: &mut Io<'_>) {}

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.cyc += 1;
        for dir in 0..2 {
            let valid = !io.input_has_x(self.v[dir]) && io.input_u64(self.v[dir]) & 1 != 0;
            if valid {
                let bit = u32::from(io.input_u64(self.d[dir]) & 1 != 0);
                self.w[dir] |= bit << self.n[dir];
                self.n[dir] += 1;
                if self.n[dir] == 32 {
                    let w = self.w[dir];
                    self.n[dir] = 0;
                    self.w[dir] = 0;
                    let before = self.chk.v.len();
                    if dir == 0 {
                        self.cmds += 1;
                        self.chk.master(t, w);
                    } else {
                        self.rsps += 1;
                        self.chk.target(t, w);
                    }
                    for v in &self.chk.v[before..] {
                        if !self.quiet {
                            io.print(&format!("USB3 VIOLATION [ssic] {v}\n"));
                        }
                    }
                }
            } else {
                self.n[dir] = 0;
                self.w[dir] = 0;
            }
        }
        self.chk.advance(t);
        let done = !io.input_has_x(self.mdone) && io.input_u64(self.mdone) & 1 != 0;
        if done {
            self.done_at.get_or_insert(self.cyc);
        }
        let end = self.done_at.is_some_and(|c| self.cyc > c + 300) || self.cyc > 600_000;
        if end && !self.reported {
            self.reported = true;
            let bad = !io.input_has_x(self.mbad) && io.input_u64(self.mbad) & 1 != 0;
            let ids = self.chk.rule_set();
            if self.cyc > 600_000 && self.done_at.is_none() {
                io.print("USB3 E2E FAIL [ssic]: watchdog (600000 cycles) without the Master finishing\n");
            } else if !ids.is_empty() || bad {
                io.print(&format!("USB3 E2E FAIL [ssic]: {} rule violations{}\n", self.chk.v.len(), if bad { ", the Master saw a wrong response" } else { "" }));
            } else {
                io.print(&format!("USB3 E2E PASS [ssic] cmds={} rsps={} link_violations=0 pipe_violations=0\n", self.cmds, self.rsps));
            }
            io.print(&format!("USB3 RULES [ssic] {}\n", ids.join(" ")));
            io.finish();
        }
    }
}
