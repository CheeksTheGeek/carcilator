// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test harness: drives a [`Device`] with an ideal clock and per-cycle commands, ps-exact pin changes, write bursts and read capture.
#![allow(dead_code)]

use ddr2::{Bits, CheckMode, Config, Density, Device, Options, PinsIn, Rule, Uninit, Width};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug)]
pub enum Cmd {
    Des,
    Nop,
    Act { ba: u32, row: u32 },
    Rd { ba: u32, col: u32, ap: bool },
    Wr { ba: u32, col: u32, ap: bool },
    Pre { ba: u32 },
    PreAll,
    Ref,
    Mrs { sel: u32, op: u32 },
    /// Raw (cs#, ras#, cas#, we#) levels with address pins X when `x_addr`.
    Raw { cs: bool, ras: bool, cas: bool, we: bool, x_addr: bool },
}

impl Cmd {
    /// (cs, ras, cas, we, ba, a)
    pub fn pins(self) -> (bool, bool, bool, bool, u32, u32) {
        match self {
            Cmd::Des => (true, true, true, true, 0, 0),
            Cmd::Nop => (false, true, true, true, 0, 0),
            Cmd::Act { ba, row } => (false, false, true, true, ba, row),
            Cmd::Rd { ba, col, ap } => (false, true, false, true, ba, (col & 0x3ff) | ((ap as u32) << 10) | (((col >> 10) & 1) << 11)),
            Cmd::Wr { ba, col, ap } => (false, true, false, false, ba, (col & 0x3ff) | ((ap as u32) << 10) | (((col >> 10) & 1) << 11)),
            Cmd::Pre { ba } => (false, false, true, false, ba, 0),
            Cmd::PreAll => (false, false, true, false, 0, 1 << 10),
            Cmd::Ref => (false, false, false, true, 0, 0),
            Cmd::Mrs { sel, op } => (false, false, false, false, sel, op),
            Cmd::Raw { cs, ras, cas, we, .. } => (cs, ras, cas, we, 0, 0),
        }
    }
}

/// The mode register contents an initialization programs.
#[derive(Clone, Copy, Debug)]
pub struct MrSetup {
    pub cl: u32,
    pub bl: u32,
    pub al: u32,
    pub wr: u32,
    pub rtt: u32,
    pub interleave: bool,
    pub pd_slow: bool,
    pub single_ended: bool,
    pub rdqs: bool,
    pub hot: bool,
}

impl Default for MrSetup {
    fn default() -> Self {
        MrSetup { cl: 4, bl: 4, al: 0, wr: 3, rtt: 0, interleave: false, pd_slow: false, single_ended: false, rdqs: false, hot: false }
    }
}

impl MrSetup {
    pub fn mr(&self, reset: bool) -> u32 {
        let bl = if self.bl == 4 { 2 } else { 3 };
        bl | ((self.interleave as u32) << 3) | (self.cl << 4) | ((reset as u32) << 8) | ((self.wr - 1) << 9) | ((self.pd_slow as u32) << 12)
    }
    pub fn emr1(&self, ocd: u32, dll_off: bool) -> u32 {
        let rtt = match self.rtt {
            75 => 1,
            150 => 2,
            50 => 3,
            _ => 0,
        };
        (dll_off as u32) | ((rtt & 1) << 2) | ((rtt >> 1) << 6) | (self.al << 3) | (ocd << 7) | ((self.single_ended as u32) << 10) | ((self.rdqs as u32) << 11)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitStop {
    None,
    BeforeOcd,
    AfterOcdDefault,
}

#[derive(Clone, Debug)]
pub struct InitKnobs {
    /// Cycles added to the CKE-high cycle (the stable-clock wait), may be negative.
    pub cke_delta: i64,
    /// Cycles added to the NOP time before the first PRECHARGE ALL.
    pub pall_delta: i64,
    pub refs: u32,
    /// Cycles added to the earliest OCD step (200 clocks after the DLL reset).
    pub ocd_delta: i64,
    pub stop: InitStop,
    pub emrs_first: bool,
    pub cke_low_at: Option<u64>,
}

impl Default for InitKnobs {
    fn default() -> Self {
        InitKnobs { cke_delta: 0, pall_delta: 0, refs: 2, ocd_delta: 0, stop: InitStop::None, emrs_first: false, cke_low_at: None }
    }
}

pub struct Harness {
    pub dev: Device,
    pub p: PinsIn,
    pub t: u64,
    pub tck: u64,
    /// Next CK rising edge index to apply (edges are applied in order up to the requested time).
    next_edge: u64,
    next_fall: bool,
    pub reads: Vec<(u64, Bits)>,
    pub dqs_log: Vec<(u64, u32, u32)>,
    pub cmd_cycle: u64,
    /// (rise edge index) -> ps shift of that rise and its falling edge; (rise edge index) -> ps shift of only the fall.
    pub shift_both: std::collections::HashMap<u64, i64>,
    pub shift_fall: std::collections::HashMap<u64, i64>,
    pub dll_reset_cycle: u64,
    /// Time at which the pins return to DES after the last command (deferred so a following command can replace it).
    pending_des: Option<u64>,
}

pub fn fast_options() -> Options {
    Options { check: CheckMode::Report, uninit: Uninit::Zero, hot: false, init_clock_ps: 20_000, init_pall_ps: 20_000 }
}

impl Harness {
    pub fn new(cfg: Config) -> Harness {
        let tck = cfg.tck_ps as u64;
        let p = PinsIn {
            cs_n: Bits::known(1),
            ras_n: Bits::known(1),
            cas_n: Bits::known(1),
            we_n: Bits::known(1),
            a: Bits::known(0),
            ba: Bits::known(0),
            odt: Bits::known(0),
            ..PinsIn::default()
        };
        let mut h = Harness { dev: Device::new(cfg), p, t: 0, tck, next_edge: 1, next_fall: false, reads: vec![], dqs_log: vec![], cmd_cycle: 0, shift_both: Default::default(), shift_fall: Default::default(), dll_reset_cycle: 0, pending_des: None };
        h.dev.eval(0, &h.p);
        h
    }

    pub fn fast(width: Width, density: Density, bin: &str, tck: u32) -> Harness {
        let cfg = Config::new(width, density, bin, tck).unwrap().with_options(fast_options());
        Harness::new(cfg)
    }

    pub fn rise_time(&self, cycle: u64) -> u64 {
        cycle * self.tck
    }

    /// Evaluate the device; the data it drives is recorded only at clock edges (its outputs change only there).
    fn eval_now(&mut self, edge: bool) {
        let o = self.dev.eval(self.t, &self.p);
        if edge && o.dq_oe != 0 {
            self.reads.push((self.t, o.dq));
        }
    }

    /// Advance to time `t` applying the clock edges on the way, then apply `f` to the pins and evaluate.
    pub fn at(&mut self, t: u64, f: impl FnOnce(&mut PinsIn)) {
        if let Some(td) = self.pending_des
            && td <= t
        {
            self.pending_des = None;
            self.at_raw(td, |p| Self::apply_cmd(p, Cmd::Des));
        }
        self.at_raw(t, f);
    }

    fn at_raw(&mut self, t: u64, f: impl FnOnce(&mut PinsIn)) {
        assert!(t >= self.t, "time went backwards: {} -> {t}", self.t);
        loop {
            let sb = self.shift_both.get(&self.next_edge).copied().unwrap_or(0);
            let sf = self.shift_fall.get(&self.next_edge).copied().unwrap_or(0);
            let et = if self.next_fall { ((self.next_edge * self.tck + self.tck / 2) as i64 + sb + sf) as u64 } else { ((self.next_edge * self.tck) as i64 + sb) as u64 };
            if et > t {
                break;
            }
            self.t = et;
            if self.next_fall {
                self.p.ck_t = Bits::known(0);
                self.p.ck_c = Bits::known(1);
                self.next_edge += 1;
            } else {
                self.p.ck_t = Bits::known(1);
                self.p.ck_c = Bits::known(0);
            }
            self.next_fall = !self.next_fall;
            self.eval_now(true);
        }
        self.t = t;
        f(&mut self.p);
        self.eval_now(false);
    }

    pub fn set_cke(&mut self, t: u64, v: bool) {
        self.at(t, |p| p.cke = Bits::known(v as u32));
    }

    pub fn set_odt(&mut self, t: u64, v: bool) {
        self.at(t, |p| p.odt = Bits::known(v as u32));
    }

    fn apply_cmd(p: &mut PinsIn, c: Cmd) {
        let (cs, r, ca, w, ba, a) = c.pins();
        p.cs_n = Bits::known(cs as u32);
        p.ras_n = Bits::known(r as u32);
        p.cas_n = Bits::known(ca as u32);
        p.we_n = Bits::known(w as u32);
        p.ba = Bits::known(ba);
        p.a = Bits::known(a);
        if let Cmd::Raw { x_addr: true, .. } = c {
            p.ba = Bits::x(3);
            p.a = Bits::x(16);
        }
    }

    /// Issue `c` so that it is sampled at CK rising edge `cycle`: the pins change `before` ps ahead of the edge and hold `hold` ps after it.
    pub fn cmd_ps(&mut self, cycle: u64, c: Cmd, before: u64, hold: u64) -> u64 {
        let e = self.rise_time(cycle);
        if self.pending_des.is_some_and(|td| td >= e - before) {
            self.pending_des = None;
        }
        self.at(e - before, |p| Self::apply_cmd(p, c));
        self.pending_des = Some(e + hold);
        self.cmd_cycle = cycle;
        cycle
    }

    /// Like [`Harness::at_cycle`] with CKE driven to `cke` at the same time (power down / self refresh entry and exit encodings).
    pub fn cmd_cke(&mut self, cycle: u64, cke: bool, c: Cmd) {
        let half = self.tck / 2;
        let e = self.rise_time(cycle);
        if self.pending_des.is_some_and(|td| td >= e - half) {
            self.pending_des = None;
        }
        self.at(e - half, |p| {
            Self::apply_cmd(p, c);
            p.cke = Bits::known(cke as u32);
        });
        self.pending_des = Some(e + half);
        self.cmd_cycle = cycle;
    }

    /// Issue `c` at CK rising edge `cycle` with half a clock of setup and hold.
    pub fn at_cycle(&mut self, cycle: u64, c: Cmd) -> u64 {
        let half = self.tck / 2;
        self.cmd_ps(cycle, c, half, half)
    }

    pub fn next_cycle(&self) -> u64 {
        (self.t + self.tck / 2) / self.tck + 1
    }

    pub fn tick(&mut self, c: Cmd) -> u64 {
        let cy = self.next_cycle();
        self.at_cycle(cy, c)
    }

    /// Run the clock until cycle `cycle` has been sampled (DES on the pins).
    pub fn until(&mut self, cycle: u64) {
        let e = self.rise_time(cycle) + self.tck / 2;
        self.at(e, |_| {});
    }

    pub fn des(&mut self, n: u64) {
        let c = self.cmd_cycle.max(self.t / self.tck) + n;
        self.until(c);
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.dev.violations().iter().map(|v| v.rule).collect()
    }

    pub fn clear(&mut self) {
        self.dev.take_violations();
    }

    pub fn fmt_viol(&self) -> String {
        self.dev.violations().iter().map(|v| format!("{v}")).collect::<Vec<_>>().join("\n")
    }

    pub fn assert_clean(&self) {
        assert!(self.dev.violations().is_empty(), "unexpected violations:\n{}", self.fmt_viol());
    }

    pub fn nck(&self, name: &str) -> u64 {
        self.dev.timings().t(name).nck as u64
    }

    // ------------------------------------------------------------------ initialization (JESD79-2F 3.3.1)

    /// The full §3.3.1 sequence at the minimum spacings; returns the cycle of the last command. The device is ready for normal operation after it.
    pub fn init(&mut self, s: &MrSetup) -> u64 {
        self.init_with(s, &InitKnobs::default())
    }

    pub fn init_with(&mut self, s: &MrSetup, k: &InitKnobs) -> u64 {
        let cfg = self.dev.config().clone();
        let tck = self.tck;
        let stable = cfg.options.init_clock_ps;
        // CKE rises once the clock has been stable for init_clock_ps (at a clock edge, with NOP)
        let mut c = ((stable / tck) as i64 + 3 + k.cke_delta) as u64;
        self.at(self.rise_time(c) - tck / 2, |p| {
            Self::apply_cmd(p, Cmd::Nop);
            p.cke = Bits::known(1);
        });
        self.at(self.rise_time(c) + tck / 2, |p| Self::apply_cmd(p, Cmd::Des));
        let pall_cycles = ((cfg.options.init_pall_ps.div_ceil(tck) + 1) as i64 + k.pall_delta) as u64;
        c += pall_cycles;
        if k.cke_low_at.is_some() {
            self.set_cke(self.rise_time(c) - tck / 2, false);
            return c;
        }
        if k.emrs_first {
            self.at_cycle(c, Cmd::Mrs { sel: 2, op: 0 });
            return c;
        }
        self.at_cycle(c, Cmd::PreAll);
        let trpa = self.dev.timings().nrpa() as u64;
        let tmrd = self.nck("tMRD");
        c += trpa.max(2);
        self.at_cycle(c, Cmd::Mrs { sel: 2, op: 0 });
        c += tmrd;
        self.at_cycle(c, Cmd::Mrs { sel: 3, op: 0 });
        c += tmrd;
        self.at_cycle(c, Cmd::Mrs { sel: 1, op: s.emr1(0, false) });
        c += tmrd;
        self.at_cycle(c, Cmd::Mrs { sel: 0, op: s.mr(true) });
        let dll_reset = c;
        self.dll_reset_cycle = c;
        c += tmrd;
        self.at_cycle(c, Cmd::PreAll);
        c += trpa;
        let nrfc = self.dev.timings().t("tRFC").nck as u64;
        for _ in 0..k.refs {
            self.at_cycle(c, Cmd::Ref);
            c += nrfc;
        }
        self.at_cycle(c, Cmd::Mrs { sel: 0, op: s.mr(false) });
        c += tmrd;
        if k.stop == InitStop::BeforeOcd {
            self.cmd_cycle = c - tmrd;
            return c - tmrd;
        }
        let ocd_at = ((dll_reset + 200) as i64 + k.ocd_delta) as u64;
        let ocd_at = if k.ocd_delta == 0 { ocd_at.max(c) } else { ocd_at };
        self.at_cycle(ocd_at, Cmd::Mrs { sel: 1, op: s.emr1(7, false) });
        c = ocd_at + tmrd;
        if k.stop == InitStop::AfterOcdDefault {
            self.cmd_cycle = ocd_at;
            return ocd_at;
        }
        self.at_cycle(c, Cmd::Mrs { sel: 1, op: s.emr1(0, false) });
        self.cmd_cycle = c;
        c
    }

    /// Initialized device ready for traffic (the DLL locked).
    pub fn ready(s: &MrSetup, width: Width, density: Density, bin: &str, tck: u32) -> Harness {
        let mut h = Harness::fast(width, density, bin, tck);
        let c = h.init(s);
        h.until(c + 210);
        h.assert_clean();
        h
    }

    // ------------------------------------------------------------------ write data

    /// DQS / DQ of a write burst for the command at `cycle`: DQS preamble from `pre` ps before the first edge, DQS edges at the clock edge + `off`,
    /// data at the center of each beat, postamble `post` ps after the last falling edge.
    pub fn write_data(&mut self, cycle: u64, data: &[u32], o: &WriteOpts) {
        let wl = self.dev.latency().wl() as u64;
        let e = self.rise_time(cycle + wl) as i64 + o.off;
        let tck = self.tck as i64;
        let lanes = self.dev.config().width.lanes();
        let dqbits = self.dev.config().width.dq_bits();
        let _ = dqbits;
        let all = if lanes == 2 { 0b11 } else { 1 };
        // preamble: DQS low `pre` before the first rising edge
        self.at((e - o.pre) as u64, |p| {
            p.dqs_t = Bits::known(0);
            p.dqs_c = Bits::known(all);
        });
        for (k, d) in data.iter().enumerate() {
            let edge = e + (k as i64) * tck / 2;
            let dq_t = (edge - o.dq_lead) as u64;
            let dm = o.dm.get(k).copied().unwrap_or(0);
            let skip = o.skip_edge == Some(k);
            if dq_t > self.t {
                let xb = o.x_beat == Some(k);
                self.at(dq_t, |p| {
                    p.dq = if xb { Bits::x(16) } else { Bits::known(*d) };
                    p.dm = Bits::known(dm);
                });
            }

            if !skip {
                let lvl = (k % 2 == 0) as u32;
                let hold_extra = if k % 2 == 0 { o.high_extra } else { 0 };
                let _ = hold_extra;
                let when = (edge + if k % 2 == 1 { o.fall_shift } else { 0 }) as u64;
                self.at(when, |p| {
                    p.dqs_t = Bits::known(if lvl == 1 { all } else { 0 });
                    p.dqs_c = Bits::known(if lvl == 1 { 0 } else { all });
                });
            }
            if let Some((gk, off)) = o.glitch
                && gk == k
            {
                let when = (edge + off) as u64;
                let flipped = *d ^ 1;
                self.at(when, |p| p.dq = Bits::known(flipped));
            }
        }
        // data hold after the last edge, then the bus goes undriven
        let last_k = data.len() as i64 - 1;
        let last_edge = e + last_k * tck / 2 + if last_k % 2 == 1 { o.fall_shift } else { 0 };
        let release = last_edge + o.post;
        let dq_end = (e + last_k * tck / 2 + o.dq_hold) as u64;
        self.at(dq_end, |p| {
            p.dq = Bits::x(16);
            p.dm = Bits::x(2);
        });
        if o.keep_low_until_extra > 0 {
            self.at(release as u64, |_| {});
        }
        self.at(release.max(dq_end as i64) as u64, |p| {
            p.dqs_t = Bits::x(2);
            p.dqs_c = Bits::x(2);
        });
    }

    /// WRITE command plus its data.
    pub fn write(&mut self, cycle: u64, ba: u32, col: u32, ap: bool, data: &[u32], o: &WriteOpts) {
        self.at_cycle(cycle, Cmd::Wr { ba, col, ap });
        self.write_data(cycle, data, o);
    }

    pub fn take_reads(&mut self) -> Vec<(u64, Bits)> {
        std::mem::take(&mut self.reads)
    }
}

#[derive(Clone, Debug)]
pub struct WriteOpts {
    /// DQS offset to the clock edge (tDQSS), ps.
    pub off: i64,
    /// DQS low before the first rising edge (tWPRE), ps.
    pub pre: i64,
    /// DQS stays low after the last falling edge (tWPST), ps.
    pub post: i64,
    /// Data changes this far before its DQS edge (tDS), ps.
    pub dq_lead: i64,
    /// Data holds this long after its last DQS edge (tDH), ps.
    pub dq_hold: i64,
    /// Shift of every DQS falling edge (tDQSH / tDQSL), ps.
    pub fall_shift: i64,
    pub high_extra: i64,
    pub keep_low_until_extra: i64,
    pub dm: Vec<u32>,
    /// Beat whose DQS edge is not generated.
    pub skip_edge: Option<usize>,
    /// (beat k, ps after its edge): bit 0 of DQ is flipped there and restored by the next beat's data (a pulse for tDIPW).
    pub glitch: Option<(usize, i64)>,
    /// Beat whose DQ is X.
    pub x_beat: Option<usize>,
}

impl WriteOpts {
    pub fn new(tck: i64) -> WriteOpts {
        WriteOpts {
            off: 0,
            pre: tck,
            post: tck / 2,
            dq_lead: tck / 4,
            dq_hold: tck / 4,
            fall_shift: 0,
            high_extra: 0,
            keep_low_until_extra: 0,
            dm: vec![],
            skip_edge: None,
            glitch: None,
            x_beat: None,
        }
    }
}
