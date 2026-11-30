// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level test bench for the `lpddr2` device model: a clock, CA / CKE / DQS / DQ drivers with exact (ps) control of every
//! edge, a recorder of the device outputs and the standard initialization sequence (JESD209-2F 3.4.1).
#![allow(dead_code)]

use lpddr2::{Bits, Cmd, Config, Density, Device, Kind, Options, PinsIn, PinsOut, Rule, SpeedGrade, Violation, Width};
use std::collections::{BTreeMap, BTreeSet};

mod ext;
#[allow(unused_imports)]
pub use ext::*;

#[derive(Clone, Copy, Debug)]
pub enum Ev {
    Ck(bool),
    Cke(bool),
    Cs(bool),
    /// CKE / CS_n with an explicit four-state value.
    CkeB(Bits),
    CsB(Bits),
    Ca(Bits),
    Dq(Bits),
    Dm(Bits),
    /// DQS of one lane: Some(true) = DQS_t high, Some(false) = low, None = undriven.
    Dqs(usize, Option<bool>),
}

pub struct Tb {
    pub dev: Device,
    pub tck: u64,
    /// Time of cycle n's rising edge = base + n x tck.
    pub base: i64,
    /// Cycles whose clock events have been scheduled.
    pub sched: u64,
    pub pins: PinsIn,
    pub events: BTreeMap<u64, Vec<Ev>>,
    pub viols: Vec<Violation>,
    pub outs: BTreeMap<u64, PinsOut>,
    pub now: u64,
    pub kind: Kind,
    pub width: Width,
    /// A short description of the scenario (printed with a CHK failure).
    pub label: String,
    /// Extra rules this scenario inevitably reports in its negative form (besides the case's own).
    pub shadow: Vec<Rule>,
    /// Time at which Device Auto-Initialization ended in `boot` (ps).
    pub t_ready: u64,
    /// The burst length programmed by the helpers (MR1 after `boot` = 4).
    pub bl: u64,
}

pub fn cfg(kind: Kind, width: Width, density: Density, rate: u32, tck: u32) -> Config {
    Config::with_options(kind, width, density, rate, tck, SpeedGrade::Typ, Options::default()).unwrap()
}

/// The tCK(avg) minimum of a bin in ps.
/// A floor for every clock period of the bench (0 = the bin's own minimum): the exact-clock suite (`tests/exact.rs`) runs the CHK cases on
/// slower clocks at which a limit in ps sits one ps above a whole number of clocks.
pub static TCK_FLOOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn tck_of(rate: u32) -> u32 {
    tck_bin(rate).max(TCK_FLOOR.load(std::sync::atomic::Ordering::Relaxed))
}

fn tck_bin(rate: u32) -> u32 {
    match rate {
        1066 => 1875,
        933 => 2150,
        800 => 2500,
        667 => 3000,
        533 => 3750,
        466 => 4300,
        400 => 5000,
        333 => 6000,
        266 => 7500,
        200 => 10000,
        _ => panic!("bin"),
    }
}

impl Tb {
    pub fn new(c: Config) -> Tb {
        let tck = c.tck_ps as u64;
        let (kind, width) = (c.kind, c.width);
        let mut dev = Device::new(c);
        let pins = PinsIn { cke: Bits::known(0), cs_n: Bits::known(1), ca: Bits::known(0x3FF), ..PinsIn::default() };
        let mut tb = Tb { dev: Device::new(cfg(Kind::S4, Width::X16, Density::Gb1, 800, 2500)), tck, base: 5000, sched: 0, pins, events: BTreeMap::new(), viols: vec![], outs: BTreeMap::new(), now: 0, kind, width, label: String::new(), shadow: vec![], t_ready: 0, bl: 4 };
        let out = dev.eval(0, &tb.pins);
        tb.outs.insert(0, out);
        tb.dev = dev;
        tb
    }

    pub fn t_of(&self, n: u64) -> u64 {
        (self.base + (n * self.tck) as i64) as u64
    }

    /// Change the clock period from the next cycle on (the time of the last scheduled edge is kept).
    pub fn set_tck(&mut self, new: u64) {
        let c = self.sched;
        self.run_to(c);
        // the next rising edge keeps its time (the old period away); later edges are `new` apart
        let t_next = (self.t_of(c) + self.tck) as i64;
        self.tck = new;
        self.base = t_next - ((c + 1) * new) as i64;
    }

    pub fn at(&mut self, t: u64, e: Ev) {
        self.events.entry(t).or_default().push(e);
    }

    fn apply(&mut self, e: Ev) {
        let p = &mut self.pins;
        match e {
            Ev::Ck(true) => {
                p.ck_t = Bits::known(1);
                p.ck_c = Bits::known(0);
            }
            Ev::Ck(false) => {
                p.ck_t = Bits::known(0);
                p.ck_c = Bits::known(1);
            }
            Ev::Cke(b) => p.cke = Bits::bit(b),
            Ev::Cs(b) => p.cs_n = Bits::bit(b),
            Ev::CkeB(b) => p.cke = b,
            Ev::CsB(b) => p.cs_n = b,
            Ev::Ca(b) => p.ca = b,
            Ev::Dq(b) => p.dq = b,
            Ev::Dm(b) => p.dm = b,
            Ev::Dqs(l, st) => {
                let m = 1u32 << l;
                match st {
                    Some(true) => {
                        p.dqs_t = Bits::new(p.dqs_t.val | m, p.dqs_t.unk & !m);
                        p.dqs_c = Bits::new(p.dqs_c.val & !m, p.dqs_c.unk & !m);
                    }
                    Some(false) => {
                        p.dqs_t = Bits::new(p.dqs_t.val & !m, p.dqs_t.unk & !m);
                        p.dqs_c = Bits::new(p.dqs_c.val | m, p.dqs_c.unk & !m);
                    }
                    None => {
                        p.dqs_t = Bits::new(p.dqs_t.val & !m, p.dqs_t.unk | m);
                        p.dqs_c = Bits::new(p.dqs_c.val & !m, p.dqs_c.unk | m);
                    }
                }
            }
        }
    }

    /// Schedule the clock through cycle `n` (rising at base + k x tck, falling half a period later).
    pub fn clock_to(&mut self, n: u64) {
        while self.sched < n {
            self.sched += 1;
            let t = self.t_of(self.sched);
            self.at(t, Ev::Ck(true));
            self.at(t + self.tck / 2, Ev::Ck(false));
        }
    }

    /// Run every event with time <= the end of cycle `n` (falling edge of cycle n plus a quarter).
    pub fn run_to(&mut self, n: u64) {
        self.clock_to(n);
        let end = self.t_of(n) + self.tck - 1;
        self.run_until_t(end);
    }

    pub fn run_until_t(&mut self, end: u64) {
        while let Some((&t, _)) = self.events.iter().next() {
            if t > end {
                break;
            }
            let evs = self.events.remove(&t).unwrap();
            for e in evs {
                self.apply(e);
            }
            self.now = t;
            let out = self.dev.eval(t, &self.pins);
            self.outs.insert(t, out);
            let v = self.dev.take_violations();
            self.viols.extend(v);
        }
    }

    /// Skip `ps` of time with the clock stopped high-impedance quiet (CKE and CS_n as they are): used for the long power-up waits.
    pub fn jump(&mut self, ps: u64) {
        let c = self.sched;
        self.run_to(c);
        self.base += ps as i64;
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.viols.iter().map(|v| v.rule).collect()
    }

    pub fn fmt_viol(&self) -> String {
        let mut l: Vec<String> = self.viols.iter().take(6).map(|v| v.to_string().chars().take(220).collect()).collect();
        if self.viols.len() > 6 {
            l.push(format!("... and {} more", self.viols.len() - 6));
        }
        l.join("\n")
    }

    // ---- command driving
    /// Drive `cmd` at the rising edge of cycle `n`: CS_n low / CA rising word `setup_r` ps before the rising edge, the falling word
    /// `setup_f` ps before the falling edge, everything back to NOP / high `hold` ps after it.
    pub fn cmd_ps(&mut self, n: u64, cmd: Cmd, setup_r: u64, hold_r: u64, setup_f: u64, hold_f: u64) {
        let (r, f) = cmd.encode(self.kind);
        let t = self.t_of(n);
        let h = t + self.tck / 2;
        self.clock_to(n);
        self.at(t - setup_r, Ev::Cs(false));
        self.at(t - setup_r, Ev::Ca(Bits::known(r as u32)));
        self.at(h - setup_f, Ev::Ca(Bits::known(f as u32)));
        self.at(t + hold_r, Ev::Cs(true));
        // CA back to the NOP pattern after the falling-edge hold
        self.at(h + hold_f, Ev::Ca(Bits::known(0x3FF)));
    }

    /// A command with a quarter clock of setup and hold on both edges.
    pub fn cmd(&mut self, n: u64, cmd: Cmd) {
        let q = self.tck / 4;
        self.cmd_ps(n, cmd, q, q + 1, q, q);
    }

    /// CKE level change `setup` ps before the rising edge of cycle `n`.
    pub fn cke(&mut self, n: u64, level: bool) {
        let t = self.t_of(n);
        self.clock_to(n);
        self.at(t - self.tck / 4, Ev::Cke(level));
    }
    pub fn cke_ps(&mut self, n: u64, level: bool, setup: u64) {
        let t = self.t_of(n);
        self.clock_to(n);
        self.at(t - setup, Ev::Cke(level));
    }

    /// A write burst's data and strobes: the first DQS rising edge `dqss` ps after the clock edge WL cycles after cycle `n`.
    /// `beats[i]` = the data word (all lanes) of beat i, `dm[i]` the DM lane mask of beat i.
    pub fn wdata(&mut self, n: u64, wl: u64, dqss: u64, beats: &[u32], dm: &[u32]) {
        let lanes = self.width.lanes();
        let t0 = self.t_of(n + wl) + dqss;
        let half = self.tck / 2;
        let q = self.tck / 4;
        // preamble: DQS low from 0.5 tck before the first edge
        for l in 0..lanes {
            self.at(t0 - half, Ev::Dqs(l, Some(false)));
        }
        for (i, &b) in beats.iter().enumerate() {
            let ti = t0 + i as u64 * half;
            for l in 0..lanes {
                self.at(ti, Ev::Dqs(l, Some(i % 2 == 0)));
            }
            self.at(ti - q, Ev::Dq(Bits::known(b)));
            self.at(ti - q, Ev::Dm(Bits::known(dm.get(i).copied().unwrap_or(0))));
        }
        let tend = t0 + beats.len() as u64 * half;
        // the last falling crossing is beat n-1; DQ undriven a quarter after it, DQS low for the postamble then undriven
        self.at(t0 + (beats.len() as u64 - 1) * half + q, Ev::Dq(Bits::x(32)));
        self.at(t0 + (beats.len() as u64 - 1) * half + q, Ev::Dm(Bits::x(4)));
        for l in 0..lanes {
            self.at(tend + half, Ev::Dqs(l, None));
        }
    }

    /// The device output sampled at the edge `k` half clocks after the rising edge of cycle `n`.
    pub fn out_at(&self, n: u64, k: u64) -> Option<PinsOut> {
        let t = self.t_of(n) + k * (self.tck / 2);
        self.outs.get(&t).copied()
    }

    /// The read data (value, unknown) of beats 0..bl of a read at cycle `n` with latency `rl`.
    pub fn rbeats(&self, n: u64, rl: u64, bl: u64) -> Vec<(u32, u32)> {
        (0..bl)
            .map(|i| {
                let o = self.out_at(n + rl, i).unwrap_or_default();
                (o.dq.val, o.dq.unk)
            })
            .collect()
    }

    // ---- standard sequences
    /// Power-up, Reset, DAI polling, ZQ initialization and the mode register setup (3.4.1) for the device's bin. Returns the
    /// first free cycle number. Asserts no violation.
    pub fn boot(&mut self) -> u64 {
        let c = self.dev.config().clone();
        let tm = self.dev.timings().clone();
        // the boot part runs at a 20 ns clock (tCKb), then the clock changes to the configured tCK(avg) (5.16)
        let fast = self.tck;
        let slow = 20_000u64.max(fast + 2_000);
        self.set_tck(slow);
        // CKE low for 8 clocks of the boot clock (160 ns >= tINIT1), then high
        let mut n: u64 = 8;
        self.cke(n, true);
        // NOPs for tINIT3, then the Reset
        n += 2 + tm.tinit3_ps.div_ceil(slow);
        self.cmd(n, Cmd::Mrw { ma: 63, op: 0 });
        let n_reset = n;
        // tINIT4, then wait for Device Auto-Initialization (the device completes after `dai_ps`)
        let dai = c.opt.dai_ps.unwrap_or(if c.kind == Kind::Nvm { 20_000_000 } else { 5_000_000 });
        // the device is ready when Device Auto-Initialization ends (the Reset executes at its falling edge)
        self.t_ready = self.t_of(n_reset) + slow / 2 + dai;
        n += 4 + tm.tinit4_ps.div_ceil(slow).max(dai.div_ceil(slow));
        self.run_to(n);
        self.set_tck(fast);
        let mut next = self.sched + 4;
        if c.kind != Kind::S2 {
            self.cmd(next, Cmd::Mrw { ma: 10, op: 0xFF });
            next += tm.tzqinit as u64 + 2;
        }
        // RL / WL of the bin, BL4, nWR
        let (rl, wl) = (tm.rl_min, tm.wl_min);
        let code = match (rl, wl) {
            (3, 1) => 1,
            (4, 2) => 2,
            (5, 2) => 3,
            (6, 3) => 4,
            (7, 4) => 5,
            (8, 4) => 6,
            _ => panic!("rl/wl"),
        };
        self.cmd(next, Cmd::Mrw { ma: 2, op: code });
        next += tm.tmrw as u64;
        if c.kind.is_sdram() {
            let nwr = tm.twr.clamp(3, 8);
            self.cmd(next, Cmd::Mrw { ma: 1, op: (((nwr - 2) as u8) << 5) | 0x02 });
            next += tm.tmrw as u64;
        }
        self.run_to(next);
        assert!(self.viols.is_empty(), "boot sequence violations:\n{}", self.fmt_viol());
        next
    }
}
