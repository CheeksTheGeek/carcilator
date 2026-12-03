// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR5 RCD (JESD82-511, deltas of 512..516 in [`super::gen`]) at its pins.
//!
//! `Rcd::eval(t_ps, &RcdIn) -> RcdOut` is called on every input change. Outputs change on DCK edges only (the launch slot: the falling
//! edge of the cycle in DDR host mode, the second-sample rising edge in SDR mode, plus the command latency adder); the propagation delay
//! `dly_ps` (tPDM) is reported with the outputs and applied by the testbench shell (`<= #(dly)`), so the model itself works on edges.
//! Both sub-channels are modelled; global control words live in channel A.
//!
//! Faults (`RcdFault`) are device defects used by the fault runs: each one breaks exactly one `O*` rule of [`super::rules`].

use super::cw::{self, Class};
use super::generation::{self as gen_, Gen};
use super::rules::RcdRule;
use crate::mutation::lim;
use crate::rule::Finding;
use ddr5::Bits;
use ddr5::command::{First, Second, decode_first};
use std::collections::VecDeque;

pub type Fnd = Finding<RcdRule>;

/// One sub-channel's host-side pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChIn {
    /// DCS1_n, DCS0_n (bit i = DCSi_n).
    pub dcs_n: Bits,
    pub dca: Bits,
    pub dpar: Bits,
}

impl ChIn {
    pub const IDLE: ChIn = ChIn { dcs_n: Bits { val: 3, unk: 0 }, dca: Bits { val: 0x7f, unk: 0 }, dpar: Bits { val: 1, unk: 0 } };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RcdIn {
    pub dck: Bits,
    pub drst_n: Bits,
    pub ch: [ChIn; 2],
    /// DERROR_IN_n (the DRAM ALERT_n net seen by the RCD).
    pub derror_in_n: Bits,
}

impl RcdIn {
    pub const RESET: RcdIn = RcdIn { dck: Bits { val: 0, unk: 0 }, drst_n: Bits { val: 0, unk: 0 }, ch: [ChIn { dcs_n: Bits { val: 0, unk: 0 }, ..ChIn::IDLE }; 2], derror_in_n: Bits { val: 1, unk: 0 } };
}

/// One sub-channel's outputs. `qca[copy]` is the 14-bit QACA / QBCA bus, `qcs[copy]` the two QCS_n lines (active LOW).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChOut {
    pub qca: [Bits; 2],
    pub qcs: [Bits; 2],
    pub qrst_n: bool,
    /// Outputs other than QRST_n / QCS_n are high-Z (reset, clock-stop self refresh).
    pub hiz: bool,
    /// Loopback feedback (QLBD for channel A, QLBS for channel B) when RW01[5] = 1.
    pub qlb: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RcdOut {
    pub ch: [ChOut; 2],
    /// ALERT_n driven LOW (otherwise released).
    pub alert_low: bool,
    /// Propagation delay (ps) the shell applies to every output: tPDM (+ the programmed output delay words, not modelled).
    pub dly_ps: i64,
    /// QCK running.
    pub qck_on: bool,
}

/// Device defects (fault runs); each breaks exactly the named `O*` rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RcdFault {
    /// O1: the DDR halves are swapped.
    SwapHalves,
    /// O2: SDR frames are held one cycle only.
    No2N,
    /// O3: QCA idles low (A copy) instead of high.
    IdleLow,
    /// O4: the B copy is not inverted.
    NoInvert,
    /// O5: QCS is blocked although forwarding is enabled.
    CsDropped,
    /// O6: QCS is asserted although the first cycle had a parity error.
    CsOnParity,
    /// O7: the second-cycle parity error does not re-assert QCS.
    No2ndCs,
    /// O8: ALERT_n comes one clock late.
    AlertLate,
    /// O9: the pulsed ALERT_n is too short.
    AlertShort,
    /// O10: the latency adder is ignored.
    NoAdder,
    /// O11: tPDM above the maximum.
    SlowPdm,
    /// O12: the control-word write is not forwarded.
    NoCwForward,
    /// O13: MRW to MR63 is forwarded unchanged.
    NoMr63,
    /// O14: QRST_n released together with DRST_n.
    QrstEarly,
    /// O15: pass-through ignores the rank select.
    PassRank,
    /// O16: DCS training output inverted.
    DcsTrainInv,
    /// O17: DCA training ignores DPAR.
    DcaTrainNoPar,
    /// O18: QCS training pattern stuck low.
    QcsTrainStuck,
    /// O19: QCS is released during clock-stop self refresh.
    SrQcsHigh,
    /// O20: the error log is not written.
    NoLog,
    /// O21: commands are not blocked after a parity error.
    NoBlock,
}

impl RcdFault {
    pub const ALL: [(RcdFault, &'static str, RcdRule); 21] = [
        (RcdFault::SwapHalves, "swap_halves", RcdRule::O1),
        (RcdFault::No2N, "no_2n", RcdRule::O2),
        (RcdFault::IdleLow, "idle_low", RcdRule::O3),
        (RcdFault::NoInvert, "no_invert", RcdRule::O4),
        (RcdFault::CsDropped, "cs_dropped", RcdRule::O5),
        (RcdFault::CsOnParity, "cs_on_parity", RcdRule::O6),
        (RcdFault::No2ndCs, "no_2nd_cs", RcdRule::O7),
        (RcdFault::AlertLate, "alert_late", RcdRule::O8),
        (RcdFault::AlertShort, "alert_short", RcdRule::O9),
        (RcdFault::NoAdder, "no_adder", RcdRule::O10),
        (RcdFault::SlowPdm, "slow_pdm", RcdRule::O11),
        (RcdFault::NoCwForward, "no_cw_forward", RcdRule::O12),
        (RcdFault::NoMr63, "no_mr63", RcdRule::O13),
        (RcdFault::QrstEarly, "qrst_early", RcdRule::O14),
        (RcdFault::PassRank, "pass_rank", RcdRule::O15),
        (RcdFault::DcsTrainInv, "dcs_train_inv", RcdRule::O16),
        (RcdFault::DcaTrainNoPar, "dca_train_no_par", RcdRule::O17),
        (RcdFault::QcsTrainStuck, "qcs_train_stuck", RcdRule::O18),
        (RcdFault::SrQcsHigh, "sr_qcs_high", RcdRule::O19),
        (RcdFault::NoLog, "no_log", RcdRule::O20),
        (RcdFault::NoBlock, "no_block", RcdRule::O21),
    ];
    pub fn by_name(n: &str) -> Option<RcdFault> {
        RcdFault::ALL.iter().find(|f| f.1 == n).map(|f| f.0)
    }
    pub fn rule(self) -> RcdRule {
        RcdFault::ALL.iter().find(|f| f.0 == self).unwrap().2
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RcdCfg {
    pub rev: Gen,
    /// Host DCK period (ps); the data rate is 2e6 / tck.
    pub tck_ps: i64,
    pub fault: Option<RcdFault>,
    /// Propagation delay override (ps) reported with the outputs: tPDM at-limit tests.
    pub dly_ps: Option<i64>,
}

impl RcdCfg {
    pub fn new(rev: Gen, tck_ps: i64) -> RcdCfg {
        RcdCfg { rev, tck_ps, fault: None, dly_ps: None }
    }
    pub fn rate(&self) -> i64 {
        2_000_000 / self.tck_ps
    }
}

#[derive(Clone, Copy, Debug)]
struct Cap {
    ui0: Bits,
    p0: Bits,
    cs0: u8,
    cyc: i64,
}

/// The first frame of a two-cycle command, waiting for its second frame.
#[derive(Clone, Copy, Debug)]
struct Pend {
    cs: u8,
    kind: First,
    start: i64,
    perr: bool,
}

#[derive(Clone, Copy, Debug)]
enum Ev {
    /// frame on QCA from `slot` for `hold` slots
    Frame { slot: i64, bits: Bits, hold: i64 },
    /// QCS (bit i set = QCSi_n low) in `slot`
    Cs { slot: i64, mask: u8 },
}

#[derive(Default)]
struct Chan {
    cw: Vec<u8>,
    pages: std::collections::BTreeMap<(u8, u8), u8>,
    cap: Option<Cap>,
    /// the next frame is the second frame of a two-cycle command (first frame's CS mask, forwarded or not, command kind)
    second: Option<Pend>,
    ev: VecDeque<Ev>,
    cur_frame: Option<Bits>,
    cur_cs: u8,
    err_state: bool,
    par_status: bool,
    multi_err: bool,
    log_next: bool,
    log_cs: u8,
    qrst_n: bool,
    qcs_released: bool,
    last_cw: Option<(i64, Class)>,
    alert_at: Option<i64>,
    alert_low_until: Option<i64>,
    alert_static: bool,
    alert_low: bool,
    // training
    dcs_samples: Vec<bool>,
    dcs_fb: bool,
    dca_fb: bool,
    qcs_tm_toggle: bool,
    // power / self refresh
    pde_cyc: [Option<i64>; 2],
    cs_low_run: [Option<i64>; 2],
    sre_pending_t: Option<i64>,
    sr_stop: bool,
    stab_until_ps: i64,
    sr_exit_armed: bool,
    /// time the DCS_n pin of each rank went low (the pin transition, not the registering edge)
    cs_fall_t: [Option<i64>; 2],
    /// the last complete DCS_n low pulse of each rank as pin times (fall, rise)
    pin_pulse: [Option<(i64, i64)>; 2],
    /// cycle of the last completed frame: the second frame's samples start after it
    second_after: i64,
}

impl Chan {
    fn new() -> Chan {
        Chan { cw: vec![0; 128], ..Default::default() }
    }
}

pub struct Rcd {
    cfg: RcdCfg,
    ch: [Chan; 2],
    last_in: Option<RcdIn>,
    dck: Option<bool>,
    cyc: i64,
    last_rise_ps: Option<i64>,
    last_edge_ps: i64,
    findings: Vec<Fnd>,
    reset: bool,
    sb_alert_edges: Vec<i64>,
    dcs_rise_ps: [[Option<i64>; 2]; 2],
    dcs_rise_armed: bool,
    prev_dcs: [Bits; 2],
    out: RcdOut,
    band: usize,
}

fn parity_ok(dca: Bits, dpar: Bits) -> Option<bool> {
    if dca.unk & 0x7f != 0 || dpar.unk & 1 != 0 {
        return None;
    }
    Some(((dca.val & 0x7f).count_ones() + (dpar.val & 1)).is_multiple_of(2))
}

impl Rcd {
    pub fn new(cfg: RcdCfg) -> Rcd {
        let band = gen_::band_of(cfg.tck_ps).unwrap_or(6);
        let hi = Bits::known(0x3fff);
        let cho = ChOut { qca: [hi; 2], qcs: [Bits::known(0); 2], qrst_n: false, hiz: true, qlb: false };
        Rcd {
            cfg,
            ch: [Chan::new(), Chan::new()],
            last_in: None,
            dck: None,
            cyc: 0,
            last_rise_ps: None,
            last_edge_ps: 0,
            findings: Vec::new(),
            reset: true,
            sb_alert_edges: Vec::new(),
            dcs_rise_ps: [[None; 2]; 2],
            dcs_rise_armed: false,
            prev_dcs: [Bits::known(0); 2],
            out: RcdOut { ch: [cho; 2], alert_low: false, dly_ps: Self::tpdm_for(&cfg), qck_on: false },
            band,
        }
    }

    fn tpdm_for(cfg: &RcdCfg) -> i64 {
        let (lo, hi) = cfg.rev.tpdm_ps();
        if let Some(d) = cfg.dly_ps {
            d
        } else if cfg.fault == Some(RcdFault::SlowPdm) {
            hi + 150
        } else {
            (lo + hi) / 2
        }
    }

    pub fn cfg(&self) -> &RcdCfg {
        &self.cfg
    }
    pub fn take_findings(&mut self) -> Vec<Fnd> {
        std::mem::take(&mut self.findings)
    }
    pub fn findings(&self) -> &[Fnd] {
        &self.findings
    }

    fn v(&mut self, rule: RcdRule, t: i64, msg: impl Into<String>) {
        self.findings.push(Fnd { rule, t_ps: t, msg: msg.into() });
    }

    // ---------------------------------------------------------------- control words
    /// Current value of control word `rw` of channel `c` (global words from channel A; page window through RW5F).
    pub fn rw(&self, c: usize, rw: u8) -> u8 {
        let c = if cw::is_global(rw) { 0 } else { c };
        let ch = &self.ch[c];
        if rw >= 0x60 {
            let pg = ch.cw[cw::RW5F as usize];
            *ch.pages.get(&(pg, rw)).unwrap_or(&0)
        } else {
            ch.cw[rw as usize]
        }
    }
    fn ddr(&self) -> bool {
        self.rw(0, cw::RW00) & 1 == 1
    }
    fn adder(&self) -> i64 {
        if self.cfg.fault == Some(RcdFault::NoAdder) {
            return 0;
        }
        i64::from(self.rw(0, cw::RW11) & 7).min(4)
    }
    fn parity_on(&self, c: usize) -> bool {
        self.rw(c, cw::RW01) & 1 == 1 && !self.ch[c].err_state
    }
    fn fwd_on(&self, c: usize) -> bool {
        self.rw(c, cw::RW01) & 2 != 0
    }
    fn passthru(&self) -> bool {
        self.rw(0, cw::RW00) & 4 != 0
    }
    fn inv_on(&self) -> bool {
        self.rw(0, cw::RW00) & 0x20 == 0 && self.cfg.fault != Some(RcdFault::NoInvert)
    }

    /// A control word written through the sideband bus (JESD82-511 chapter 7): same entry point as the in-band write, no DCA spacing rules.
    pub fn sb_write(&mut self, t: i64, c: usize, rw: u8, data: u8) {
        self.write_cw(t, c, rw, data, true);
    }

    /// Write control word `rw` of channel `c`: the one entry point of both the in-band (MRW with CW = 1) and the sideband path.
    pub fn write_cw(&mut self, t: i64, c: usize, rw: u8, data: u8, sideband: bool) {
        let rw = rw & 0x7f;
        if cw::is_read_only(rw) {
            self.v(RcdRule::I6, t, format!("write of {data:#04x} to read-only RW{rw:02X}"));
            return;
        }
        if cw::is_global(rw) && c == 1 {
            self.v(RcdRule::I7, t, format!("global RW{rw:02X} written through channel B"));
            return;
        }
        if data & cw::reserved_mask(rw) != 0 {
            self.v(RcdRule::I5, t, format!("RW{rw:02X} written {data:#04x}: reserved bits {:#04x}", data & cw::reserved_mask(rw)));
        }
        let old = self.rw(c, rw);
        if !sideband {
            // the spacing rules judge host command spacing on the DCA bus
        }
        if rw == cw::RW04 {
            self.cmd(t, data);
        } else if rw == cw::RW29 {
            // clear status bits RW28[1:0] (write-1-only, self clearing)
            let c0 = &mut self.ch[0];
            c0.cw[0x28] &= !(data & 3);
        } else if rw >= 0x60 {
            let pg = self.ch[c].cw[cw::RW5F as usize];
            self.ch[c].pages.insert((pg, rw), data);
        } else {
            let g = if cw::is_global(rw) { 0 } else { c };
            self.ch[g].cw[rw as usize] = data;
        }
        // clock-timing settling (tSTAB02): RW00[1:0], RW05, RW06
        if (rw == cw::RW00 && (old ^ data) & 3 != 0) || (rw == cw::RW05 && old != data) || (rw == cw::RW06 && old != data) {
            let until = t + lim("tstab02_ps", 25_000_000);
            for ch in &mut self.ch {
                ch.stab_until_ps = until;
            }
        }
        if rw == cw::RW00 {
            self.on_rw00(t, old, data);
        }
        if rw == cw::RW01 && data & 0x01 != 0 && old & 1 == 0 {
            // checking enabled
        }
        if rw == cw::RW02 || rw == cw::RW03 {
            for ch in &mut self.ch {
                ch.dcs_samples.clear();
                ch.dcs_fb = true;
                ch.dca_fb = true;
            }
        }
    }

    fn on_rw00(&mut self, t: i64, _old: u8, data: u8) {
        if data & 4 != 0 {
            let c = self.ch[0].cw[1];
            if c & 2 == 0 || c & 1 != 0 {
                self.v(RcdRule::I15, t, format!("CA pass-through enabled with RW01 = {c:#04x}"));
            }
        }
    }

    fn cmd(&mut self, t: i64, op: u8) {
        use cw::cmd::*;
        match op {
            NOP | A_DB_RESET | A_DB_RESET_CLR | B_DB_RESET | B_DB_RESET_CLR | A_DFE_RESET | B_DFE_RESET | ALERT_TOGGLE => {
                if op == ALERT_TOGGLE {
                    // one 6..10 cycle LOW pulse on ALERT_n (8 cycles, defined here inside the 6..10 of Table 103)
                    let cyc = self.cyc;
                    self.ch[0].alert_low_until = Some(cyc + 8);
                    self.ch[0].alert_low = true;
                }
            }
            A_DRAM_RESET | B_DRAM_RESET => {
                let c = usize::from(op == B_DRAM_RESET);
                self.ch[c].qrst_n = false;
                self.ch[c].qcs_released = false;
            }
            A_DRAM_RESET_CLR | B_DRAM_RESET_CLR => {
                let c = usize::from(op == B_DRAM_RESET_CLR);
                self.ch[c].qrst_n = true;
            }
            A_CLR_PARITY | B_CLR_PARITY => {
                let c = usize::from(op == B_CLR_PARITY);
                let ch = &mut self.ch[c];
                ch.par_status = false;
                ch.multi_err = false;
                ch.err_state = false;
                if ch.alert_static {
                    ch.alert_static = false;
                    ch.alert_low = false;
                    self.sb_alert_edges.push(t);
                }
            }
            A_QCS_HIGH | B_QCS_HIGH => self.ch[usize::from(op == B_QCS_HIGH)].qcs_released = true,
            _ => {}
        }
    }

    // ---------------------------------------------------------------- the clocked path
    pub fn eval(&mut self, t: i64, p: &RcdIn) -> RcdOut {
        if self.last_in.as_ref() == Some(p) {
            return self.out;
        }
        self.last_in = Some(*p);
        // reset
        let rst = p.drst_n.level() != Some(true);
        if rst {
            if !self.reset {
                self.reset_state();
            }
            self.reset = true;
            self.drive(t, p);
            return self.out;
        }
        if self.reset {
            self.reset = false;
            self.dcs_rise_armed = true;
            self.dcs_rise_ps = [[None; 2]; 2];
            for ch in &mut self.ch {
                ch.qrst_n = self.cfg.fault == Some(RcdFault::QrstEarly);
            }
        }
        self.watch_dcs_rise(t, p);
        for c in 0..2 {
            for r in 0..2u32 {
                let was = self.prev_dcs[c].get(r);
                let now = p.ch[c].dcs_n.get(r);
                if now == Some(false) && was != Some(false) {
                    self.ch[c].cs_fall_t[r as usize] = Some(t);
                } else if now != Some(false) {
                    if was == Some(false)
                        && let Some(f) = self.ch[c].cs_fall_t[r as usize]
                    {
                        self.ch[c].pin_pulse[r as usize] = Some((f, t));
                    }
                    self.ch[c].cs_fall_t[r as usize] = None;
                }
            }
        }
        let lvl = p.dck.level();
        if let (Some(prev), Some(now)) = (self.dck, lvl)
            && prev != now
        {
            if now {
                self.on_rise(t, p);
            } else {
                self.on_fall(t, p);
            }
        }
        if let Some(l) = lvl {
            self.dck = Some(l);
        }
        self.prev_dcs = [p.ch[0].dcs_n, p.ch[1].dcs_n];
        self.drive(t, p);
        self.out
    }

    fn reset_state(&mut self) {
        for ch in &mut self.ch {
            let sticky = ch.cw[0] & 3;
            let sb = ch.cw[0x28];
            *ch = Chan::new();
            ch.cw[0] = sticky; // RW00[1:0] sticky: cleared by power cycle, not reset (Table 98 note 1)
            ch.cw[0x28] = sb;
        }
        self.cyc = 0;
        self.last_rise_ps = None;
    }

    fn watch_dcs_rise(&mut self, t: i64, p: &RcdIn) {
        if !self.dcs_rise_armed {
            return;
        }
        for c in 0..2 {
            for i in 0..2 {
                let was = self.prev_dcs[c].get(i);
                let now = p.ch[c].dcs_n.get(i);
                if now == Some(true) && was != Some(true) && self.dcs_rise_ps[c][i as usize].is_none() {
                    self.dcs_rise_ps[c][i as usize] = Some(t);
                }
            }
        }
        let [a, b] = self.dcs_rise_ps;
        let (a0, a1, b0, b1) = (a[0], a[1], b[0], b[1]);
        let mut done = false;
        for (x, y) in [(a0, a1), (b0, b1)] {
            if let (Some(x), Some(y)) = (x, y)
                && (x - y).abs() > lim("tdcslhsk2_ps", 500)
            {
                self.v(RcdRule::I16, t, format!("DCS0_n / DCS1_n rise {} ps apart", (x - y).abs()));
                done = true;
            }
        }
        let first_a = a0.min(a1).or(a0).or(a1);
        let first_b = b0.min(b1).or(b0).or(b1);
        if let (Some(fa), Some(fb)) = (first_a, first_b)
            && (fa - fb).abs() > lim("tdcslhsk1_ps", 200_000)
        {
            self.v(RcdRule::I17, t, format!("sub-channel DCS_n rise {} ps apart", (fa - fb).abs()));
            done = true;
        }
        if (a0.is_some() && a1.is_some() && b0.is_some() && b1.is_some()) || done {
            self.dcs_rise_armed = false;
        }
    }

    fn timings(&self) -> gen_::CwTimes {
        gen_::cw_times(self.band, !self.ddr())
    }

    fn on_rise(&mut self, t: i64, p: &RcdIn) {
        self.cyc += 1;
        let cyc = self.cyc;
        // clock frequency / band
        if let Some(lr) = self.last_rise_ps {
            let per = t - lr;
            if per > 0 && per * 3 < self.cfg.tck_ps * 4 {
                // a measured period close to the configured one: judge the band
                let f = 1_000_000 / per.max(1);
                if f > gen_::BAND_FMAX_MHZ[self.cfg.rev.max_band()] {
                    self.v(RcdRule::I9, t, format!("DCK {f} MHz above the {} limit {}", self.cfg.rev.name(), gen_::BAND_FMAX_MHZ[self.cfg.rev.max_band()]));
                }
            } else if per > 4 * self.cfg.tck_ps {
                // clock restarted after a stop: clock-stop exit handled by the DCS path
            }
        }
        let gap = t - self.last_edge_ps;
        if self.last_edge_ps != 0 && gap > 4 * self.cfg.tck_ps {
            self.clock_restart(t);
        }
        self.last_rise_ps = Some(t);
        self.last_edge_ps = t;
        let ddr = self.ddr();
        for c in 0..2 {
            if !ddr {
                self.sdr_pair(t, c, cyc, &p.ch[c]);
            }
            self.rise_channel(t, c, &p.ch[c], p.derror_in_n);
            if !ddr {
                self.step_slot(t, c, cyc);
            }
        }
    }

    /// The clock restarted after more than four missing periods: if DCS_n went low after SRE, the stop must not have started earlier
    /// than tCKoff after it.
    fn clock_restart(&mut self, t: i64) {
        let tck = self.cfg.tck_ps;
        let off = lim("tckoff_ps", (24 * tck).max(15_000));
        for c in 0..2 {
            let ch = &self.ch[c];
            if let Some(s) = ch.cs_fall_t.iter().flatten().copied().min()
                && ch.sre_pending_t.is_some_and(|p| s > p)
                && self.last_edge_ps - s < off
            {
                let early = self.last_edge_ps - s;
                self.v(RcdRule::I14, t, format!("DCK stopped {early} ps after DCS_n went low, tCKoff {off} ps"));
            }
        }
    }

    fn on_fall(&mut self, t: i64, p: &RcdIn) {
        self.last_edge_ps = t;
        let cyc = self.cyc;
        let ddr = self.ddr();
        for c in 0..2 {
            if ddr {
                self.fall_channel(t, c, &p.ch[c]);
                self.step_slot(t, c, cyc);
            }
        }
    }

    /// alert / error state advance at every rising edge, plus the sampling of the UI0 / DCS of the cycle
    fn rise_channel(&mut self, t: i64, c: usize, pin: &ChIn, derr: Bits) {
        let cyc = self.cyc;
        let ddr = self.ddr();
        // alert state machine
        {
            let alert_static_mode = self.rw(c, cw::RW01) & 0x40 == 0;
            let ch = &mut self.ch[c];
            if let Some(at) = ch.alert_at
                && cyc >= at
            {
                ch.alert_at = None;
                ch.alert_low = true;
                if alert_static_mode {
                    ch.alert_static = true;
                } else {
                    let (mn, _mx) = gen_::alert_pulse_nck(self.cfg.rate());
                    let w = if self.cfg.fault == Some(RcdFault::AlertShort) { mn - 8 } else { mn };
                    ch.alert_low_until = Some(cyc + w);
                }
            }
            if let Some(u) = ch.alert_low_until
                && cyc >= u
                && !ch.alert_static
            {
                ch.alert_low_until = None;
                ch.alert_low = false;
                self.sb_alert_edges.push(t);
                let r = self.rw(c, cw::RW01);
                if r & 0xC0 == 0xC0 {
                    self.ch[c].err_state = false; // re-enable: commands forwarded again, parity checking on
                }
            }
        }
        let _ = derr;
        let dcs = pin.dcs_n;
        // DCS pulse/self refresh tracking (any rank)
        for r in 0..2u32 {
            let low = dcs.get(r) == Some(false);
            let ch = &mut self.ch[c];
            if low {
                if ch.cs_low_run[r as usize].is_none() {
                    ch.cs_low_run[r as usize] = Some(t);
                }
            } else if let Some(s) = ch.cs_low_run[r as usize].take()
                && ch.sre_pending_t.is_some_and(|p| s > p)
            {
                let w = self.ch[c].pin_pulse[r as usize].take().map_or(t - s, |(f, tr)| tr - f);
                let tck = self.cfg.tck_ps;
                let cssr = lim("tcssr_ps", (24 * tck).max(15_000));
                if w > tck + tck / 2 && w < cssr {
                    self.v(RcdRule::I13, t, format!("DCS_n low {w} ps after SRE: not one clock, below tCSSR {cssr} ps"));
                }
                self.ch[c].sre_pending_t = None;
            }
        }
        // clock-stop self refresh: DCS_n of a rank held low for tCSSR after SRE enters it; a DCS_n low after the pins went high exits it
        {
            let tck = self.cfg.tck_ps;
            let cssr = lim("tcssr_ps", (24 * tck).max(15_000));
            let ch = &mut self.ch[c];
            if !ch.sr_stop {
                for r in 0..2 {
                    if let Some(s) = ch.cs_low_run[r]
                        && ch.sre_pending_t.is_some_and(|p| s > p)
                        && t - s >= cssr
                    {
                        ch.sr_stop = true;
                        ch.sr_exit_armed = false;
                    }
                }
            } else if ch.cs_low_run.iter().all(|r| r.is_none()) {
                ch.sr_exit_armed = true;
            }
        }
        if self.ch[c].sr_stop {
            let any_cs = dcs.get(0) == Some(false) || dcs.get(1) == Some(false);
            if self.ch[c].sr_exit_armed && any_cs {
                self.ch[c].sr_stop = false;
                self.ch[c].sr_exit_armed = false;
            } else {
                return;
            }
        }
        // training modes
        let rw02 = self.rw(0, cw::RW02);
        let tm = if c == 0 { rw02 & 3 } else { (rw02 >> 2) & 3 };
        if tm == 2 || tm == 3 {
            // DCS training: sample DCS0/DCS1 (selected by tm) on every rising edge
            let bit = dcs.get(u32::from(tm == 3)) != Some(false);
            let ch = &mut self.ch[c];
            ch.dcs_samples.push(bit);
            if ch.dcs_samples.len() == 4 {
                let s = &ch.dcs_samples;
                let mut r = (s[0] || !s[1]) || (s[2] || !s[3]);
                if self.cfg.fault == Some(RcdFault::DcsTrainInv) {
                    r = !r;
                }
                ch.dcs_fb = r;
                ch.dcs_samples.clear();
            }
            return;
        }
        if tm == 1 {
            // DCA training: sample only with DCS0 low
            if dcs.get(0) == Some(false) {
                let edge = (rw02 >> 4) & 3; // 0 both, 1 rising, 2 falling (Table 101; SDR allows rising only)
                let x = parity_x(pin.dca, pin.dpar, self.cfg.fault == Some(RcdFault::DcaTrainNoPar));
                if edge == 1 || !ddr {
                    self.ch[c].dca_fb = x;
                } else {
                    self.ch[c].cap = Some(Cap { ui0: pin.dca, p0: pin.dpar, cs0: if edge == 2 { 0xff } else { 0xfe }, cyc });
                }
            }
            return;
        }
        if self.rw(0, cw::RW03) & 1 == 1 {
            // QCS training: the pattern is generated in step_slot
            return;
        }
        // normal sampling
        let cs_mask = ((!dcs.val) & !dcs.unk & 3) as u8; // low = active
        let cs_active = cs_mask != 0 || (dcs.unk & 3) != 0;
        let second = self.ch[c].second.is_some() && cyc > self.ch[c].second_after;
        let pass = self.passthru();
        if !(cs_active || second || pass) {
            self.cmd_idle_tracking(t, c, dcs);
            return;
        }
        // spacing checks at a command start
        if cs_active && !second {
            self.check_spacing(t, c, cyc);
            // tPDEX: PDX (CS low after PDE) of that rank
            let tck = self.cfg.tck_ps;
            let need = lim("tpdex_nck", 16).max((lim("tpdex_ps", 10_000) + tck - 1) / tck);
            for r in 0..2 {
                if cs_mask >> r & 1 == 1
                    && let Some(p) = self.ch[c].pde_cyc[r].take()
                    && cyc - p < need
                {
                    self.v(RcdRule::I12, t, format!("PDX {} nCK after PDE, need {need}", cyc - p));
                }
            }
            if dcs.unk & 3 != 0 || pin.dca.unk & 0x7f != 0 || pin.dpar.unk & 1 != 0 {
                self.v(RcdRule::I10, t, "unknown DCS_n / DCA / DPAR at a registering edge".to_string());
            }
        }
        self.sample_cs_pins(t, c, cs_mask);
        self.ch[c].cap = Some(Cap { ui0: pin.dca, p0: pin.dpar, cs0: cs_mask, cyc });
        let _ = ddr;
    }

    fn cmd_idle_tracking(&mut self, _t: i64, _c: usize, _dcs: Bits) {}

    fn sample_cs_pins(&mut self, t: i64, c: usize, cs: u8) {
        // stab window
        if cs != 0 && t < self.ch[c].stab_until_ps && self.ch[c].second.is_none() {
            let until = self.ch[c].stab_until_ps;
            self.v(RcdRule::I8, t, format!("DCS_n asserted {} ps before the clock settling ends", until - t));
            self.ch[c].stab_until_ps = 0;
        }
        // tCSALT around pulsed alert edges
        if self.rw(c, cw::RW01) & 0x40 != 0 && cs != 0 {
            let n = lim("tcsalt", 8);
            let w = n * self.cfg.tck_ps;
            let after = self.sb_alert_edges.iter().any(|&e| (t - e).abs() < w);
            // the coming rising edge of ALERT_n is known when the pulse started (its width is fixed by the model)
            let before = self.ch.iter().filter_map(|ch| ch.alert_low_until).any(|u| (self.cyc - u).abs() < n);
            if after || before {
                self.v(RcdRule::I11, t, "DCS_n asserted within tCSALT of an ALERT_n edge".to_string());
            }
        }
    }

    fn check_spacing(&mut self, t: i64, c: usize, cyc: i64) {
        let tm = self.timings();
        if let Some((lc, class)) = self.ch[c].last_cw {
            let d = cyc - lc;
            let (need, rule) = match class {
                Class::Mrd => (tm.tmrd, RcdRule::I1),
                Class::MrdL => (tm.tmrd_l, RcdRule::I2),
                Class::MrdL2 => (tm.tmrd_l2, RcdRule::I3),
                Class::Mrc => (tm.tmrc, RcdRule::I4),
            };
            if d < need {
                self.v(rule, t, format!("{d} nCK after a {class:?} control-word write, need {need}"));
            }
        }
    }

    fn fall_channel(&mut self, t: i64, c: usize, pin: &ChIn) {
        let Some(cap) = self.ch[c].cap.take() else { return };
        if cap.cs0 >= 0xfe {
            // DCA training on the falling edge: 0xff falling edge only, 0xfe rising and falling (XOR of both samples)
            let ign = self.cfg.fault == Some(RcdFault::DcaTrainNoPar);
            let x1 = parity_x(pin.dca, pin.dpar, ign);
            let x0 = parity_x(cap.ui0, cap.p0, ign);
            self.ch[c].dca_fb = if cap.cs0 == 0xff { x1 } else { x0 ^ x1 };
            return;
        }
        self.frame_done(t, c, [(cap.ui0, cap.p0), (pin.dca, pin.dpar)], cap.cs0, cap.cyc, true);
    }
}

mod frames;
use frames::parity_x;
