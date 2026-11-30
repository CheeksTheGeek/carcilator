// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller helpers on top of the pin bench: command queueing, initialization, WCK2CK training, data bursts.
#![allow(dead_code)]

use super::*;

pub const RL: u32 = 25;
pub const WL: u32 = 9;
pub const WR: u32 = 32;
pub const CRCWL: u32 = 11;
pub const CRCRL: u32 = 2;

pub fn lat_ops(rl: u32, wl: u32, wr: u32) -> [(u8, u16); 3] {
    let rc = rl - 5;
    let wc = wr - 4;
    let wlc = if wl >= 8 { wl - 8 } else { wl } as u16;
    let mr0 = wlc | (((rc & 0xF) as u16) << 3) | (((wc & 0xF) as u16) << 8);
    let mr8 = ((((rc >> 4) & 1) as u16) << 8) | ((((wc >> 4) & 1) as u16) << 9);
    let mr12 = ((((rc >> 5) & 1) as u16) << 3) | ((((wc >> 5) & 1) as u16) << 5);
    [(0, mr0), (8, mr8), (12, mr12)]
}

impl Bench {
    /// Move the WCK phase by `delta` ps in steps of 8 ps, one clock each (a continuous phase change: the WCK divider keeps counting).
    pub fn ramp_woff(&mut self, delta: i64) {
        let n = delta.abs() / 8;
        for _ in 0..n {
            self.woff += 8 * delta.signum();
            self.run_cycles(1);
        }
    }

    /// Queue a command on channel `c`; returns the CK rising edge time of its cycle.
    pub fn issue(&mut self, c: usize, cmd: Cmd) -> u64 {
        let rise = self.next_slot_rise + self.q[c].len() as u64 * self.tck;
        self.q[c].push_back((Slot::Cmd(cmd), false));
        rise
    }

    pub fn issue_both(&mut self, cmd: Cmd) -> u64 {
        let a = self.issue(0, cmd);
        let b = self.issue(1, cmd);
        assert_eq!(a, b);
        a
    }

    pub fn raw(&mut self, c: usize, r: u16, f: u16) {
        self.q[c].push_back((Slot::Raw(r, f), false));
    }

    pub fn nops(&mut self, c: usize, n: u64) {
        for _ in 0..n {
            self.q[c].push_back((Slot::Nop, false));
        }
    }

    pub fn nops_both(&mut self, n: u64) {
        self.nops(0, n);
        self.nops(1, n);
    }

    /// Queue NOPs until the next command on `c` falls at the rising edge `at`.
    pub fn pad_to(&mut self, c: usize, at: u64) {
        let next = self.next_free(c);
        assert!(at >= next, "pad_to: {at} < next free slot {next}");
        self.nops(c, (at - next) / self.tck);
    }

    pub fn issue_at(&mut self, c: usize, cmd: Cmd, at: u64) -> u64 {
        self.pad_to(c, at);
        self.issue(c, cmd)
    }

    /// Rising edge time of the next free slot on `c`.
    pub fn next_free(&self, c: usize) -> u64 {
        self.next_slot_rise + self.q[c].len() as u64 * self.tck
    }

    pub fn mrs(&mut self, c: usize, mr: u8, op: u16) -> u64 {
        let r = self.issue(c, Cmd::Mrs { mr, op });
        let n = self.dev.timings().nck("tMOD") as u64;
        self.nops(c, n);
        r
    }

    pub fn mrs_both(&mut self, mr: u8, op: u16) {
        self.mrs(0, mr, op);
        self.mrs(1, mr, op);
    }

    /// Bring the device out of reset (JESD250D §3.1) with the straps of `Bench::new`; leaves CK running and the first commands allowed.
    pub fn power_up(&mut self) {
        self.run_until(5_200_000);
        self.p.reset_n = Bits::known(1);
        self.step();
        // straps stay for tATH, then are released
        self.run_until(self.t + 12_000);
        for c in 0..2 {
            self.p.ch[c].ca = Bits::x(11);
            self.p.ch[c].edc = Bits::x(2);
        }
        self.cke_hi_default = [false; 2];
        self.hold_ca = false;
        // CK after tINIT2
        self.run_until(self.t + 1_100_000);
        let rem = (self.tck - self.ui - self.t % self.tck) % self.tck;
        self.run_until(self.t + rem);
        self.ck_run = true;
        self.run_cycles(150);
    }

    /// MRS programming, two REFab and the standard latencies, all on both channels. DBI on when `dbi`.
    pub fn init_modes(&mut self, dbi: bool) {
        for (mr, op) in lat_ops(RL, WL, WR).into_iter().rev() {
            self.mrs_both(mr, op);
        }
        // MR3: bank groups on, tCCDL = 4
        self.mrs_both(3, 0b10 << 10);
        // MR4: CRCWL 11 (MR4 OP[6:4] = 100), CRCRL 2 (OP[8:7] = 10)
        self.mrs_both(4, 0xF | (0b100 << 4) | (0b10 << 7));
        // MR1: DBI disabled (OP8, OP9 = 1) unless asked
        self.mrs_both(1, if dbi { 0 } else { (1 << 8) | (1 << 9) });
        self.drain();
        for _ in 0..2 {
            self.issue_both(Cmd::Ref { bank: None, rfm: false });
            let n = self.dev.timings().nck("tRFCab") as u64 + 2;
            self.nops_both(n);
        }
        self.drain();
    }

    /// WCK2CK training: sweep the WCK phase against the EDC phase detector and settle on the early-to-late transition.
    pub fn wck2ck_train(&mut self) {
        self.wck_on = true;
        self.run_cycles(16);
        self.mrs_both(10, (1 << 8) | if self.qdr { 1 << 9 } else { 0 });
        self.drain();
        let tck = self.tck as i64;
        let step = 8i64;
        let mut prev: Option<bool> = None;
        let mut found = None;
        let mut w = 0i64;
        while w < tck + step {
            self.woff = w;
            self.run_cycles(3);
            let e = self.out.ch[0].edc.val & 1 == 1;
            let x = self.out.ch[0].edc.unk & 1 == 1;
            if !x {
                if prev == Some(true) && !e {
                    found = Some(w);
                    break;
                }
                prev = Some(e);
            }
            w += step;
        }
        self.woff = found.expect("no early/late transition found");
        self.run_cycles(4);
        self.mrs_both(10, if self.qdr { 1 << 9 } else { 0 });
        self.drain();
    }

    /// Full bring-up to the point where ACT / RD / WR may be used.
    pub fn bring_up(&mut self, dbi: bool) {
        self.power_up();
        self.init_modes(dbi);
        self.wck2ck_train();
    }

    /// Schedule write data for a burst whose command rising edge is `t_rise`: beat k on DQ at `origin + k UI`, X afterwards.
    pub fn write_data(&mut self, c: usize, t_rise: u64, wl: u32, data: &[u16; 16], dbi: &[[bool; 16]; 2]) {
        let origin = t_rise + wl as u64 * self.tck;
        for k in 0..16 {
            let b = Bits::known(data[k] as u32);
            let d = Bits::known((dbi[0][k] as u32) | ((dbi[1][k] as u32) << 1));
            self.dq_events.push((origin + k as u64 * self.ui, c, b, d));
        }
        self.dq_events.push((origin + 16 * self.ui, c, Bits::x(16), Bits::x(2)));
    }

    /// The device outputs recorded at time `t`.
    pub fn out_at(&self, t: u64) -> Option<PinsOut> {
        self.ring.iter().rev().find(|(tt, _)| *tt == t).map(|(_, o)| *o)
    }

    /// Read burst data of channel c: (dq 16 bits per beat, unknown mask, dbi_n per byte) sampled at `t_rise + RL tCK + k UI`.
    pub fn read_burst(&self, c: usize, t_rise: u64, rl: u32) -> Vec<(u16, u16, u8)> {
        let origin = t_rise + rl as u64 * self.tck + self.woff.rem_euclid(self.ui as i64) as u64;
        (0..16)
            .map(|k| {
                let o = self.out_at(origin + k * self.ui).expect("sample not in ring");
                let ch = o.ch[c];
                let dq = (ch.dq.val & ch.dq_oe) as u16;
                let unk = ((ch.dq.unk & ch.dq_oe) | (!ch.dq_oe & 0xFFFF)) as u16;
                (dq, unk, (ch.dbi_n.val & 3) as u8)
            })
            .collect()
    }

    /// EDC per beat over 16 UI starting `lat` clocks after the command: (known mask, value) bit b = EDC b.
    pub fn edc_burst(&self, c: usize, t_rise: u64, lat: u32) -> Vec<(u8, u8)> {
        let origin = t_rise + lat as u64 * self.tck + self.woff.rem_euclid(self.ui as i64) as u64;
        (0..16)
            .map(|k| {
                let o = self.out_at(origin + k * self.ui).expect("sample not in ring");
                let ch = o.ch[c];
                (((!ch.edc.unk) & ch.edc_oe & 3) as u8, (ch.edc.val & ch.edc_oe & 3) as u8)
            })
            .collect()
    }
}
