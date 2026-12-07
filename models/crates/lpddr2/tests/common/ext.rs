// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test bench extensions: a configurable write-data waveform, command shorthands, jumps to an exact time and the standard
//! "ready" device used by the CHK gate and the scenario tests.
#![allow(dead_code)]

use super::*;
use lpddr2::Timings;

/// The 32-bit data word of beat `i` of the default pattern.
pub fn pat(i: usize) -> u32 {
    0xA5C3_9E71u32.rotate_left(i as u32 * 5) ^ 0x0101_0101u32.wrapping_mul(i as u32 + 1)
}

/// All-ones mask of the data bus of `w`.
pub fn bus_mask(w: Width) -> u32 {
    if w.bits() >= 32 { u32::MAX } else { (1u32 << w.bits()) - 1 }
}

/// The waveform of one write burst (all values in ps; the clock edge E is the WL-th clock edge after the command).
#[derive(Clone, Debug)]
pub struct Wv {
    /// First DQS rising edge relative to E (tDQSS).
    pub dqss: i64,
    /// DQS low time before the first rising edge (tWPRE).
    pub pre: i64,
    /// DQS high pulse (rising edge to falling edge).
    pub hi: i64,
    /// Per beat DQ / DM setup before the strobe edge of that beat (`None`: a quarter clock).
    pub setup: Vec<Option<i64>>,
    pub beats: Vec<Bits>,
    pub dm: Vec<Bits>,
    /// DQS stays low this long after the last falling edge, then is released (`None`: stays low).
    pub post: Option<i64>,
    /// DQ / DM go unknown this long after the last strobe edge.
    pub hold_last: Option<i64>,
    /// Drive DQ / DM unknown after the last beat (false when another burst follows at once).
    pub x_end: bool,
}

impl Wv {
    pub fn std(tck: u64, beats: &[u32]) -> Wv {
        let n = beats.len();
        Wv {
            dqss: tck as i64,
            pre: (tck / 2) as i64,
            hi: (tck / 2) as i64,
            setup: vec![None; n],
            beats: beats.iter().map(|&b| Bits::known(b)).collect(),
            dm: vec![Bits::known(0); n],
            post: Some(tck as i64),
            hold_last: None,
            x_end: true,
        }
    }
    /// The default pattern of `bl` beats.
    pub fn pattern(tck: u64, bl: usize) -> Wv {
        let b: Vec<u32> = (0..bl).map(pat).collect();
        Wv::std(tck, &b)
    }
}

impl Tb {
    pub fn tm(&self) -> Timings {
        self.dev.timings().clone()
    }
    pub fn rl(&self) -> u64 {
        self.dev.timings().rl_min as u64
    }
    pub fn wl(&self) -> u64 {
        self.dev.timings().wl_min as u64
    }

    /// Schedule the write data waveform `w` of the command at cycle `n` with write latency `wl`.
    pub fn wave(&mut self, n: u64, wl: u64, w: &Wv) {
        let lanes = self.width.lanes();
        let tck = self.tck as i64;
        let e = self.t_of(n + wl) as i64;
        let t0 = e + w.dqss;
        self.clock_to(n + wl + 4);
        for l in 0..lanes {
            self.at((t0 - w.pre) as u64, Ev::Dqs(l, Some(false)));
        }
        let nb = w.beats.len();
        let mut last_edge = t0;
        let mut last_fall = t0;
        for k in 0..nb {
            let edge = if k % 2 == 0 { t0 + (k as i64 / 2) * tck } else { t0 + (k as i64 / 2) * tck + w.hi };
            for l in 0..lanes {
                self.at(edge as u64, Ev::Dqs(l, Some(k % 2 == 0)));
            }
            let s = w.setup.get(k).copied().flatten().unwrap_or(tck / 4);
            self.at((edge - s) as u64, Ev::Dq(w.beats[k]));
            self.at((edge - s) as u64, Ev::Dm(w.dm.get(k).copied().unwrap_or(Bits::known(0))));
            last_edge = edge;
            if k % 2 == 1 {
                last_fall = edge;
            }
        }
        let hl = w.hold_last.unwrap_or(tck / 4);
        if w.x_end {
            self.at((last_edge + hl) as u64, Ev::Dq(Bits::x(32)));
            self.at((last_edge + hl) as u64, Ev::Dm(Bits::x(4)));
        }
        if let Some(p) = w.post {
            for l in 0..lanes {
                self.at((last_fall + p) as u64, Ev::Dqs(l, None));
            }
        }
    }

    /// MRW at cycle `n`; returns `n + tMRW`.
    pub fn mrw(&mut self, n: u64, ma: u8, op: u8) -> u64 {
        self.cmd(n, Cmd::Mrw { ma, op });
        n + self.tm().tmrw as u64
    }
    /// The MR1 value of the bench (nWR as `boot` programs it) for burst length `bl`.
    pub fn mr1_op(&self, bl: u64, interleaved: bool, nowrap: bool) -> u8 {
        let code = match bl {
            4 => 2,
            8 => 3,
            16 => 4,
            _ => panic!("bl"),
        };
        let mut op = code | ((interleaved as u8) << 3) | ((nowrap as u8) << 4);
        if self.kind.is_sdram() {
            let nwr = self.tm().twr.clamp(3, 8);
            op |= ((nwr - 2) as u8) << 5;
        }
        op
    }
    /// Program the burst length (sequential, wrap); returns `n + tMRW`.
    pub fn set_bl(&mut self, n: u64, bl: u64) -> u64 {
        let op = self.mr1_op(bl, false, false);
        self.bl = bl;
        self.mrw(n, 1, op)
    }
    pub fn set_mr1(&mut self, n: u64, bl: u64, interleaved: bool, nowrap: bool) -> u64 {
        let op = self.mr1_op(bl, interleaved, nowrap);
        self.bl = bl;
        self.mrw(n, 1, op)
    }

    pub fn act(&mut self, n: u64, ba: u8, row: u32) {
        self.cmd(n, Cmd::Act { ba, row });
    }
    pub fn rd(&mut self, n: u64, ba: u8, col: u32, ap: bool) {
        self.cmd(n, Cmd::Rd { ba, col, ap });
    }
    /// A write command and its default data burst.
    pub fn wr(&mut self, n: u64, ba: u8, col: u32, ap: bool) {
        self.cmd(n, Cmd::Wr { ba, col, ap });
        let (wl, tck, bl) = (self.wl(), self.tck, self.bl as usize);
        self.wave(n, wl, &Wv::pattern(tck, bl));
    }
    /// A write command with `beats` data beats; `post` releases DQS after the last beat (false: another burst follows at once).
    pub fn wr_beats(&mut self, n: u64, ba: u8, col: u32, ap: bool, beats: usize, post: bool) {
        self.cmd(n, Cmd::Wr { ba, col, ap });
        let (wl, tck) = (self.wl(), self.tck);
        let mut w = Wv::pattern(tck, beats);
        if !post {
            w.post = None;
            w.x_end = false;
        }
        self.wave(n, wl, &w);
    }
    /// A write command without data.
    pub fn wr_nodata(&mut self, n: u64, ba: u8, col: u32, ap: bool) {
        self.cmd(n, Cmd::Wr { ba, col, ap });
    }
    pub fn pre(&mut self, n: u64, ba: u8) {
        self.cmd(n, Cmd::Pre { ba, all: false });
    }
    pub fn prea(&mut self, n: u64) {
        self.cmd(n, Cmd::Pre { ba: 0, all: true });
    }

    /// Stop the clock (CS_n high) so that the next rising edge (cycle `sched + 1`) falls at exactly `t` ps.
    pub fn jump_to(&mut self, t: u64) {
        let c = self.sched;
        self.run_to(c);
        let next = self.t_of(c + 1);
        assert!(t >= next, "jump_to {t} is before the next edge at {next}");
        self.base += (t - next) as i64;
    }
    /// Time of the rising edge of cycle `n` after a `jump_to` to it.
    pub fn at_edge(&mut self, t: u64) -> u64 {
        self.jump_to(t);
        self.sched + 1
    }

    /// One clock cycle (the next one, `sched + 1`) with a high time `hi` and a low time `lo`; later edges follow `hi + lo` after its
    /// rising edge. No command may be placed at that cycle. Returns its cycle number.
    pub fn odd_cycle(&mut self, hi: u64, lo: u64) -> u64 {
        let c = self.sched;
        self.run_to(c);
        let c1 = c + 1;
        let t1 = self.t_of(c1);
        self.sched = c1;
        self.at(t1, Ev::Ck(true));
        self.at(t1 + hi, Ev::Ck(false));
        self.base += (hi + lo) as i64 - self.tck as i64;
        c1
    }

    /// Place a rising clock edge at exactly `target` ps: whole natural cycles first, then one cycle of the period that is left
    /// (>= about one tCK, half high and half low). Returns the cycle number of the edge at `target`. No command may be placed
    /// at the stretched cycle (the one before the returned cycle).
    pub fn edge_at(&mut self, target: u64) -> u64 {
        let c = self.sched;
        self.run_to(c);
        // the last natural cycle c1 keeps a period of at least one clock to `target`
        let mut c1 = c + 1;
        while self.t_of(c1 + 1) + self.tck <= target {
            c1 += 1;
        }
        self.clock_to(c1 - 1);
        let t1 = self.t_of(c1);
        assert!(target > t1, "edge_at {target}: the previous edge is at {t1}");
        let p = target - t1;
        self.odd_cycle(p / 2, p - p / 2);
        c1 + 1
    }

    /// Run `k` clocks past cycle `n`.
    pub fn finish(&mut self, n: u64, k: u64) {
        self.run_to(n + k);
    }

    pub fn clean(&self) -> bool {
        self.viols.is_empty()
    }
}

/// A booted device (3.4.1) and the first usable cycle.
pub fn ready(kind: Kind, width: Width, density: Density, rate: u32) -> (Tb, u64) {
    ready_cfg(cfg(kind, width, density, rate, tck_of(rate)))
}

pub fn ready_cfg(c: Config) -> (Tb, u64) {
    let mut tb = Tb::new(c);
    let n = tb.boot();
    (tb, n + 2)
}

/// The standard CHK device: LPDDR2-S4, 4 Gb, x16, 8 banks, LPDDR2-800.
pub fn std_dev() -> (Tb, u64) {
    ready(Kind::S4, Width::X16, Density::Gb4, 800)
}

/// Idle time long enough for every pending window of a command at cycle `n` to have elapsed.
pub const SETTLE: u64 = 400;
