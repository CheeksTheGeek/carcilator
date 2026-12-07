// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal controller at the pins for the tests: clock, every command, write DQS/DQ/DM waveforms (preamble, postamble, tDQSS offset),
//! device read capture, power-up and initialization. Everything is an event on a time-ordered queue, so write data may be scheduled for any
//! time after the command edge that was just ticked.
#![allow(dead_code)]

use lpddr1::{Bits, CheckMode, Config, Density, Device, Grade, Options, PinsIn, PinsOut, Rule, Width};
use std::collections::{BTreeMap, BTreeSet};

pub type Ev = Box<dyn FnOnce(&mut PinsIn)>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Nop,
    Des,
    Act { ba: u32, row: u32 },
    Rd { ba: u32, col: u32, ap: bool },
    Wr { ba: u32, col: u32, ap: bool },
    Bst,
    Pre { ba: u32 },
    PreAll,
    Ref,
    Mrs { ba: u32, op: u32 },
}

/// Mode register image: BL code, CL, interleave.
#[derive(Clone, Copy, Debug)]
pub struct MrSetup {
    pub bl: u32,
    pub cl: u32,
    pub interleave: bool,
    pub emr: u32,
}

impl Default for MrSetup {
    fn default() -> Self {
        MrSetup { bl: 4, cl: 3, interleave: false, emr: 0 }
    }
}

impl MrSetup {
    pub fn mr_op(&self) -> u32 {
        let bl = match self.bl {
            2 => 1,
            4 => 2,
            8 => 3,
            16 => 4,
            _ => panic!("bl"),
        };
        bl | (self.interleave as u32) << 3 | self.cl << 4
    }
}

/// Write waveform options (ps relative to the nominal timeline).
#[derive(Clone, Copy, Debug)]
pub struct WrOpts {
    /// DQS rising edge of pair p vs the clock edge n+1+p (tDQSS: -0.25 tCK .. +0.25 tCK).
    pub off: i64,
    /// DQS low (driven) this long before the first rising edge.
    pub pre: u64,
    /// DQS stays low this long after the last falling edge, then is released.
    pub post: u64,
    /// DQ/DM set this long before their DQS edge.
    pub lead: u64,
    /// DQ/DM held this long after their DQS edge.
    pub hold: u64,
    /// Skip the DQS edges of pairs >= this (a controller that stops early).
    pub pairs: Option<u32>,
    /// The DQS falling edge of every pair is this much later than half a clock after the rising edge.
    pub duty: i64,
    /// Put an X on DQ bit 0 of this beat (1 ps after the data is set).
    pub x_beat: Option<usize>,
}

pub struct Harness {
    pub dev: Device,
    pub tck: u64,
    pub now: u64,
    pub pins: PinsIn,
    ev: Vec<(u64, u64, bool, Ev)>,
    seq: u64,
    pub edge0: u64,
    pub next_edge: u64,
    pub cke: bool,
    /// Data beats the device drove: (time, DQ).
    pub reads: Vec<(u64, Bits)>,
    pub last_out: PinsOut,
    pub out_log: Vec<(u64, PinsOut)>,
    pub log_out: bool,
    /// CK high time (default half a period).
    pub hi: u64,
    /// The command pins are set this long before the rising edge (default half a period).
    pub cmd_setup: u64,
    /// Clock periods that differ from `tck`: cycle k -> the time from rising edge k to rising edge k + 1 (the exact scenarios squeeze them).
    pub periods: BTreeMap<u64, u64>,
}

pub fn cfg(width: Width, density: Density, grade: &str, tck: u32, o: Options) -> Config {
    Config::with_options(width, density, grade, tck, o).unwrap()
}

pub fn fast() -> Options {
    Options { init_wait_ps: 1_000_000, check: CheckMode::Report, ..Options::default() }
}

pub fn ceil_div(a: u64, b: u64) -> u64 {
    a.div_ceil(b)
}

impl Harness {
    pub fn new(c: Config) -> Harness {
        let tck = c.tck_ps as u64;
        let dev = Device::new(c);
        let mut h = Harness {
            dev,
            tck,
            now: 0,
            pins: PinsIn::default(),
            ev: Vec::new(),
            seq: 0,
            edge0: 4 * tck,
            next_edge: 0,
            cke: true,
            reads: Vec::new(),
            last_out: PinsOut::default(),
            out_log: Vec::new(),
            log_out: false,
            hi: tck / 2,
            cmd_setup: tck / 2,
            periods: BTreeMap::new(),
        };
        // time 0: clock low, CKE low (power not yet stable); CKE goes high before the first edge
        let out = h.dev.eval(0, &h.pins);
        h.last_out = out;
        h.at(1, |p| p.cke = Bits::known(1), false);
        h
    }

    /// Standard x32 LPDDR400 at 5000 ps with the short power-up wait.
    pub fn lpddr400() -> Harness {
        Harness::new(cfg(Width::X32, Density::Mb512, "LPDDR400", 5000, fast()))
    }

    pub fn edge_time(&self, k: u64) -> u64 {
        let mut t = self.edge0 + k * self.tck;
        for (_, p) in self.periods.range(..k) {
            t = t + p - self.tck;
        }
        t
    }

    /// The period from rising edge k to rising edge k + 1.
    pub fn period(&self, k: u64) -> u64 {
        *self.periods.get(&k).unwrap_or(&self.tck)
    }

    /// Spread `dist` ps over the `n` periods starting at rising edge `a`, so that edge a + n is exactly `dist` ps after edge a. Must be called before
    /// edge a (or any later edge it changes) has been ticked. Panics when a period would leave [tCK minimum of the programmed CL, 1.1 x the configured
    /// tCK]: the squeezed clock must stay a legal clock (tCK, tCH, tCL) so that the scenario isolates its own rule.
    pub fn squeeze(&mut self, a: u64, n: u64, dist: u64) {
        let (base, rem) = (dist / n, dist % n);
        for i in 0..n {
            let p = base + (i < rem) as u64;
            assert!(p >= self.min_period() && p <= self.tck * 11 / 10, "squeezed period {p} outside [{}, {}]", self.min_period(), self.tck * 11 / 10);
            self.periods.insert(a + i, p);
        }
    }

    /// The smallest period that is a legal clock: the grade's tCK minimum for the programmed CL (CL 3 before the registers are written) and 0.9 x the configured tCK.
    pub fn min_period(&self) -> u64 {
        let tm = self.dev.timings();
        (tm.tck_min_for(self.dev.mode_registers().cl()) as u64).max((self.tck * 9).div_ceil(10))
    }

    /// The number of periods n for which `dist` ps can be spread over n legal periods (the smallest such n), if any.
    pub fn periods_for(&self, dist: u64) -> Option<u64> {
        let (lo, hi) = (self.min_period(), self.tck * 11 / 10);
        (1..=dist / lo.max(1) + 1).find(|&n| n * lo <= dist && dist <= n * hi)
    }

    pub fn at(&mut self, t: u64, f: impl FnOnce(&mut PinsIn) + 'static, clk: bool) {
        assert!(t >= self.now, "event in the past: {t} < {}", self.now);
        self.seq += 1;
        self.ev.push((t, self.seq, clk, Box::new(f)));
    }

    /// Process all queued events with time <= t.
    pub fn flush_to(&mut self, t: u64) {
        loop {
            let mut best: Option<usize> = None;
            for (i, e) in self.ev.iter().enumerate() {
                if e.0 <= t && best.is_none_or(|b| (e.0, e.1) < (self.ev[b].0, self.ev[b].1)) {
                    best = Some(i);
                }
            }
            let Some(i) = best else { break };
            let (tm, _, clk, f) = self.ev.remove(i);
            self.now = tm;
            f(&mut self.pins);
            let out = self.dev.eval(tm, &self.pins);
            self.last_out = out;
            if clk && out.dq_oe != 0 && out.dqs_oe != 0 {
                self.reads.push((tm, out.dq));
            }
            if self.log_out {
                self.out_log.push((tm, out));
            }
        }
        self.now = self.now.max(t);
    }

    fn pins_of(c: Cmd, cke: bool) -> impl FnOnce(&mut PinsIn) {
        move |p: &mut PinsIn| {
            p.cke = Bits::known(cke as u32);
            let (cs, ras, cas, we) = match c {
                Cmd::Des => (1, 1, 1, 1),
                Cmd::Nop => (0, 1, 1, 1),
                Cmd::Act { .. } => (0, 0, 1, 1),
                Cmd::Rd { .. } => (0, 1, 0, 1),
                Cmd::Wr { .. } => (0, 1, 0, 0),
                Cmd::Bst => (0, 1, 1, 0),
                Cmd::Pre { .. } | Cmd::PreAll => (0, 0, 1, 0),
                Cmd::Ref => (0, 0, 0, 1),
                Cmd::Mrs { .. } => (0, 0, 0, 0),
            };
            p.cs_n = Bits::known(cs);
            p.ras_n = Bits::known(ras);
            p.cas_n = Bits::known(cas);
            p.we_n = Bits::known(we);
            let (ba, a) = match c {
                Cmd::Act { ba, row } => (ba, row),
                Cmd::Rd { ba, col, ap } | Cmd::Wr { ba, col, ap } => (ba, (col & 0x3ff) | (ap as u32) << 10 | ((col >> 10) & 1) << 11),
                Cmd::Pre { ba } => (ba, 0),
                Cmd::PreAll => (0, 1 << 10),
                Cmd::Mrs { ba, op } => (ba, op),
                _ => (0, 0),
            };
            if matches!(c, Cmd::Des | Cmd::Nop | Cmd::Bst | Cmd::Ref) {
                p.ba = Bits::known(0);
                p.a = Bits::known(0);
            } else {
                p.ba = Bits::known(ba);
                p.a = Bits::known(a);
            }
        }
    }

    /// Issue `c` at the next rising edge (the pins are set half a clock earlier); returns its cycle. The clock falling edge is queued, so
    /// data can be scheduled for any time after the edge just processed.
    pub fn tick(&mut self, c: Cmd) -> u64 {
        let k = self.next_edge;
        self.next_edge += 1;
        let e = self.edge_time(k);
        let cke = self.cke;
        self.at(e - self.cmd_setup, Harness::pins_of(c, cke), false);
        self.at(e, |p| { p.ck = Bits::known(1); p.ck_n = Bits::known(0); }, true);
        let hi = if self.periods.contains_key(&k) { self.period(k) / 2 } else { self.hi };
        self.at(e + hi, |p| { p.ck = Bits::known(0); p.ck_n = Bits::known(1); }, true);
        self.flush_to(e);
        k
    }

    /// Skip `n` clock edges (a stopped clock: CK stays low).
    pub fn skip(&mut self, n: u64) {
        self.next_edge += n;
    }

    /// Process the pending falling edge and everything up to the next command setup.
    pub fn settle(&mut self) {
        let t = self.edge_time(self.next_edge) - self.tck / 2 - 1;
        self.flush_to(t);
    }

    /// NOP clocks until the next edge is cycle `k`.
    pub fn until(&mut self, k: u64) {
        while self.next_edge < k {
            self.tick(Cmd::Nop);
        }
    }

    /// Issue `c` at cycle `k` (NOP clocks before it).
    pub fn at_cycle(&mut self, k: u64, c: Cmd) -> u64 {
        self.until(k);
        assert_eq!(self.next_edge, k, "cycle {k} is in the past");
        self.tick(c)
    }

    pub fn nops(&mut self, n: u64) {
        for _ in 0..n {
            self.tick(Cmd::Nop);
        }
    }

    pub fn nck(&self, ps: i64) -> u64 {
        ceil_div(ps as u64, self.tck)
    }

    /// The cycle of the first edge at or after `ps` after the edge of cycle `from`.
    pub fn after(&self, from: u64, ps: i64) -> u64 {
        from + self.nck(ps)
    }

    // ------------------------------------------------------------------------------------------------ write data
    pub fn wr_opts(&self) -> WrOpts {
        WrOpts { off: 0, pre: self.tck / 2, post: self.tck / 2, lead: self.tck / 4, hold: self.tck / 4, pairs: None, duty: 0, x_beat: None }
    }

    /// Drive the data of a WRITE issued at cycle `n` (`data` = one word per beat; `dm` = per beat the lane mask of masked bytes).
    pub fn wr_data(&mut self, n: u64, data: &[u32], dm: Option<&[u32]>, o: WrOpts) {
        let tck = self.tck as i64;
        let lanes = self.dev.config().width.lanes();
        let w = self.dev.config().width.dq_bits();
        let wm = if w >= 32 { u32::MAX } else { (1u32 << w) - 1 };
        let lm = (1u32 << lanes) - 1;
        let nb = data.len();
        let npairs = o.pairs.map_or(nb / 2, |p| (p as usize).min(nb / 2));
        let rises: Vec<i64> = (0..=nb / 2).map(|p| self.edge_time(n + 1 + p as u64) as i64).collect();
        let t_rise = move |p: usize| rises[p] + o.off;
        let t_beat = move |b: usize| t_rise(b / 2) + if b % 2 == 1 { tck / 2 + o.duty } else { 0 };
        // preamble
        let t0 = t_beat(0) - o.pre as i64;
        self.at(t0 as u64, move |p| p.dqs = Bits::known(0), false);
        for b in 0..npairs * 2 {
            let tb = t_beat(b);
            let d = data[b] & wm;
            let m = dm.map_or(0, |v| v[b]) & lm;
            let ts = (tb - o.lead as i64) as u64;
            self.at(ts, move |p| {
                p.dq = Bits::known(d);
                p.dm = Bits::known(m);
            }, false);
            if o.x_beat == Some(b) {
                self.at(ts + 1, move |p| p.dq = Bits::new(d & !1, 1), false);
            }
            let level = (b % 2 == 0) as u32;
            self.at(tb as u64, move |p| p.dqs = Bits::known(if level == 1 { lm } else { 0 }), false);
        }
        let tl = t_beat(npairs * 2 - 1);
        self.at((tl + o.hold as i64) as u64, move |p| {
            p.dq = Bits::x(32);
            p.dm = Bits::x(4);
        }, false);
        self.at((tl + o.post as i64) as u64, move |p| p.dqs = Bits::x(4), false);
    }

    /// WRITE at the next edge followed by its data on the nominal timeline.
    pub fn write(&mut self, ba: u32, col: u32, ap: bool, data: &[u32]) -> u64 {
        let n = self.tick(Cmd::Wr { ba, col, ap });
        let o = self.wr_opts();
        self.wr_data(n, data, None, o);
        n
    }

    // ------------------------------------------------------------------------------------------------ reads
    /// Data beats the device drove since the last call.
    pub fn take_reads(&mut self) -> Vec<Bits> {
        std::mem::take(&mut self.reads).into_iter().map(|r| r.1).collect()
    }

    // ------------------------------------------------------------------------------------------------ violations
    pub fn rules(&self) -> BTreeSet<Rule> {
        self.dev.violations().iter().map(|v| v.rule).collect()
    }

    pub fn fmt_viol(&self) -> String {
        self.dev.violations().iter().map(|v| format!("  {v}\n")).collect()
    }

    pub fn assert_clean(&self) {
        assert!(self.dev.violations().is_empty(), "unexpected violations:\n{}", self.fmt_viol());
    }

    // ------------------------------------------------------------------------------------------------ initialization (§3.1)
    /// Power up (CKE high, stable clock), wait the (short) 200 us, PRECHARGE ALL, two AUTO REFRESH, MRS, EMRS. Returns the cycle after the last wait.
    pub fn init(&mut self, s: &MrSetup) -> u64 {
        let tm = self.dev.timings().clone();
        let wait = self.dev.config().options.init_wait_ps as i64;
        let n0 = self.nck(wait) + 1;
        self.until(n0);
        let a = self.tick(Cmd::PreAll);
        let b = self.after(a, tm.trp);
        let c = self.at_cycle(b, Cmd::Ref);
        let d = self.after(c, tm.trfc);
        let e = self.at_cycle(d, Cmd::Ref);
        let f = self.after(e, tm.trfc);
        let g = self.at_cycle(f, Cmd::Mrs { ba: 0, op: s.mr_op() });
        let h = g + tm.tmrd_clk as u64;
        let i = self.at_cycle(h, Cmd::Mrs { ba: 2, op: s.emr });
        let j = i + tm.tmrd_clk as u64;
        self.until(j);
        j
    }

    /// A ready device (initialized, no violations).
    pub fn ready_with(c: Config, s: &MrSetup) -> Harness {
        let mut h = Harness::new(c);
        h.init(s);
        h.assert_clean();
        h
    }

    pub fn ready(grade: &str, tck: u32, w: Width, s: &MrSetup) -> Harness {
        Harness::ready_with(cfg(w, Density::Mb512, grade, tck, fast()), s)
    }

    /// Activate bank `ba` row `row` and wait tRCD; returns the ACTIVE cycle.
    pub fn open(&mut self, ba: u32, row: u32) -> u64 {
        let a = self.tick(Cmd::Act { ba, row });
        let r = self.after(a, self.dev.timings().trcd);
        self.until(r);
        a
    }
}

pub fn grades() -> [(Grade, u32); 5] {
    [(Grade::Lpddr200, 10000), (Grade::Lpddr266, 7500), (Grade::Lpddr333, 6000), (Grade::Lpddr370, 5400), (Grade::Lpddr400, 5000)]
}
