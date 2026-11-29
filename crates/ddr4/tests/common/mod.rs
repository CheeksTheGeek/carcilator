// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal DDR4 controller at the pins, in Rust: drives `PinsIn` waveforms (CK at tCK, commands centred on CK
//! rising edges, write DQS/DQ at WL with the programmed preamble, postamble) and samples read DQ at the device's DQS
//! edges. Used by the scenario and CHK tests.
#![allow(dead_code)]

use ddr4::mr;
use ddr4::{Bits, Config, Density, Device, Options, PinsIn, PinsOut, Rule, Width};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

pub mod feat;

thread_local! {
    static STRESS: Cell<bool> = const { Cell::new(false) };
}

/// Stress the `eval` contract for harnesses created afterwards on this thread: CK_t and CK_c change in separate
/// calls, every call is repeated (idempotence is asserted), and the device's outputs are looped back onto the
/// DQ/DQS/DM_n inputs where enabled (as the resolved inout nets of the SV shell), re-evaluating until stable.
pub fn set_stress(on: bool) {
    STRESS.with(|s| s.set(on));
}

/// A controller command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Act {
        bg: u32,
        ba: u32,
        row: u32,
    },
    /// `bc4`: None = fixed BL (A12 = 1), Some(true) = BC4 OTF (A12 = 0), Some(false) = BL8 OTF (A12 = 1).
    Rd {
        bg: u32,
        ba: u32,
        col: u32,
        ap: bool,
        bc4: Option<bool>,
    },
    Wr {
        bg: u32,
        ba: u32,
        col: u32,
        ap: bool,
        bc4: Option<bool>,
    },
    Pre {
        bg: u32,
        ba: u32,
    },
    Prea,
    Ref {
        bg0: bool,
    },
    Mrs {
        mr: u32,
        op: u32,
    },
    Zqcl,
    Zqcs,
}

/// Pin changes scheduled at a time.
#[derive(Clone, Copy, Debug)]
enum Ev {
    Dqs { lane_mask: u32, state: Option<bool> },
    Dq { val: u32, unk: u32, mask: u32 },
    Dm { val: u32, unk: u32, mask: u32 },
}

/// Write-strobe knobs for CHK tests (all in ps, relative to the nominal waveform).
#[derive(Clone, Debug, Default)]
pub struct WriteOpts {
    /// Shift every DQS edge (and the DQ eye with it).
    pub shift_all: i64,
    /// Shift every DQS edge from beat `from` on by `by`.
    pub shift_from: Option<(usize, i64)>,
    /// Shift only the edge of beat `i`.
    pub shift_one: Option<(usize, i64)>,
    /// Preamble length (driven start to the beat-0 rising edge); default wpre x tCK.
    pub preamble_ps: Option<i64>,
    /// Time from the last falling edge to the release of DQS; default tCK/2.
    pub postamble_ps: Option<i64>,
    /// No DQS at all.
    pub no_dqs: bool,
    /// DQ of beat `i` changes exactly at its DQS edge.
    pub dq_at_edge: Option<usize>,
    /// DM_n per beat (lane bits); None = all high.
    pub dm_n: Option<Vec<u32>>,
    /// Make beat `i`'s DQ X.
    pub x_beat: Option<usize>,
    /// Per DQ bit: every transition of the bit comes this many ps later (negative: earlier) than the nominal eye centre.
    pub bit_skew: Vec<(usize, i64)>,
    /// The skew applies to the transitions of beats `from` and later only.
    pub bit_skew_from: usize,
    /// The same for DM_n (lane 0).
    pub dm_skew: Option<i64>,
}

pub struct Harness {
    pub dev: Device,
    pub cfg: Config,
    pub t: u64,
    pub tck: u64,
    pub pins: PinsIn,
    pub cke: bool,
    events: BTreeMap<u64, Vec<Ev>>,
    /// Read beats captured at device DQS edges: (cycle, DQ, DBI_n).
    pub reads: Vec<(u64, Bits, Bits)>,
    last_dqs_out: Option<u32>,
    stress: bool,
    last_out: PinsOut,
    pub cl: u32,
    pub cwl: u32,
    pub wr: u32,
    /// Extra command/address setup override for the next command (ps before the rising edge).
    pub setup_override: Option<u64>,
    /// Change CA back this long after the rising edge (default tCK/2: at the falling edge).
    pub hold_override: Option<u64>,
    /// Time of the next CK rising edge.
    pub next_rise: u64,
    /// (period, high time) of the next clock (CK(abs) tests).
    pub shape_override: Option<(u64, u64)>,
    /// CAL tests: CS_n is forced high on every command edge (the CS_n pulse was given `CAL` clocks earlier).
    pub cs_high: bool,
}

/// Initialization knobs for the INIT CHK tests (defaults = the §3.3.1 sequence).
#[derive(Clone, Debug, Default)]
pub struct InitKnobs {
    /// RESET_n low time from power-on (default Options::reset_power_up_ps).
    pub reset_low_ps: Option<u64>,
    /// CKE high during reset, going low this long before RESET_n de-asserts.
    pub cke_low_before_reset: Option<u64>,
    /// De-assert RESET_n 1 ps less than reset_to_cke_ps before the CKE-high edge.
    pub reset_to_cke_short: bool,
    /// Stop the clock so that only this many good periods precede the CKE-high edge.
    pub stable_periods: Option<u64>,
    /// With `stable_periods`: shorten the last period before the CKE-high edge by this many ps.
    pub stable_last_shave_ps: u64,
    /// RESET_n released exactly `reset_to_cke_ps` before the CKE-high edge (the default leaves a clock of slack).
    pub reset_to_cke_exact: bool,
    /// First MRS at CKE high + tXPR + delta.
    pub txpr_delta: i64,
    pub order: Option<[u32; 7]>,
    /// A command between the last MRS and ZQCL.
    pub before_zqcl: Option<Cmd>,
    pub stop_at_zqcl: bool,
    pub stop_after_cke: bool,
    /// Never assert RESET_n (CKE high from power-on).
    pub no_reset: bool,
}

/// Mode-register setup for initialization.
#[derive(Clone, Debug)]
pub struct MrSetup {
    pub bl: u32, // MR0 A1:A0 code: 0 BL8, 1 OTF, 2 BC4
    pub interleave: bool,
    pub al: u32, // MR1 AL code
    pub rpre2: bool,
    pub wpre2: bool,
    pub read_dbi: bool,
    pub write_dbi: bool,
    pub dm: bool,
    pub fgr: u32,
    pub sr_abort: bool,
    pub pl: u32, // MR5 code
    /// CL / CWL override (None = smallest legal).
    pub cl: Option<u32>,
    pub cwl: Option<u32>,
    pub dll_enable: bool,
    /// MR2 A12 write CRC, in the §3.3.1 order (MR2 before MR0). With `dm` the MR3 A10:A9 write command latency of Table 24 is set too.
    pub crc: bool,
    /// MR2 RTT_WR code (0 = dynamic ODT off).
    pub rtt_wr: u32,
}

impl Default for MrSetup {
    fn default() -> Self {
        MrSetup {
            bl: 1,
            interleave: false,
            al: 0,
            rpre2: false,
            wpre2: false,
            read_dbi: false,
            write_dbi: false,
            dm: false,
            fgr: 0,
            sr_abort: false,
            pl: 0,
            cl: None,
            cwl: None,
            dll_enable: true,
            crc: false,
            rtt_wr: 0,
        }
    }
}

pub fn code_for(mr_i: usize, field: &str, pred: impl Fn(&str) -> bool) -> u32 {
    let f = mr::field(mr_i, field);
    let (code, _) = f
        .encoding
        .iter()
        .find(|(_, m)| pred(m))
        .unwrap_or_else(|| panic!("MR{mr_i} {field}: no code"));
    u32::from_str_radix(code, 2).unwrap()
}

pub fn set(op: u32, mr_i: usize, field: &str, v: u32) -> u32 {
    mr::encode_field(mr::field(mr_i, field), op, v)
}

impl Harness {
    pub fn new(cfg: Config) -> Harness {
        let tck = cfg.tck_ps as u64;
        let pins = PinsIn {
            a: Bits::known(0),
            bg: Bits::known(0),
            ba: Bits::known(0),
            act_n: Bits::known(1),
            par: Bits::known(0),
            c: Bits::known(0),
            ..PinsIn::default()
        };
        Harness {
            dev: Device::new(cfg.clone()),
            cfg,
            t: 0,
            tck,
            pins,
            cke: false,
            events: BTreeMap::new(),
            reads: Vec::new(),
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
            cs_high: false,
        }
    }

    pub fn fast(width: Width, density: Density, bin: &str) -> Harness {
        let tck = Config::bin_tck_ps(bin).unwrap();
        Harness::fast_at(width, density, bin, tck)
    }

    pub fn fast_at(width: Width, density: Density, bin: &str, tck: u32) -> Harness {
        let opts = Options::fast_init(20_000, 20_000);
        Harness::new(Config::with_options(width, density, bin, tck, opts).unwrap())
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
            Ev::Dm { val, unk, mask } => {
                self.pins.dm_n = Bits::new(
                    (self.pins.dm_n.val & !mask) | (val & mask),
                    (self.pins.dm_n.unk & !mask) | (unk & mask),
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
        n.dm_n = mix(n.dm_n, o.dm_n, o.dm_oe);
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
        let out = self.dev_eval();
        if out.dqs_oe != 0 {
            let s = out.dqs_t.val;
            if self.last_dqs_out != Some(s) && out.dq_oe != 0 {
                self.reads.push((self.dev.cycle(), out.dq, out.dm_n));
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
        let bits = |ras: bool, cas: bool, we: bool| {
            (ras as u32) << 16 | (cas as u32) << 15 | (we as u32) << 14
        };
        p.cs_n = Bits::known(if c == Cmd::Des { 1 } else { 0 });
        p.act_n = Bits::known(1);
        p.bg = Bits::known(0);
        p.ba = Bits::known(0);
        p.a = Bits::known(0);
        match c {
            Cmd::Des => {}
            Cmd::Nop => p.a = Bits::known(bits(true, true, true)),
            Cmd::Act { bg, ba, row } => {
                p.act_n = Bits::known(0);
                p.bg = Bits::known(bg);
                p.ba = Bits::known(ba);
                p.a = Bits::known(row & 0x3ffff);
            }
            Cmd::Rd {
                bg,
                ba,
                col,
                ap,
                bc4,
            }
            | Cmd::Wr {
                bg,
                ba,
                col,
                ap,
                bc4,
            } => {
                let wr = matches!(c, Cmd::Wr { .. });
                p.bg = Bits::known(bg);
                p.ba = Bits::known(ba);
                let a12 = !bc4.unwrap_or(false);
                p.a = Bits::known(
                    bits(true, false, !wr) | (col & 0x3ff) | (ap as u32) << 10 | (a12 as u32) << 12,
                );
            }
            Cmd::Pre { bg, ba } => {
                p.bg = Bits::known(bg);
                p.ba = Bits::known(ba);
                p.a = Bits::known(bits(false, true, false));
            }
            Cmd::Prea => p.a = Bits::known(bits(false, true, false) | 1 << 10),
            Cmd::Ref { bg0 } => {
                p.bg = Bits::known(bg0 as u32);
                p.a = Bits::known(bits(false, false, true));
            }
            Cmd::Mrs { mr, op } => {
                p.bg = Bits::known((mr >> 2) & 1);
                p.ba = Bits::known(mr & 3);
                p.a = Bits::known(op & 0x23fff);
            }
            Cmd::Zqcl => p.a = Bits::known(bits(true, true, false) | 1 << 10),
            Cmd::Zqcs => p.a = Bits::known(bits(true, true, false)),
        }
    }

    /// Time of CK rising edge `cycle` (device cycle numbering; cycle 1 is the first rising edge at t = tCK).
    pub fn rise_time(&self, cycle: u64) -> u64 {
        self.next_rise + (cycle - (self.dev.cycle() + 1)) * self.tck
    }

    /// Stop the clock (CK_t low, CK_c high) for `ps`.
    pub fn stop_clock(&mut self, ps: u64) {
        self.next_rise += ps;
    }

    /// One clock: command pins set before the next rising edge, the rising edge, then the falling edge.
    /// Returns the device cycle at which the command was sampled.
    pub fn tick(&mut self, c: Cmd) -> u64 {
        self.tick_raw(c, |_| {})
    }

    /// Like [`Harness::tick`], with `f` modifying the encoded command/address pins (X injection etc.).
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
        if self.cs_high {
            p.cs_n = Bits::known(1);
        }
        f(&mut p);
        let cke = self.cke;
        let changed = p.cs_n != self.pins.cs_n
            || p.a != self.pins.a
            || p.act_n != self.pins.act_n
            || p.bg != self.pins.bg
            || p.ba != self.pins.ba;
        if changed || self.pins.cke.level() != Some(cke) {
            self.at((tr - setup).max(self.t), |pins| {
                pins.cs_n = p.cs_n;
                pins.act_n = p.act_n;
                pins.bg = p.bg;
                pins.ba = p.ba;
                pins.a = p.a;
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

    /// DES until the device's next sampled edge is `cycle`.
    pub fn until(&mut self, cycle: u64) {
        while self.dev.cycle() + 1 < cycle {
            self.tick(Cmd::Des);
        }
    }

    /// Issue `c` so that it is sampled at edge `cycle` (DES before).
    pub fn at_cycle(&mut self, cycle: u64, c: Cmd) -> u64 {
        self.until(cycle);
        assert_eq!(self.dev.cycle() + 1, cycle, "command at a past cycle");
        self.tick(c)
    }

    /// Power-up reset and initialization (§3.3.1): RESET_n, CKE, tXPR, MR3,6,5,4,2,1,0, ZQCL, tZQinit/tDLLK.
    pub fn init(&mut self, s: &MrSetup) {
        self.init_with(s, &InitKnobs::default());
        assert_eq!(
            self.dev.rank_state(),
            ddr4::RankState::Idle,
            "init did not complete: {:?}",
            self.dev.violations()
        );
    }

    /// Initialization with CHK knobs. Returns the cycle of the ZQCL (or of the CKE-high edge with `stop_after_cke`).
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
        // Clock from t = 0 (power applied, RESET_n low).
        self.at(0, |_| {});
        if k.no_reset {
            self.cke = true;
            self.des(3);
            return 0;
        }
        let mut release = k.reset_low_ps.unwrap_or(o.reset_power_up_ps).max(self.tck);
        let need = o.reset_to_cke_ps;
        // The CKE-high edge: the first rising edge at least `need` after the release (plus one clock).
        let mut cke_cycle = self.dev.cycle() + 1;
        while self.rise_time(cke_cycle) < release + need + self.tck {
            cke_cycle += 1;
        }
        if k.reset_to_cke_short {
            release = self.rise_time(cke_cycle) - need + 1;
        } else if k.reset_to_cke_exact {
            release = self.rise_time(cke_cycle) - need;
        }
        if let Some(d) = k.cke_low_before_reset {
            let t = self.clock_to(release - d);
            self.at(t, |p| p.cke = Bits::known(0));
            self.cke = false;
        }
        let release = self.clock_to(release);
        self.at(release, |p| p.reset_n = Bits::known(1));
        if let Some(n) = k.stable_periods {
            self.until(cke_cycle - n);
            self.stop_clock(3 * self.tck);
            if k.stable_last_shave_ps > 0 {
                self.des(n - 1);
                self.shape_override = Some((self.tck - k.stable_last_shave_ps, self.tck / 2));
                self.tick(Cmd::Des);
            } else {
                self.des(n);
            }
        } else {
            self.until(cke_cycle);
        }
        self.cke = true;
        let c0 = self.tick(Cmd::Des);
        if k.stop_after_cke {
            return c0;
        }
        let tm = self.dev.timings().clone();
        self.until((c0 as i64 + tm.t("tXPR").nck + k.txpr_delta) as u64);
        let ops = self.mr_values(s);
        let mrd = tm.t("tMRD").nck as u64;
        for (n, mr_i) in k
            .order
            .unwrap_or([3u32, 6, 5, 4, 2, 1, 0])
            .into_iter()
            .enumerate()
        {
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

    /// Clock DES until `t` can be applied between clocks; returns `t`, or the falling edge it was moved to when it
    /// falls in a CK-high phase.
    pub fn clock_to(&mut self, t: u64) -> u64 {
        while self.next_rise + self.tck / 2 < t {
            self.tick(Cmd::Des);
        }
        if self.next_rise <= t {
            self.tick(Cmd::Des);
        }
        t.max(self.t)
    }

    /// Mode-register opcodes for `s` at this configuration.
    pub fn mr_values(&mut self, s: &MrSetup) -> [u32; 7] {
        let cfg = &self.cfg;
        let tm = self.dev.timings().clone();
        let dbi_cl = s.read_dbi && cfg.options.read_dbi_cl == ddr4::ReadDbiCl::ProgrammedDbiCl;
        let cl = s.cl.unwrap_or_else(|| {
            if dbi_cl {
                ddr4::speedbin::legal_cls_dbi(cfg)[0]
            } else {
                ddr4::speedbin::legal_cls(cfg)[0]
            }
        });
        let cwl = s
            .cwl
            .unwrap_or_else(|| ddr4::speedbin::legal_cwls(cfg, s.wpre2)[0]);
        let wr_min = tm.t("tWR").nck as u32 + s.wpre2 as u32;
        let rtp_min = tm.t("tRTP").nck as u32;
        let wr_code = (0..9)
            .map(|c| {
                let m =
                    mr::meaning(mr::field(0, "WR and RTP"), set(0, 0, "WR and RTP", c)).unwrap();
                let wr: u32 = m[3..].split(',').next().unwrap().parse().unwrap();
                let rtp: u32 = m.rsplit('=').next().unwrap().parse().unwrap();
                (c, wr, rtp)
            })
            .filter(|&(_, wr, rtp)| wr >= wr_min && rtp >= rtp_min)
            .min_by_key(|x| x.1)
            .unwrap();
        self.cl = cl;
        self.cwl = cwl;
        self.wr = wr_code.1;
        let mut op = [0u32; 7];
        op[0] = set(op[0], 0, "Burst Length", s.bl);
        op[0] = set(op[0], 0, "Read Burst Type", s.interleave as u32);
        op[0] = set(
            op[0],
            0,
            "CAS Latency",
            code_for(0, "CAS Latency", |m| m == format!("CL {cl}")),
        );
        op[0] = set(op[0], 0, "WR and RTP", wr_code.0);
        op[0] = set(op[0], 0, "DLL Reset", 1);
        op[1] = set(op[1], 1, "DLL Enable", s.dll_enable as u32);
        op[1] = set(op[1], 1, "Additive Latency", s.al);
        op[2] = set(
            op[2],
            2,
            "CAS Write Latency",
            code_for(2, "CAS Write Latency", |m| {
                m.starts_with(&format!("CWL {cwl}:"))
            }),
        );
        op[2] = set(op[2], 2, "Write CRC", s.crc as u32);
        op[2] = set(op[2], 2, "RTT_WR", s.rtt_wr);
        op[3] = set(op[3], 3, "Fine Granularity", s.fgr);
        if s.crc && s.dm {
            // Table 24: the write command latency of CRC + DM by speed grade.
            let rate = tm.column.rate();
            let wcl = if rate <= 1600 {
                0
            } else if rate <= 2666 {
                1
            } else {
                2
            };
            op[3] = set(op[3], 3, "Write CMD Latency", wcl);
        }
        op[4] = set(op[4], 4, "Write Preamble", s.wpre2 as u32);
        op[4] = set(op[4], 4, "Read Preamble", s.rpre2 as u32);
        op[4] = set(op[4], 4, "Self Refresh Abort", s.sr_abort as u32);
        op[5] = set(op[5], 5, "Read DBI", s.read_dbi as u32);
        op[5] = set(op[5], 5, "Write DBI", s.write_dbi as u32);
        op[5] = set(op[5], 5, "Data Mask", s.dm as u32);
        op[5] = set(op[5], 5, "C/A Parity Latency", s.pl);
        let tccd_l = tm.t("tCCD_L").nck as u32;
        op[6] = set(
            op[6],
            6,
            "tCCD_L",
            code_for(6, "tCCD_L", |m| {
                m.starts_with(&format!("tCCD_L min {tccd_l} "))
            }),
        );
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
            // Nominal time of DQS edge i (beat i): CK rising of first + i/2, + tCK/2 for odd beats.
            let r = self.rise_time(first + i as u64 / 2) as i64;
            if i.is_multiple_of(2) { r } else { r + tck / 2 }
        };
        let mut edge: Vec<i64> = (0..n).map(half).collect();
        for (i, e) in edge.iter_mut().enumerate() {
            *e += o.shift_all;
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
            let pre = o.preamble_ps.unwrap_or(lat.wpre * tck);
            let start = edge[0] - pre;
            self.schedule(
                start as u64,
                Ev::Dqs {
                    lane_mask: lanes,
                    state: Some(true),
                },
            );
            self.schedule(
                (edge[0] - tck / 2).max(start + 1) as u64,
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
        for (i, &d) in data.iter().enumerate() {
            let at = if o.dq_at_edge == Some(i) {
                edge[i]
            } else {
                edge[i] - tck / 4
            };
            let unk = if o.x_beat == Some(i) { dqmask } else { 0 };
            let skew_on = i >= o.bit_skew_from;
            let skewed: u32 = if skew_on { o.bit_skew.iter().fold(0, |m, (b, _)| m | (1 << b)) & dqmask } else { 0 };
            self.schedule(
                at as u64,
                Ev::Dq {
                    val: d,
                    unk,
                    mask: dqmask & !skewed,
                },
            );
            for &(b, s) in o.bit_skew.iter().filter(|_| skew_on) {
                if (dqmask >> b) & 1 == 1 {
                    self.schedule(
                        (at + s) as u64,
                        Ev::Dq {
                            val: d,
                            unk,
                            mask: 1 << b,
                        },
                    );
                }
            }
            let dm = o.dm_n.as_ref().map_or(dmmask, |v| v[i]);
            self.schedule(
                (at + o.dm_skew.unwrap_or(0)) as u64,
                Ev::Dm {
                    val: dm,
                    unk: 0,
                    mask: dmmask,
                },
            );
        }
        let end = edge[n - 1] + tck / 4;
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

    /// Read beats captured since the last call.
    pub fn take_reads(&mut self) -> Vec<(u64, Bits, Bits)> {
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
