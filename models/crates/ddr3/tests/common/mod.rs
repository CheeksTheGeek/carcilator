// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal DDR3 controller at the pins, in Rust: drives `PinsIn` waveforms (CK at tCK, commands centred on CK rising edges, write DQS/DQ at WL
//! with the one-clock preamble and the postamble) and samples read DQ at the device's DQS edges. Used by the scenario and CHK tests.
#![allow(dead_code)]

use ddr3::mr;
use ddr3::{Bits, Config, Density, Device, Options, PinsIn, PinsOut, Rule, Width};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static STRESS: Cell<bool> = const { Cell::new(false) };
}

/// Stress the `eval` contract for harnesses created afterwards on this thread: CK and CK# change in separate calls, every call is repeated
/// (idempotence is asserted) and the device outputs are looped back onto DQ/DQS (the resolved inout nets of the SV shell).
pub fn set_stress(on: bool) {
    STRESS.with(|s| s.set(on));
}

/// A controller command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Act {
        ba: u32,
        row: u32,
    },
    /// `bc4`: None = fixed BL (A12 = 1), Some(true) = BC4 OTF (A12 = 0), Some(false) = BL8 OTF (A12 = 1).
    Rd {
        ba: u32,
        col: u32,
        ap: bool,
        bc4: Option<bool>,
    },
    Wr {
        ba: u32,
        col: u32,
        ap: bool,
        bc4: Option<bool>,
    },
    Pre {
        ba: u32,
    },
    Prea,
    Ref,
    Mrs {
        mr: u32,
        op: u32,
    },
    Zqcl,
    Zqcs,
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    Dqs { lane_mask: u32, state: Option<bool> },
    Dq { val: u32, unk: u32, mask: u32 },
    Dm { val: u32, unk: u32, mask: u32 },
    Reset(bool),
}

/// Write-strobe knobs for CHK tests (ps, relative to the nominal waveform).
#[derive(Clone, Debug, Default)]
pub struct WriteOpts {
    pub shift_all: i64,
    pub shift_from: Option<(usize, i64)>,
    pub shift_one: Option<(usize, i64)>,
    /// Extra shift of every odd (falling) edge.
    pub shift_odd: i64,
    /// Preamble length (driven start to the beat-0 rising edge); default tCK.
    pub preamble_ps: Option<i64>,
    /// Time from the last falling edge to the release of DQS; default tCK/2.
    pub postamble_ps: Option<i64>,
    pub no_dqs: bool,
    /// DQ of beat `i` changes exactly at its DQS edge.
    pub dq_at_edge: Option<usize>,
    /// DM per beat (lane bits, 1 = masked); None = all low.
    pub dm: Option<Vec<u32>>,
    pub x_beat: Option<usize>,
    /// DQ of every beat changes this long before its DQS edge (default tCK/4).
    pub dq_lead_ps: Option<i64>,
    /// DQ stays valid this long after the last DQS edge (default tCK/4).
    pub dq_hold_ps: Option<i64>,
    /// Override the DQ lead of one beat.
    pub lead_beat: Option<(usize, i64)>,
}

pub struct Harness {
    pub dev: Device,
    pub cfg: Config,
    pub t: u64,
    pub tck: u64,
    pub pins: PinsIn,
    pub cke: bool,
    pub odt: bool,
    events: BTreeMap<u64, Vec<Ev>>,
    pub reads: Vec<(u64, Bits)>,
    /// (time, rtt_dq[0], rtt_dqs[0]) at every change of the published termination.
    pub rtt_log: Vec<(u64, u16, u16)>,
    last_dqs_out: Option<u32>,
    stress: bool,
    last_out: PinsOut,
    pub cl: u32,
    pub cwl: u32,
    pub wr: u32,
    pub setup_override: Option<u64>,
    pub hold_override: Option<u64>,
    pub next_rise: u64,
    pub shape_override: Option<(u64, u64)>,
}

#[derive(Clone, Debug, Default)]
pub struct InitKnobs {
    pub reset_low_ps: Option<u64>,
    pub cke_low_before_reset: Option<u64>,
    pub reset_to_cke_short: bool,
    pub stable_periods: Option<u64>,
    pub stable_last_shave_ps: u64,
    pub reset_to_cke_exact: bool,
    /// The clock starts this many ps later than the n periods before the CKE-high edge need: the stable time is shorter by it.
    pub stable_shave_ps: u64,
    pub txpr_delta: i64,
    pub order: Option<[u32; 4]>,
    pub before_zqcl: Option<Cmd>,
    pub stop_at_zqcl: bool,
    pub stop_after_cke: bool,
    pub no_reset: bool,
    /// A NOP (CS# low, RAS# / CAS# / WE# high) instead of DES at the edge where CKE is first registered high (both are allowed, JESD79-3F 3.3.1 step 3).
    pub nop_at_cke: bool,
}

#[derive(Clone, Debug)]
pub struct MrSetup {
    /// MR0 A1:A0: 0 BL8, 1 OTF, 2 BC4.
    pub bl: u32,
    pub interleave: bool,
    /// MR1 AL code: 0 off, 1 CL-1, 2 CL-2.
    pub al: u32,
    pub cl: Option<u32>,
    pub cwl: Option<u32>,
    pub dll_enable: bool,
    pub rtt_nom: u32,
    pub rtt_wr: u32,
    pub ppd_fast: bool,
    pub tdqs: bool,
    pub srt: bool,
    pub asr: bool,
    pub pasr: u32,
}

impl Default for MrSetup {
    fn default() -> Self {
        MrSetup {
            bl: 1,
            interleave: false,
            al: 0,
            cl: None,
            cwl: None,
            dll_enable: true,
            rtt_nom: 0,
            rtt_wr: 0,
            ppd_fast: true,
            tdqs: false,
            srt: false,
            asr: false,
            pasr: 0,
        }
    }
}

pub fn fast_options() -> Options {
    Options {
        reset_power_up_ps: 20_000,
        reset_pulse_ps: 20_000,
        reset_to_cke_ps: 20_000,
        ..Options::default()
    }
}

impl Harness {
    pub fn new(cfg: Config) -> Harness {
        let tck = cfg.tck_ps as u64;
        let pins = PinsIn {
            a: Bits::known(0),
            ba: Bits::known(0),
            ras_n: Bits::known(1),
            cas_n: Bits::known(1),
            we_n: Bits::known(1),
            ..PinsIn::default()
        };
        Harness {
            dev: Device::new(cfg.clone()),
            cfg,
            t: 0,
            tck,
            pins,
            cke: false,
            odt: false,
            events: BTreeMap::new(),
            reads: Vec::new(),
            rtt_log: Vec::new(),
            last_dqs_out: None,
            stress: STRESS.with(|s| s.get()),
            last_out: PinsOut::default(),
            cl: 0,
            cwl: 0,
            wr: 0,
            setup_override: None,
            hold_override: None,
            next_rise: tck,
            shape_override: None,
        }
    }

    pub fn fast(width: Width, density: Density, bin: &str) -> Harness {
        let tck = Config::bin_tck_ps(bin).unwrap();
        Harness::fast_at(width, density, bin, tck)
    }

    pub fn fast_at(width: Width, density: Density, bin: &str, tck: u32) -> Harness {
        Harness::new(
            Config::new(width, density, bin, tck)
                .unwrap()
                .with_options(fast_options()),
        )
    }

    fn apply(&mut self, e: Ev) {
        match e {
            Ev::Dqs { lane_mask, state } => {
                for l in 0..2 {
                    if lane_mask >> l & 1 == 0 {
                        continue;
                    }
                    let m = 1 << l;
                    match state {
                        None => {
                            self.pins.dqs_t.unk |= m;
                            self.pins.dqs_c.unk |= m;
                            self.pins.dqs_t.val &= !m;
                            self.pins.dqs_c.val &= !m;
                        }
                        Some(h) => {
                            self.pins.dqs_t.unk &= !m;
                            self.pins.dqs_c.unk &= !m;
                            self.pins.dqs_t.val =
                                (self.pins.dqs_t.val & !m) | if h { m } else { 0 };
                            self.pins.dqs_c.val =
                                (self.pins.dqs_c.val & !m) | if h { 0 } else { m };
                        }
                    }
                }
            }
            Ev::Dq { val, unk, mask } => {
                self.pins.dq = Bits::new(
                    (self.pins.dq.val & !mask) | (val & mask),
                    (self.pins.dq.unk & !mask) | (unk & mask),
                );
            }
            Ev::Reset(h) => self.pins.reset_n = Bits::bit(h),
            Ev::Dm { val, unk, mask } => {
                self.pins.dm = Bits::new(
                    (self.pins.dm.val & !mask) | (val & mask),
                    (self.pins.dm.unk & !mask) | (unk & mask),
                );
            }
        }
    }

    fn merge(&self, o: &PinsOut) -> PinsIn {
        let mut n = self.pins;
        let mix = |c: Bits, d: Bits, oe: u32| {
            Bits::new((c.val & !oe) | (d.val & oe), (c.unk & !oe) | (d.unk & oe))
        };
        n.dq = mix(n.dq, o.dq, o.dq_oe);
        n.dqs_t = mix(n.dqs_t, o.dqs_t, o.dqs_oe);
        n.dqs_c = mix(n.dqs_c, o.dqs_c, o.dqs_oe);
        n
    }

    fn dev_eval(&mut self) -> PinsOut {
        if !self.stress {
            return self.dev.eval(self.t, &self.pins);
        }
        let mut out = self.last_out;
        for _ in 0..4 {
            let net = self.merge(&out);
            let o1 = self.dev.eval(self.t, &net);
            let o2 = self.dev.eval(self.t, &net);
            assert_eq!(o1, o2, "eval is not idempotent at t = {}", self.t);
            if o1 == out {
                break;
            }
            out = o1;
        }
        self.last_out = out;
        out
    }

    fn eval(&mut self) {
        let out: PinsOut = self.dev_eval();
        let r = (out.rtt_dq[0], out.rtt_dqs[0]);
        if self.rtt_log.last().map_or((0, 0), |x| (x.1, x.2)) != r {
            self.rtt_log.push((self.t, r.0, r.1));
        }
        if out.dqs_oe != 0 {
            let s = out.dqs_t.val;
            if self.last_dqs_out != Some(s) && out.dq_oe != 0 {
                self.reads.push((self.dev.cycle(), out.dq));
            }
            self.last_dqs_out = Some(s);
        } else {
            self.last_dqs_out = None;
        }
    }

    /// Advance to time `t`, processing scheduled pin events on the way; `f` changes pins at `t` before the eval.
    pub fn at(&mut self, t: u64, f: impl FnOnce(&mut PinsIn)) {
        while let Some((&et, _)) = self.events.first_key_value() {
            if et >= t {
                break;
            }
            let evs = self.events.remove(&et).unwrap();
            self.t = et;
            for e in evs {
                self.apply(e);
            }
            self.eval();
        }
        self.t = t;
        if let Some(evs) = self.events.remove(&t) {
            for e in evs {
                self.apply(e);
            }
        }
        f(&mut self.pins);
        self.eval();
    }

    fn schedule(&mut self, t: u64, e: Ev) {
        self.events.entry(t).or_default().push(e);
    }

    fn encode(&self, c: Cmd, p: &mut PinsIn) {
        let code = |ras: bool, cas: bool, we: bool, p: &mut PinsIn| {
            p.ras_n = Bits::bit(ras);
            p.cas_n = Bits::bit(cas);
            p.we_n = Bits::bit(we);
        };
        p.cs_n = Bits::known(if c == Cmd::Des { 1 } else { 0 });
        p.ba = Bits::known(0);
        p.a = Bits::known(0);
        code(true, true, true, p);
        match c {
            Cmd::Des | Cmd::Nop => {}
            Cmd::Act { ba, row } => {
                code(false, true, true, p);
                p.ba = Bits::known(ba);
                p.a = Bits::known(row & 0xffff);
            }
            Cmd::Rd { ba, col, ap, bc4 } | Cmd::Wr { ba, col, ap, bc4 } => {
                let wr = matches!(c, Cmd::Wr { .. });
                code(true, false, !wr, p);
                p.ba = Bits::known(ba);
                let a12 = !bc4.unwrap_or(false);
                p.a = Bits::known(
                    (col & 0x3ff)
                        | ((col >> 10) & 1) << 11
                        | ((col >> 11) & 1) << 13
                        | (ap as u32) << 10
                        | (a12 as u32) << 12,
                );
            }
            Cmd::Pre { ba } => {
                code(false, true, false, p);
                p.ba = Bits::known(ba);
            }
            Cmd::Prea => {
                code(false, true, false, p);
                p.a = Bits::known(1 << 10);
            }
            Cmd::Ref => code(false, false, true, p),
            Cmd::Mrs { mr, op } => {
                code(false, false, false, p);
                p.ba = Bits::known(mr & 7);
                p.a = Bits::known(op & 0xffff);
            }
            Cmd::Zqcl => {
                code(true, true, false, p);
                p.a = Bits::known(1 << 10);
            }
            Cmd::Zqcs => code(true, true, false, p),
        }
    }

    pub fn rise_time(&self, cycle: u64) -> u64 {
        (self.next_rise as i64 + (cycle as i64 - (self.dev.cycle() as i64 + 1)) * self.tck as i64)
            as u64
    }

    pub fn stop_clock(&mut self, ps: u64) {
        self.next_rise += ps;
    }

    pub fn tick(&mut self, c: Cmd) -> u64 {
        self.tick_raw(c, |_| {})
    }

    pub fn tick_raw(&mut self, c: Cmd, f: impl FnOnce(&mut PinsIn)) -> u64 {
        let cyc = self.dev.cycle() + 1;
        let tr = self.rise_time(cyc);
        let setup = self
            .setup_override
            .take()
            .unwrap_or(self.tck - self.tck / 2);
        let hold = self.hold_override.take();
        let mut p = self.pins;
        self.encode(c, &mut p);
        p.odt = Bits::bit(self.odt);
        f(&mut p);
        let cke = self.cke;
        let changed = p.cs_n != self.pins.cs_n
            || p.a != self.pins.a
            || p.ras_n != self.pins.ras_n
            || p.cas_n != self.pins.cas_n
            || p.we_n != self.pins.we_n
            || p.ba != self.pins.ba
            || p.odt != self.pins.odt;
        if changed || self.pins.cke.level() != Some(cke) {
            self.at((tr - setup).max(self.t), |pins| {
                pins.cs_n = p.cs_n;
                pins.ras_n = p.ras_n;
                pins.cas_n = p.cas_n;
                pins.we_n = p.we_n;
                pins.ba = p.ba;
                pins.a = p.a;
                pins.odt = p.odt;
                pins.cke = Bits::bit(cke);
            });
        }
        if self.stress {
            self.at(tr, |pins| pins.ck_t = Bits::known(1));
        }
        self.at(tr, |pins| {
            pins.ck_t = Bits::known(1);
            pins.ck_c = Bits::known(0);
        });
        if let Some(h) = hold {
            self.at(tr + h, |pins| pins.cs_n = Bits::known(1));
        }
        let (period, high) = self
            .shape_override
            .take()
            .unwrap_or((self.tck, self.tck / 2));
        if self.stress {
            self.at(tr + high, |pins| pins.ck_c = Bits::known(1));
        }
        self.at(tr + high, |pins| {
            pins.ck_t = Bits::known(0);
            pins.ck_c = Bits::known(1);
        });
        self.next_rise = tr + period;
        cyc
    }

    pub fn des(&mut self, n: u64) {
        for _ in 0..n {
            self.tick(Cmd::Des);
        }
    }

    pub fn until(&mut self, cycle: u64) {
        while self.dev.cycle() + 1 < cycle {
            self.tick(Cmd::Des);
        }
    }

    pub fn at_cycle(&mut self, cycle: u64, c: Cmd) -> u64 {
        self.until(cycle);
        assert_eq!(self.dev.cycle() + 1, cycle, "command at a past cycle");
        self.tick(c)
    }

    /// Power-up reset and initialization (§3.3.1).
    pub fn init(&mut self, s: &MrSetup) {
        self.init_with(s, &InitKnobs::default());
        assert_eq!(
            self.dev.rank_state(),
            ddr3::RankState::Idle,
            "init did not complete: {:?}",
            self.dev.violations()
        );
    }

    pub fn init_with(&mut self, s: &MrSetup, k: &InitKnobs) -> u64 {
        let o = self.cfg.options.clone();
        if k.cke_low_before_reset.is_some() {
            self.pins.cke = Bits::known(1);
            self.cke = true;
        }
        if k.no_reset {
            self.pins.reset_n = Bits::known(1);
            self.pins.cke = Bits::known(1);
        }
        self.at(0, |_| {});
        if k.no_reset {
            self.cke = true;
            self.des(3);
            return 0;
        }
        // RESET# and CKE edges are placed at exact times, with the clock idle; the clock starts `ncl` periods before the CKE-high edge.
        let release = k.reset_low_ps.unwrap_or(o.reset_power_up_ps).max(1);
        if let Some(d) = k.cke_low_before_reset {
            self.at(release - d, |p| p.cke = Bits::known(0));
            self.cke = false;
        }
        self.at(release, |p| p.reset_n = Bits::known(1));
        let need = o.reset_to_cke_ps;
        let tck = self.tck;
        let ncl = k.stable_periods.unwrap_or_else(|| 12.min(need / tck - 1));
        let edge = if k.reset_to_cke_short {
            release + need - 1
        } else if k.reset_to_cke_exact {
            release + need
        } else {
            release + need + tck
        };
        // the first clock edge is `stable_shave_ps` late, the first period that much shorter: the stable time is shorter by it
        self.next_rise = edge - ncl * tck + k.stable_shave_ps;
        for i in 0..ncl {
            if i == 0 && k.stable_shave_ps > 0 {
                self.shape_override = Some((tck - k.stable_shave_ps, tck / 2));
            }
            self.tick(Cmd::Des);
        }
        self.cke = true;
        let c0 = self.tick(if k.nop_at_cke { Cmd::Nop } else { Cmd::Des });
        if k.stop_after_cke {
            return c0;
        }
        let tm = self.dev.timings().clone();
        self.until((c0 as i64 + tm.t("tXPR").nck + k.txpr_delta) as u64);
        let ops = self.mr_values(s);
        let mrd = tm.t("tMRD").nck as u64;
        for (n, mr_i) in k.order.unwrap_or([2u32, 3, 1, 0]).into_iter().enumerate() {
            if n > 0 {
                let next = self.dev.cycle() + mrd;
                self.until(next);
            }
            self.tick(Cmd::Mrs {
                mr: mr_i,
                op: ops[mr_i as usize],
            });
        }
        let next = self.dev.cycle() + tm.t("tMOD").nck as u64;
        self.until(next);
        if let Some(c) = k.before_zqcl {
            self.tick(c);
            self.des(tm.t("tMOD").nck as u64);
        }
        let z = self.tick(Cmd::Zqcl);
        if k.stop_at_zqcl {
            return z;
        }
        self.until(z + tm.t("tZQinit").nck as u64);
        self.des(1);
        z
    }

    pub fn clock_to(&mut self, t: u64) -> u64 {
        while self.next_rise + self.tck / 2 < t {
            self.tick(Cmd::Des);
        }
        if self.next_rise <= t {
            self.tick(Cmd::Des);
        }
        t.max(self.t)
    }

    pub fn mr_values(&mut self, s: &MrSetup) -> [u32; 4] {
        let tm = self.dev.timings().clone();
        let (cl0, cwl0) = ddr3::speedbin::smallest_pair(&self.cfg).unwrap_or((6, 6));
        let cl = s.cl.unwrap_or(cl0);
        let cwl = s.cwl.unwrap_or(cwl0);
        let wr_min = tm.t("tWR").nck as u32;
        let wr = [5u32, 6, 7, 8, 10, 12, 14, 16]
            .into_iter()
            .find(|&w| w >= wr_min)
            .unwrap();
        self.cl = cl;
        self.cwl = cwl;
        self.wr = wr;
        let mut op = [0u32; 4];
        op[0] = mr::mr0(s.bl, s.interleave, cl, wr, true, s.ppd_fast);
        op[1] = mr::mr1(s.dll_enable, 0, s.rtt_nom, s.al, false, s.tdqs, false);
        op[2] = mr::mr2(s.pasr, cwl, s.asr, s.srt, s.rtt_wr);
        op[3] = mr::mr3(false, 0);
        op
    }

    pub fn lane_masks(&self) -> Vec<(u32, u32)> {
        match self.cfg.width {
            Width::X4 => vec![(0xf, 0)],
            Width::X8 => vec![(0xff, 1)],
            Width::X16 => vec![(0xff, 1), (0xff00, 2)],
        }
    }

    /// Issue a WR now and schedule its DQS/DQ waveform. `data` = one word per beat (4 for BC4, 8 for BL8).
    pub fn write(&mut self, c: Cmd, data: &[u32], o: &WriteOpts) -> u64 {
        let cyc = self.dev.cycle() + 1;
        let lat = *self.dev.latency();
        let wl = lat.wl() as u64;
        let first = cyc + wl;
        let n = data.len();
        let tck = self.tck as i64;
        let half = |i: usize| -> i64 {
            let r = self.rise_time(first + i as u64 / 2) as i64;
            if i.is_multiple_of(2) { r } else { r + tck / 2 }
        };
        let mut edge: Vec<i64> = (0..n).map(half).collect();
        for (i, e) in edge.iter_mut().enumerate() {
            *e += o.shift_all;
            if i % 2 == 1 {
                *e += o.shift_odd;
            }
            if let Some((from, by)) = o.shift_from
                && i >= from
            {
                *e += by;
            }
            if let Some((k, by)) = o.shift_one
                && k == i
            {
                *e += by;
            }
        }
        let lanes: u32 = if self.cfg.width == Width::X16 { 3 } else { 1 };
        let dqmask: u32 = (1u32 << self.cfg.width.dq_bits()) - 1;
        let dmmask: u32 = (1u32 << self.cfg.width.dm_bits()) - 1;
        if !o.no_dqs {
            let pre = o.preamble_ps.unwrap_or(tck);
            let start = edge[0] - pre;
            self.schedule(
                start as u64,
                Ev::Dqs {
                    lane_mask: lanes,
                    state: Some(false),
                },
            );
            for (i, &e) in edge.iter().enumerate() {
                self.schedule(
                    e as u64,
                    Ev::Dqs {
                        lane_mask: lanes,
                        state: Some(i % 2 == 0),
                    },
                );
            }
            let post = o.postamble_ps.unwrap_or(tck - tck / 2);
            self.schedule(
                (edge[n - 1] + post) as u64,
                Ev::Dqs {
                    lane_mask: lanes,
                    state: None,
                },
            );
        }
        let lead = o.dq_lead_ps.unwrap_or(tck / 4);
        let hold = o.dq_hold_ps.unwrap_or(tck / 4);
        for (i, &d) in data.iter().enumerate() {
            let lead_i = match o.lead_beat {
                Some((b, l)) if b == i => l,
                _ => lead,
            };
            let at = if o.dq_at_edge == Some(i) {
                edge[i]
            } else {
                edge[i] - lead_i
            };
            let unk = if o.x_beat == Some(i) { dqmask } else { 0 };
            self.schedule(
                at as u64,
                Ev::Dq {
                    val: d,
                    unk,
                    mask: dqmask,
                },
            );
            let dm = o.dm.as_ref().map_or(0, |v| v[i]);
            self.schedule(
                at as u64,
                Ev::Dm {
                    val: dm,
                    unk: 0,
                    mask: dmmask,
                },
            );
        }
        let end = edge[n - 1] + hold;
        self.schedule(
            end as u64,
            Ev::Dq {
                val: 0,
                unk: dqmask,
                mask: dqmask,
            },
        );
        self.schedule(
            end as u64,
            Ev::Dm {
                val: 0,
                unk: dmmask,
                mask: dmmask,
            },
        );
        self.tick(c)
    }

    /// Schedule a RESET# level change at time `t`.
    pub fn sched_reset(&mut self, t: u64, level: bool) {
        self.schedule(t, Ev::Reset(level));
    }

    /// `write` with the command sampled at `cycle`.
    pub fn write_at(&mut self, cycle: u64, c: Cmd, data: &[u32], o: &WriteOpts) -> u64 {
        self.until(cycle);
        self.write(c, data, o)
    }

    /// Schedule a DQS level change (controller drive) at time `t` on every lane.
    pub fn sched_dqs(&mut self, t: u64, state: Option<bool>) {
        let lanes: u32 = if self.cfg.width == Width::X16 { 3 } else { 1 };
        self.schedule(
            t,
            Ev::Dqs {
                lane_mask: lanes,
                state,
            },
        );
    }

    pub fn take_reads(&mut self) -> Vec<(u64, Bits)> {
        std::mem::take(&mut self.reads)
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.dev.violations().iter().map(|v| v.rule).collect()
    }

    pub fn clear(&mut self) {
        self.dev.take_violations();
    }

    pub fn assert_clean(&self) {
        assert!(
            self.dev.violations().is_empty(),
            "unexpected violations:\n{}",
            self.fmt_viol()
        );
    }

    pub fn fmt_viol(&self) -> String {
        self.dev
            .violations()
            .iter()
            .map(|v| format!("  {v}\n"))
            .collect()
    }
}
