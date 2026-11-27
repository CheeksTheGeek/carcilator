// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Harness extensions for the feature modules (CRC, CA parity, MPR, write leveling, VrefDQ, PDA, ODT): a clock tick
//! that also drives PAR, ODT and records the outputs at each CK crossing, mode-register updates, DQS bursts and
//! write-leveling pulses. A child module of `common`, so it reaches the harness' private scheduling.
#![allow(dead_code)]

use super::*;
use ddr4::PinsOut;
use ddr4::features::ca_parity::compute_par;
use ddr4::features::{self, FeatureSet};
use std::cell::RefCell;

thread_local! {
    static TRACE: RefCell<Option<Vec<(u64, bool, PinsOut)>>> = const { RefCell::new(None) };
}

/// Start recording (time, CK rising?, outputs) after every CK crossing made by `tick_ex`.
pub fn trace_on() {
    TRACE.with(|t| *t.borrow_mut() = Some(Vec::new()));
}

pub fn trace_take() -> Vec<(u64, bool, PinsOut)> {
    TRACE.with(|t| t.borrow_mut().take().unwrap_or_default())
}

/// How PAR is driven.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParMode {
    /// Correct even parity when the device has parity enabled, 0 otherwise.
    Auto,
    /// Wrong parity (the inverse of Auto).
    Bad,
    /// A fixed level.
    Level(bool),
    /// PAR driven X.
    X,
}

/// Extra pin control for one clock.
#[derive(Clone, Copy, Debug)]
pub struct Ex {
    pub par: ParMode,
    /// New ODT level from this clock on (applied with the command setup).
    pub odt: Option<Bits>,
}

impl Default for Ex {
    fn default() -> Self {
        Ex {
            par: ParMode::Auto,
            odt: None,
        }
    }
}

impl Ex {
    pub fn odt(level: bool) -> Ex {
        Ex {
            odt: Some(Bits::known(level as u32)),
            ..Ex::default()
        }
    }
    pub fn bad_par() -> Ex {
        Ex {
            par: ParMode::Bad,
            ..Ex::default()
        }
    }
}

impl Harness {
    /// A fast-initializing harness with the feature set of this crate registered.
    pub fn with_features(width: Width, density: Density, bin: &str) -> Harness {
        let tck = Config::bin_tck_ps(bin).unwrap();
        Harness::with_features_at(width, density, bin, tck)
    }

    pub fn with_features_at(width: Width, density: Density, bin: &str, tck: u32) -> Harness {
        let mut h = Harness::fast_at(width, density, bin, tck);
        features::add_all(&mut h.dev);
        h
    }

    /// The feature set (for state accessors).
    pub fn fs(&self) -> &FeatureSet {
        self.dev.feature::<FeatureSet>().expect("feature set")
    }

    pub fn fs_mut(&mut self) -> &mut FeatureSet {
        self.dev.feature_mut::<FeatureSet>().expect("feature set")
    }

    /// Rewrite mode register `mr` with `f(current opcode)` and wait tMOD (>= tMRD) after it.
    pub fn mrs_set(&mut self, mr: u32, f: impl FnOnce(u32) -> u32) -> u64 {
        let op = f(self.dev.mode_registers().op[mr as usize]);
        let c = self.tick_ex(Cmd::Mrs { mr, op }, Ex::default());
        // tMOD (+ the parity latency tMOD_PAR when CA parity is, or was, on: at most PL8).
        let n = self.dev.timings().t("tMOD").nck as u64 + 8;
        self.until_x(c + n);
        c
    }

    /// ACT and wait tRCD.
    pub fn open(&mut self, bg: u32, ba: u32, row: u32) -> u64 {
        let a = self.tick_ex(Cmd::Act { bg, ba, row }, Ex::default());
        let t = self.dev.timings().core.trcd.nck as u64;
        self.until(a + t);
        a
    }

    pub fn des_x(&mut self, n: u64) {
        for _ in 0..n {
            self.tick_ex(Cmd::Des, Ex::default());
        }
    }

    /// DES (with auto parity) until the device's next sampled edge is `cycle`.
    pub fn until_x(&mut self, cycle: u64) {
        while self.dev.cycle() + 1 < cycle {
            self.tick_ex(Cmd::Des, Ex::default());
        }
    }

    /// Issue `c` so that it is sampled at edge `cycle`.
    pub fn at_cycle_x(&mut self, cycle: u64, c: Cmd, ex: Ex) -> u64 {
        self.until_x(cycle);
        assert_eq!(self.dev.cycle() + 1, cycle, "command at a past cycle");
        self.tick_ex(c, ex)
    }

    /// One clock like [`Harness::tick`], with PAR / ODT driven and the outputs traced.
    pub fn tick_ex(&mut self, c: Cmd, ex: Ex) -> u64 {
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
        let pl = self.dev.mode_registers().pl().unwrap_or(0);
        let good = pl != 0
            && compute_par(
                self.cfg.width,
                p.act_n.val & 1 == 1,
                p.a.val,
                p.bg.val,
                p.ba.val,
            );
        // compute_par is the parity bit that makes the total even.
        let par = match ex.par {
            ParMode::Auto => good,
            ParMode::Bad => !good,
            ParMode::Level(l) => l,
            ParMode::X => false,
        };
        p.par = if ex.par == ParMode::X {
            Bits::x(1)
        } else {
            Bits::known(par as u32)
        };
        if let Some(o) = ex.odt {
            p.odt = o;
        }
        let cke = self.cke;
        let changed = p.cs_n != self.pins.cs_n
            || p.a != self.pins.a
            || p.act_n != self.pins.act_n
            || p.bg != self.pins.bg
            || p.ba != self.pins.ba
            || p.par != self.pins.par
            || p.odt != self.pins.odt;
        if changed || self.pins.cke.level() != Some(cke) {
            self.at((tr - setup).max(self.t), |pins| {
                pins.cs_n = p.cs_n;
                pins.act_n = p.act_n;
                pins.bg = p.bg;
                pins.ba = p.ba;
                pins.a = p.a;
                pins.par = p.par;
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
        let o = self.dev.outputs();
        TRACE.with(|t| {
            if let Some(v) = t.borrow_mut().as_mut() {
                v.push((tr, true, o));
            }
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
        let o = self.dev.outputs();
        TRACE.with(|t| {
            if let Some(v) = t.borrow_mut().as_mut() {
                v.push((tr + high, false, o));
            }
        });
        self.next_rise = tr + period;
        cyc
    }

    /// Schedule DQS states: (time, Some(level) | None = released), on the lanes of `lane_mask` (bit 0 = DQS/DQSL).
    pub fn dqs_script(&mut self, lane_mask: u32, script: &[(u64, Option<bool>)]) {
        for &(t, s) in script {
            self.schedule(
                t,
                Ev::Dqs {
                    lane_mask,
                    state: s,
                },
            );
        }
    }

    /// Schedule a DQ value (all DQ bits of `mask`) at `t`.
    pub fn dq_at(&mut self, t: u64, val: u32, unk: u32, mask: u32) {
        self.schedule(t, Ev::Dq { val, unk, mask });
    }

    /// Schedule DM_n/DBI_n bits at `t`.
    pub fn dm_at(&mut self, t: u64, val: u32, unk: u32, mask: u32) {
        self.schedule(t, Ev::Dm { val, unk, mask });
    }

    /// The nominal write burst of `n` beats whose first DQS rising edge is at CK edge `first_cycle`: preamble, edges
    /// and release, with the DQ eye opened half a clock before the edge. Returns the edge times.
    pub fn dqs_burst(&mut self, lane_mask: u32, first_cycle: u64, n: usize, pre: u64) -> Vec<u64> {
        let tck = self.tck;
        let edge = |i: usize| {
            let r = self.rise_time(first_cycle + i as u64 / 2);
            if i.is_multiple_of(2) { r } else { r + tck / 2 }
        };
        let times: Vec<u64> = (0..n).map(edge).collect();
        let start = times[0] - pre * tck;
        let mut script = vec![(start, Some(true)), (times[0] - tck / 2, Some(false))];
        for (i, &t) in times.iter().enumerate() {
            script.push((t, Some(i % 2 == 0)));
        }
        script.push((times[n - 1] + tck - tck / 2, None));
        self.dqs_script(lane_mask, &script);
        times
    }

    /// Like [`Harness::write`], driving the correct PAR for the command when the device has CA parity enabled.
    pub fn write_x(&mut self, c: Cmd, data: &[u32], o: &WriteOpts) -> u64 {
        let cyc = self.dev.cycle() + 1;
        let tr = self.rise_time(cyc);
        let setup = self.tck - self.tck / 2;
        let mut p = self.pins;
        self.encode(c, &mut p);
        let pl = self.dev.mode_registers().pl().unwrap_or(0);
        let par = pl != 0
            && compute_par(
                self.cfg.width,
                p.act_n.val & 1 == 1,
                p.a.val,
                p.bg.val,
                p.ba.val,
            );
        self.at((tr - setup).max(self.t), |pins| {
            pins.par = Bits::known(par as u32)
        });
        self.write(c, data, o)
    }

    /// Outputs after the CK crossing at `t` from the trace.
    pub fn out_at(trace: &[(u64, bool, PinsOut)], t: u64) -> Option<PinsOut> {
        trace.iter().find(|x| x.0 == t).map(|x| x.2)
    }
}

/// A harness with the feature set, initialised, with write CRC (and DM/DBI) enabled; for CRC + DM the recovery
/// settings of §3.5 Table 24 and tWR_CRC_DM are programmed first.
pub fn crc_h(width: Width, dm: bool, dbi: bool, bin: &str) -> Harness {
    let mut h = Harness::with_features(width, Density::Gb8, bin);
    h.init(&MrSetup {
        dm,
        write_dbi: dbi,
        ..MrSetup::default()
    });
    if dm && width != Width::X4 {
        let need = h.dev.timings().t("tWR_CRC_DM").nck as u32;
        let code = (0..9)
            .find(|&c| {
                let m =
                    ddr4::mr::meaning(ddr4::mr::field(0, "WR and RTP"), set(0, 0, "WR and RTP", c))
                        .unwrap();
                let wr: u32 = m[3..].split(',').next().unwrap().parse().unwrap();
                wr >= need
            })
            .unwrap();
        h.mrs_set(0, |op| set(op, 0, "WR and RTP", code) & !(1 << 8));
        let rate = h.dev.timings().column.rate();
        let wcl = if rate <= 1600 {
            0
        } else if rate <= 2666 {
            1
        } else {
            2
        };
        h.mrs_set(3, |op| op & !(3 << 9) | wcl << 9);
    }
    h.mrs_set(2, |op| op | 1 << 12);
    h.assert_clean();
    h
}

pub fn wr(bc4: bool) -> Cmd {
    Cmd::Wr {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(bc4),
    }
}

pub fn rd(bc4: bool) -> Cmd {
    Cmd::Rd {
        bg: 0,
        ba: 0,
        col: 0,
        ap: false,
        bc4: Some(bc4),
    }
}

/// Write one frame (`dq`: data beats, `dm`: DM_n/DBI_n per beat) with CRC at (BG0, BA0, column 0); `tamper` edits the
/// 10-UI frame before it is driven.
pub fn crc_write(
    h: &mut Harness,
    bc4: bool,
    dm_used: bool,
    dq: &[u32],
    dm: &[u32],
    tamper: impl FnOnce(&mut Vec<(u32, u32)>),
) -> u64 {
    let mut f = ddr4::features::crc::write_frame(h.cfg.width, bc4, dm_used, dq, dm);
    tamper(&mut f);
    let beats: Vec<u32> = f.iter().map(|x| x.0).collect();
    let dms: Vec<u32> = f.iter().map(|x| x.1).collect();
    h.write(
        wr(bc4),
        &beats,
        &WriteOpts {
            dm_n: Some(dms),
            ..WriteOpts::default()
        },
    )
}

/// Read 8 beats back (BL8 at column 0).
pub fn read8(h: &mut Harness) -> Vec<Bits> {
    h.take_reads();
    h.tick(rd(false));
    h.des(40);
    h.take_reads().iter().map(|x| x.1).collect()
}

pub fn data8(width: Width, seed: u32) -> Vec<u32> {
    let m = (1u32 << width.dq_bits()) - 1;
    (0..8)
        .map(|i| (0x35 + 29 * i + seed * 7 + (i << 9)) & m)
        .collect()
}

/// A feature CHK case: the rule, the rules that necessarily fire with it, and a scenario builder (`bad` = one step
/// inside the limit; the returned harness has run the scenario).
pub type FCase = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

/// Run every case: the positive (at the limit) must report nothing, the negative exactly the rule (+ shadows).
pub fn run_fchk(cases: &[FCase]) {
    let mut failures = Vec::new();
    for (rule, shadow, f) in cases {
        let pos = f(false);
        if !pos.rules().is_empty() {
            failures.push(format!(
                "{} positive (at the limit) reported:\n{}",
                rule.name(),
                pos.fmt_viol()
            ));
        }
        let neg = f(true);
        let mut want: BTreeSet<Rule> = BTreeSet::from([*rule]);
        want.extend(shadow.iter().copied());
        if neg.rules() != want {
            failures.push(format!(
                "{} negative (one step inside) reported {:?}, want {:?}:\n{}",
                rule.name(),
                neg.rules(),
                want,
                neg.fmt_viol()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} feature CHK failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
