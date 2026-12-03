// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A host-side stimulus builder for the RCD: a time-ordered script of pin events (all on quarter-cycle boundaries, so a testbench can
//! replay it from a `tck/4` wake clock) and the helpers that write control words, DRAM commands, parity errors and the init sequence.

use super::cw;
use ddr5::Bits;
use ddr5::command::{enc_mpc, enc_nop};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinEv {
    Clk(bool),
    Drst(bool),
    /// DCS_n of sub-channel `c`: bit i set = DCSi_n LOW
    Cs { c: usize, low: u8 },
    Dca { c: usize, v: Bits },
    Dpar { c: usize, v: Bits },
    DerrIn(bool),
    /// control word `rw` of sub-channel `c` written through the sideband bus
    Sb { c: usize, rw: u8, op: u8 },
}

pub struct Host {
    pub tck: i64,
    pub ddr: bool,
    /// time of the next rising edge
    pub next_rise: i64,
    pub cyc: i64,
    pub script: Vec<(i64, PinEv)>,
    /// the clock as segments (first rising edge, number of cycles): the Carcilator testbench generates the clock itself
    pub segs: Vec<(i64, i64)>,
    /// cycle of the last control-word access per channel (for the legal-spacing helpers)
    clk_on: bool,
    cs_cur: [u8; 2],
}

fn even_par(v: u8) -> u8 {
    (v & 0x7f).count_ones() as u8 & 1
}

impl Host {
    pub fn new(tck: i64) -> Host {
        Host { tck, ddr: false, next_rise: 4 * tck, cyc: 0, script: Vec::new(), segs: Vec::new(), clk_on: false, cs_cur: [0; 2] }
    }

    pub fn push(&mut self, t: i64, e: PinEv) {
        self.script.push((t, e));
    }

    /// One DCK cycle: rising edge at `next_rise`, falling edge half a cycle later, `cs` low mask and the DCA samples of this cycle.
    /// In DDR mode both halves are given, in SDR mode only `ui[0]` is driven (the second half goes in the next cycle).
    pub fn cycle(&mut self, c: usize, cs: u8, ui: [Option<(u8, u8)>; 2]) {
        let r = self.next_rise;
        let q = self.tck / 4;
        self.push(r - q, PinEv::Cs { c, low: cs });
        self.cs_cur[c] = cs;
        // the other sub-channel's DCS_n is released if a single-cycle command left it asserted
        let o = 1 - c;
        if self.cs_cur[o] != 0 {
            self.cs_cur[o] = 0;
            self.push(r - q, PinEv::Cs { c: o, low: 0 });
        }
        if let Some((d, p)) = ui[0] {
            self.push(r - q, PinEv::Dca { c, v: Bits::known(u32::from(d)) });
            self.push(r - q, PinEv::Dpar { c, v: Bits::known(u32::from(p)) });
        }
        if let Some((d, p)) = ui[1] {
            self.push(r + q, PinEv::Dca { c, v: Bits::known(u32::from(d)) });
            self.push(r + q, PinEv::Dpar { c, v: Bits::known(u32::from(p)) });
        }
        self.clock_cycle();
    }

    fn clock_cycle(&mut self) {
        let r = self.next_rise;
        match self.segs.last_mut() {
            Some(s) if s.0 + s.1 * self.tck == r => s.1 += 1,
            _ => self.segs.push((r, 1)),
        }
        self.push(r, PinEv::Clk(true));
        self.push(r + self.tck / 2, PinEv::Clk(false));
        self.next_rise += self.tck;
        self.cyc += 1;
    }

    /// One clock cycle with no pin changes.
    pub fn clock_only(&mut self) {
        self.clock_cycle();
    }

    pub fn idle(&mut self, n: i64) {
        for _ in 0..n {
            self.cycle(0, 0, [None, None]);
        }
    }

    /// An unknown (X) DCA / DPAR / DCS sample in this cycle.
    pub fn cycle_x(&mut self, c: usize, cs: u8) {
        let r = self.next_rise;
        let q = self.tck / 4;
        self.push(r - q, PinEv::Cs { c, low: cs });
        self.push(r - q, PinEv::Dca { c, v: Bits::x(7) });
        self.push(r + q, PinEv::Dca { c, v: Bits::x(7) });
        self.clock_cycle();
    }

    /// A 14-bit frame on channel `c` with parity per UI (`bad` bit0 corrupts the first UI's parity, bit1 the second's).
    pub fn frame(&mut self, c: usize, cs: u8, f: u16, bad: u8) {
        let (d0, d1) = ((f & 0x7f) as u8, ((f >> 7) & 0x7f) as u8);
        let (p0, p1) = (even_par(d0) ^ (bad & 1), even_par(d1) ^ ((bad >> 1) & 1));
        if self.ddr {
            self.cycle(c, cs, [Some((d0, p0)), Some((d1, p1))]);
        } else {
            self.cycle(c, cs, [Some((d0, p0)), None]);
            self.cycle(c, 0, [Some((d1, p1)), None]);
        }
    }

    /// Frames with the CS low only on the first (a command), parity errors per frame via `bad`.
    pub fn command(&mut self, c: usize, cs: u8, frames: &[u16], bad: &[u8]) {
        for (i, &f) in frames.iter().enumerate() {
            self.frame(c, if i == 0 { cs } else { 0 }, f, bad.get(i).copied().unwrap_or(0));
        }
    }

    /// A control-word write: the MRW with CW = 1 (two frames), rank 0.
    pub fn write_cw(&mut self, c: usize, rw: u8, op: u8) {
        let (a, b) = cw::write_frames(rw, op, false);
        self.command(c, 1, &[a, b], &[]);
    }

    /// A control-word write followed by the legal spacing of its class (Table 190, this clock's speed band and host mode); `old` is the
    /// previous value (for the partially listed words).
    pub fn write_cw_sp(&mut self, c: usize, rw: u8, op: u8, old: u8) {
        let start = self.cyc;
        self.write_cw(c, rw, op);
        let t = super::generation::cw_times(super::generation::band_of(self.tck).unwrap_or(6), !self.ddr);
        let need = match cw::class(rw, op, old) {
            cw::Class::Mrd => t.tmrd,
            cw::Class::MrdL => t.tmrd_l,
            cw::Class::MrdL2 => t.tmrd_l2,
            cw::Class::Mrc => t.tmrc,
        };
        let used = self.cyc - start;
        self.idle((need - used).max(0));
    }

    /// A sideband control-word write at the next quarter cycle (no DCA traffic, no in-band spacing).
    pub fn sb_write(&mut self, c: usize, rw: u8, op: u8) {
        let t = self.next_rise - self.tck / 4;
        self.push(t, PinEv::Sb { c, rw, op });
    }

    /// A DRAM-bound MRW to mode register `ma` (CW = 0).
    pub fn dram_mrw(&mut self, c: usize, cs: u8, ma: u8, op: u8) {
        let (a, b) = cw::dram_mrw_frames(ma, op);
        self.command(c, cs, &[a, b], &[]);
    }

    pub fn nop(&mut self, c: usize, cs: u8) {
        self.frame(c, cs, enc_nop(), 0);
    }

    pub fn mpc(&mut self, c: usize, cs: u8, op: u8) {
        self.frame(c, cs, enc_mpc(op), 0);
    }

    /// Idle `n` cycles of pure clock with the channel pins idle.
    pub fn wait(&mut self, n: i64) {
        self.idle(n);
    }

    /// The time `n` ps after `next_rise` expressed as a cycle count (used to wait out a ps-valued limit).
    pub fn wait_ps(&mut self, ps: i64) {
        self.idle(ps / self.tck + 1);
    }

    /// Power-up: DRST_n low with DCS low, release, DCS high, clock running.
    pub fn reset_release(&mut self, settle_cycles: i64) {
        let t0 = 0;
        self.push(t0, PinEv::Drst(false));
        for c in 0..2 {
            self.push(t0, PinEv::Cs { c, low: 3 });
            self.push(t0, PinEv::Dca { c, v: Bits::known(0x7f) });
            self.push(t0, PinEv::Dpar { c, v: Bits::known(1) });
        }
        self.push(t0, PinEv::Clk(false));
        let rel = self.next_rise - self.tck;
        self.push(rel, PinEv::Drst(true));
        // DCS_n rise one cycle after DRST_n, within the stagger limits of Table 190
        let hi = self.next_rise + self.tck / 4;
        for c in 0..2 {
            self.push(hi, PinEv::Cs { c, low: 0 });
        }
        self.clk_on = true;
        for _ in 0..settle_cycles {
            self.clock_cycle();
        }
    }

    /// Time of the rising edge of cycle `k` (cycles count from the start of the script; `k` at or after the current one).
    pub fn rise_of(&self, k: i64) -> i64 {
        self.next_rise + (k - self.cyc) * self.tck
    }

    pub fn clk_on(&self) -> bool {
        self.clk_on
    }

    /// Sort the script by time (stable: the order of pushes within a time is kept).
    pub fn sorted(&self) -> Vec<(i64, PinEv)> {
        let mut s = self.script.clone();
        s.sort_by_key(|e| e.0);
        s
    }
}
