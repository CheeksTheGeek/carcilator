// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-die termination (JESD79-4C §5): state and timing, not electrical behaviour.
//!
//! * Values (§3.5, §5.1): RTT_NOM MR1 A10:A8 and RTT_PARK MR5 A8:A6 = RZQ/4, /2, /6, /1, /5, /3, /7 for codes 1..7
//!   (RZQ = 240 ohm: 60, 120, 40, 240, 48, 80, 34); RTT_WR MR2 A11:A9 = 1 RZQ/2, 2 RZQ/1, 3 Hi-Z, 4 RZQ/3, 0 = dynamic
//!   ODT off.
//! * Table 106: ODT pin high with RTT_NOM enabled gives RTT_NOM; otherwise RTT_PARK when enabled, else Hi-Z; RTT_NOM
//!   disabled ignores the pin. Priority: data termination disable (a read) > RTT_WR (dynamic ODT) > RTT_NOM > RTT_PARK.
//! * Synchronous ODT (DLL on, §5.2): RTT_NOM turns on DODTLon and off DODTLoff clocks after the ODT pin is sampled high
//!   / low, DODTLon = DODTLoff = WL - 2 (WL - 3 with a 2 tCK write preamble), WL = AL + CWL + PL.
//! * Dynamic ODT (§5.3, Tables 110-111): a write selects RTT_WR from ODTLcnw = WL - 2 (WL - 3) to ODTLcwn4/8 after the
//!   command (+4/+6; +7/+7 with CRC; +5/+7 and +8/+8 with a 2 tCK preamble, relative to ODTLcnw).
//! * Reads (§5.2.3, Table 109): the DRAM disables termination from RODTLoff = CL + AL + PL - 2 (- 3 with a 2 tCK read
//!   preamble) until RODTLon4/8 = RODTLoff + 4/6 (+ 5/7).
//! * Asynchronous ODT (DLL off, §5.4): the pin acts at the sampling edge, the resistance settles within tAONAS /
//!   tAOFAS (1-9 ns). Self refresh: Hi-Z. Write leveling (Table 39): only DQS is terminated (RTT_NOM with ODT high,
//!   RTT_PARK with ODT low), DQ is off. Power-down with the ODT buffer disabled (MR5 A5): no RTT_NOM.
//!
//! The model changes the resistance at the CK edge that ends the latency; the transition window the spec allows
//! (tADC min/max, tAONAS/tAOFAS min/max) is reported in [`OdtState::transition`] (the produced values are inside
//! the spec limits by construction).
//!
//! Controller obligations checked: ODT high at least ODTH4/ODTH8 (`ODTH`); ODT low from DODTLoff + 1 before an MRS
//! changing DLL/AL/CL/CWL/PL/gear-down/RTT_NOM (or leaving write leveling) until tMOD after it (`ODT(MRS)`); ODT low
//! until tMOD after entering write leveling, during tXSDLL after self refresh, during ZQ calibration and, in buffer
//! disabled mode, until tXP after power-down exit (`ODT(low)`); ODT driven (not X) from tANPD = WL - 1 before PDE until
//! tCPDED after it in buffer-disabled mode (`ODT(power-down)`).

use crate::command::{BurstSel, Command};
use crate::feature::Ctx;
use crate::mr::BurstMode;
use crate::pins::PinsOut;
use crate::rules::Rule;
use std::collections::VecDeque;

/// Why the termination has its present value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OdtCause {
    #[default]
    Disabled,
    Park,
    Nom,
    /// Dynamic ODT: RTT_WR during a write.
    Wr,
    /// The DRAM is driving read data: data termination disabled.
    ReadDisable,
    /// Write leveling: DQS terminated, DQ off.
    WriteLeveling,
    SelfRefresh,
}

/// A change of resistance in progress: from `from` to `to` ohms (0 = Hi-Z), changing at `since_ps` and settled for
/// sure by `latest_ps` (not before `earliest_ps`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OdtTransition {
    pub from: u16,
    pub to: u16,
    pub since_ps: u64,
    pub earliest_ps: u64,
    pub latest_ps: u64,
}

/// The effective termination (ohms, 0 = Hi-Z) per byte lane (x16: two lanes) and TDQS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OdtState {
    pub dq: [u16; 2],
    pub dqs: [u16; 2],
    pub tdqs: u16,
    pub cause: OdtCause,
    /// The ODT pin as sampled at the latest rising edge (None = X).
    pub odt_pin: Option<bool>,
    pub transition: Option<OdtTransition>,
}

fn ohms(code: u32) -> u16 {
    match code {
        1 => 60,
        2 => 120,
        3 => 40,
        4 => 240,
        5 => 48,
        6 => 80,
        7 => 34,
        _ => 0,
    }
}

fn wr_ohms(code: u32) -> u16 {
    match code {
        1 => 120,
        2 => 240,
        4 => 80,
        _ => 0,
    }
}

/// ODTLcwn - ODTLcnw by preamble / CRC / burst (Table 111).
fn cwn_extra(p2: bool, crc: bool, bc4: bool) -> i64 {
    match (p2, crc, bc4) {
        (false, false, true) => 4,
        (false, false, false) => 6,
        (false, true, _) => 7,
        (true, false, true) => 5,
        (true, false, false) => 7,
        (true, true, _) => 8,
    }
}

#[derive(Clone, Copy, Debug)]
struct Event {
    apply_t: u64,
    level: bool,
    /// Switched by the asynchronous (DLL off) mechanism.
    asynchronous: bool,
}

/// The ODT module.
#[derive(Clone, Debug, Default)]
pub struct Odt {
    cur: OdtState,
    last: Option<bool>,
    /// First registration (cycle, time) of the current ODT-high pulse.
    high_since: Option<u64>,
    last_high_cycle: Option<u64>,
    /// A write registered inside the current high pulse: (cycle, bc4).
    pulse_write: Option<(u64, bool)>,
    active: bool,
    events: Vec<Event>,
    wr_win: Vec<(u64, u64)>,
    rd_win: Vec<(u64, u64)>,
    hist: VecDeque<(u64, Option<bool>)>,
    sr: bool,
    pd: bool,
    /// Guards: ODT must be sampled low at every edge with cycle < until.
    mrs_guard: Option<u64>,
    wl_guard: Option<u64>,
    xsdll_guard: Option<u64>,
    zq_guard: Option<u64>,
    pdx_guard: Option<u64>,
    /// Power-down entry: ODT must be driven (known) at every edge with cycle <= until.
    pd_known: Option<u64>,
    zqcl_seen: bool,
    last_cause_async: bool,
}

impl Odt {
    /// The effective termination at the latest CK edge.
    pub fn state(&self) -> OdtState {
        self.cur
    }
    pub(crate) fn on_reset(&mut self) {
        *self = Odt::default();
    }

    fn latencies(ctx: &Ctx) -> (i64, i64) {
        // DODTLon = DODTLoff = WL - 2 (WL - 3 with a 2 tCK write preamble), Table 108.
        let wl = ctx.latency.wl();
        let d = wl - if ctx.latency.wpre == 2 { 3 } else { 2 };
        (d.max(0), d.max(0))
    }

    /// Sample the ODT pin at a rising edge.
    pub(crate) fn on_frame(&mut self, ctx: &mut Ctx, frame: &crate::command::CaFrame) {
        let cyc = ctx.cycle;
        let t = ctx.t_ps;
        let lvl = frame.odt.level();
        self.hist.push_back((cyc, lvl));
        while self.hist.len() > 64 {
            self.hist.pop_front();
        }
        let nom_en = ctx.mr.rtt_nom() != 0;
        // Guards.
        if lvl == Some(true) {
            let g = |x: Option<u64>| x.is_some_and(|u| cyc < u);
            if g(self.mrs_guard) {
                ctx.report(
                    Rule::odt_mrs,
                    None,
                    None,
                    "ODT high within tMOD of an MRS that changes DLL/AL/CL/CWL/parity/gear-down/RTT_NOM (§3.4.1)".into(),
                );
            }
            if g(self.wl_guard) {
                ctx.report(
                    Rule::odt_low,
                    None,
                    None,
                    "ODT high within tMOD of entering write leveling: the DRAM accepts ODT only after tMOD (§4.7.2)".into(),
                );
            }
            if g(self.xsdll_guard) {
                ctx.report(
                    Rule::odt_low,
                    None,
                    None,
                    "ODT high during tXSDLL after self-refresh exit (§4.27)".into(),
                );
            }
            if g(self.zq_guard) {
                ctx.report(
                    Rule::odt_low,
                    None,
                    None,
                    "ODT high during ZQ calibration (§4.12 Fig 27)".into(),
                );
            }
        }
        if (self.pdx_guard.is_some_and(|u| cyc < u)) && lvl != Some(false) {
            ctx.report(
                Rule::odt_low,
                None,
                None,
                "ODT must be driven and held low until tXP after power-down exit with the ODT buffer disabled (§5.5)".into(),
            );
        }
        if self.pd_known.is_some_and(|u| cyc <= u) && lvl.is_none() {
            ctx.report(
                Rule::odt_pd,
                None,
                None,
                "ODT floating within tCPDED of power-down entry (§5.5)".into(),
            );
        }
        if !nom_en || self.sr {
            self.last = lvl.or(self.last);
            self.high_since = None;
            return;
        }
        let Some(level) = lvl else {
            // X on ODT with RTT_NOM enabled (allowed to float in power down after tCPDED).
            if !self.pd && !self.sr {
                ctx.report(
                    Rule::x_cmd,
                    None,
                    None,
                    "ODT is X/Z with RTT_NOM enabled".into(),
                );
            }
            return;
        };
        let asynchronous = !ctx.mr.dll_enable();
        let (lon, loff) = Self::latencies(ctx);
        let tck = ctx.cfg.tck_ps as u64;
        match (self.last, level) {
            (Some(true), false) => {
                // ODT falls: ODTH.
                if !asynchronous && let Some(h) = self.high_since.take() {
                    let p2 = ctx.latency.wpre == 2;
                    let odth4 = 4 + p2 as i64 + super::lit_i("ODTH4");
                    let odth8 = 6 + p2 as i64 + super::lit_i("ODTH8");
                    let mut need = odth4;
                    let mut from = h;
                    if let Some((wc, bc4)) = self.pulse_write
                        && !bc4
                    {
                        // From the write command for BL8.
                        if (cyc as i64 - wc as i64) < odth8 {
                            need = odth8;
                            from = wc;
                        }
                    }
                    let have = cyc as i64 - from as i64;
                    if have < need {
                        ctx.report(
                            Rule::odth,
                            None,
                            None,
                            format!("ODT high for {have} nCK < ODTH {need} nCK"),
                        );
                    }
                }
                self.high_since = None;
                self.pulse_write = None;
                self.schedule(t, false, loff as u64 * tck, asynchronous);
            }
            (Some(true), true) => {
                self.last_high_cycle = Some(cyc);
            }
            (_, true) => {
                self.high_since = Some(cyc);
                self.pulse_write = None;
                self.last_high_cycle = Some(cyc);
                self.schedule(t, true, lon as u64 * tck, asynchronous);
            }
            (_, false) => {}
        }
        self.last = Some(level);
    }

    fn schedule(&mut self, t: u64, level: bool, delay: u64, asynchronous: bool) {
        let apply_t = if asynchronous { t } else { t + delay };
        self.events.push(Event {
            apply_t,
            level,
            asynchronous,
        });
    }

    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) {
        let cyc = ctx.cycle;
        let t = ctx.t_ps;
        let tck = ctx.cfg.tck_ps as i64;
        let lat = *ctx.latency;
        let tm = ctx.timings;
        let wl_mode = ctx.mr.write_leveling();
        match *cmd {
            Command::Wr { burst, .. } => {
                if let Some(p) = self.pulse_write.as_mut() {
                    let _ = p;
                } else if self.last == Some(true) {
                    let bc4 = match burst {
                        BurstSel::Otf4 => true,
                        BurstSel::Otf8 => false,
                        BurstSel::Fixed => ctx.mr.burst_mode() == BurstMode::Bc4Fixed,
                    };
                    self.pulse_write = Some((cyc, bc4));
                }
                if ctx.mr.rtt_wr() != 0 && !wl_mode && ctx.mr.dll_enable() {
                    let bc4 = match burst {
                        BurstSel::Otf4 => true,
                        BurstSel::Otf8 => false,
                        BurstSel::Fixed => ctx.mr.burst_mode() == BurstMode::Bc4Fixed,
                    };
                    let p2 = lat.wpre == 2;
                    let cnw = (lat.wl() - if p2 { 3 } else { 2 }).max(0);
                    let cwn = cnw + cwn_extra(p2, ctx.mr.write_crc(), bc4);
                    self.wr_win
                        .push((t + (cnw * tck) as u64, t + (cwn * tck) as u64));
                }
            }
            Command::Rd { burst, .. } if !wl_mode => {
                let bc4 = match burst {
                    BurstSel::Otf4 => true,
                    BurstSel::Otf8 => false,
                    BurstSel::Fixed => ctx.mr.burst_mode() == BurstMode::Bc4Fixed,
                };
                let p2 = lat.rpre == 2;
                let off = (lat.cl + lat.al + lat.pl - if p2 { 3 } else { 2 }).max(0);
                let on = off + if bc4 { 4 } else { 6 } + p2 as i64;
                self.rd_win
                    .push((t + (off * tck) as u64, t + (on * tck) as u64));
            }
            Command::Mrs { mr, op, .. } => {
                let cur = ctx.mr.op.get(mr as usize).copied().unwrap_or(0);
                let ch = cur ^ op;
                let affects = match mr {
                    0 => ch & (1 << 12 | 1 << 6 | 1 << 5 | 1 << 4 | 1 << 2) != 0,
                    1 => {
                        ch & (1 | 3 << 3 | 7 << 8 | 1 << 7) != 0
                            && (ch & 1 << 7 == 0 || cur >> 7 & 1 == 1)
                    }
                    2 => ch & (7 << 3) != 0,
                    3 => ch & (1 << 3) != 0,
                    5 => ch & 7 != 0,
                    _ => false,
                };
                let rtt_on = ctx.mr.rtt_nom() != 0 || (mr == 1 && (op >> 8) & 7 != 0);
                if affects && rtt_on {
                    let (_, loff) = Self::latencies(ctx);
                    let need = loff + 2 + super::lit_i("odt_mrs.low");
                    let ok = self.last != Some(true)
                        && self
                            .last_high_cycle
                            .is_none_or(|h| (cyc as i64 - h as i64) >= need);
                    if !ok {
                        ctx.report(
                            Rule::odt_mrs,
                            Some("MRS"),
                            None,
                            format!(
                                "MRS MR{mr} with ODT not low for DODTLoff + 1 = {} nCK before it (§3.4.1)",
                                loff + 1
                            ),
                        );
                    }
                    self.mrs_guard = Some(cyc + tm.t("tMOD").nck as u64);
                }
            }
            Command::Sre => {
                self.sr = true;
                self.events.clear();
                self.high_since = None;
            }
            Command::Srx { .. } => {
                self.sr = false;
                if ctx.mr.dll_enable() {
                    self.xsdll_guard = Some(cyc + tm.t("tXSDLL").nck as u64);
                }
                self.active = false;
                self.last = None;
            }
            Command::Pde => {
                self.pd = true;
                if ctx.mr.odt_buffer_off_in_pd() && ctx.mr.rtt_nom() != 0 {
                    let anpd = (lat.wl() - 1 + super::lit_i("tANPD")).max(1) as usize;
                    let bad = self
                        .hist
                        .iter()
                        .rev()
                        .take(anpd + 1)
                        .any(|(_, l)| l.is_none());
                    if bad {
                        ctx.report(
                            Rule::odt_pd,
                            Some("PDE"),
                            None,
                            format!("ODT not driven during the tANPD = WL - 1 = {anpd} nCK before power-down entry (§5.5)"),
                        );
                    }
                    self.pd_known = Some(cyc + tm.t("tCPDED").nck as u64);
                }
            }
            Command::Pdx => {
                self.pd = false;
                self.pd_known = None;
                if ctx.mr.odt_buffer_off_in_pd() && ctx.mr.rtt_nom() != 0 {
                    self.pdx_guard = Some(cyc + tm.t("tXP").nck as u64);
                }
            }
            Command::Zqcl | Command::Zqcs => {
                let name = if matches!(cmd, Command::Zqcs) {
                    "tZQCS"
                } else if !self.zqcl_seen {
                    "tZQinit"
                } else {
                    "tZQoper"
                };
                if matches!(cmd, Command::Zqcl) {
                    self.zqcl_seen = true;
                }
                self.zq_guard = Some(cyc + tm.t(name).nck as u64);
            }
            _ => {}
        }
    }

    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        match mr {
            1 => {
                if (old >> 7) & 1 == 0 && (new >> 7) & 1 == 1 {
                    self.wl_guard = Some(ctx.cycle + ctx.timings.t("tMOD").nck as u64);
                }
                if (new & 1) == 0 && ctx.mr.rtt_wr() != 0 {
                    ctx.report(
                        Rule::mr_combination,
                        None,
                        None,
                        "dynamic ODT (RTT_WR) is not supported with the DLL off: set MR2 A11:A9 = 000 (§5.3.1)".into(),
                    );
                }
            }
            // JESD79-4C §3.3.1 loads MR2 BEFORE MR1 (the DLL enable): only an MR1 that was actually written with A0 = 0 means "DLL off"
            2 if ctx.mr.written[1] && !ctx.mr.dll_enable() && ctx.mr.rtt_wr() != 0 => {
                ctx.report(
                    Rule::mr_combination,
                    None,
                    None,
                    "dynamic ODT (RTT_WR) is not supported with the DLL off (§5.3.1)".into(),
                );
            }
            _ => {}
        }
    }

    fn target(&self, ctx: &Ctx, t: u64) -> (u16, u16, OdtCause) {
        if self.sr {
            return (0, 0, OdtCause::SelfRefresh);
        }
        let nom_code = ctx.mr.rtt_nom();
        let park_code = ctx.mr.rtt_park();
        let wl_mode = ctx.mr.write_leveling();
        let pd_off = self.pd && ctx.mr.odt_buffer_off_in_pd();
        let odt_hi = self.active && nom_code != 0 && !pd_off;
        let (base, cause) = if odt_hi {
            (ohms(nom_code), OdtCause::Nom)
        } else if park_code != 0 {
            (ohms(park_code), OdtCause::Park)
        } else {
            (0, OdtCause::Disabled)
        };
        if wl_mode {
            return (0, base, OdtCause::WriteLeveling);
        }
        if self.rd_win.iter().any(|&(a, b)| t >= a && t < b) {
            return (0, 0, OdtCause::ReadDisable);
        }
        let wr = ctx.mr.rtt_wr();
        if wr != 0 && self.wr_win.iter().any(|&(a, b)| t >= a && t < b) {
            return (wr_ohms(wr), wr_ohms(wr), OdtCause::Wr);
        }
        (base, base, cause)
    }

    pub(crate) fn on_edge(&mut self, ctx: &mut Ctx, _rising: bool) {
        let t = ctx.t_ps;
        // Apply due ODT-pin events.
        let mut async_change = false;
        // The ODT sampling edge of an asynchronous change (the window of tAONAS/tAOFAS starts there).
        let mut since = t;
        // (no allocation on the clock edges without a due event: this runs on every edge of every component)
        if self.events.iter().any(|e| e.apply_t <= t) {
            let due: Vec<Event> = self
                .events
                .iter()
                .copied()
                .filter(|e| e.apply_t <= t)
                .collect();
            self.events.retain(|e| e.apply_t > t);
            for e in due {
                self.active = e.level;
                async_change = e.asynchronous;
                if e.asynchronous {
                    since = e.apply_t;
                }
            }
        }
        self.wr_win.retain(|&(_, b)| b + 1_000_000 > t);
        self.rd_win.retain(|&(_, b)| b + 1_000_000 > t);
        let (dq, dqs, cause) = self.target(ctx, t);
        let pairs = ctx.cfg.width.dqs_pairs() as usize;
        let mut new = OdtState {
            cause,
            odt_pin: self.last,
            transition: self.cur.transition,
            ..OdtState::default()
        };
        for l in 0..pairs {
            new.dq[l] = dq;
            new.dqs[l] = dqs;
        }
        if ctx.cfg.width == crate::config::Width::X8 && ctx.mr.tdqs() {
            new.tdqs = dqs;
        }
        if new.dq != self.cur.dq || new.dqs != self.cur.dqs {
            let tck = ctx.cfg.tck_ps as u64;
            let from = self.cur.dqs[0].max(self.cur.dq[0]);
            let to = dqs.max(dq);
            let on = dqs != 0 && self.cur.dqs[0] == 0;
            let (lo, hi) = if async_change || self.last_cause_async {
                let n = if on { "tAONAS" } else { "tAOFAS" };
                let lo = ctx.timings.t(n).ps as u64;
                let hi = super::max_time(ctx.timings, n).map_or(lo, |x| x.ps as u64);
                (lo, hi)
            } else {
                let (a, b) = ctx.timings.frac("tADC");
                (
                    (a.unwrap_or(0) as u64 * tck).div_ceil(1_000_000),
                    (b.unwrap_or(0) as u64 * tck).div_ceil(1_000_000),
                )
            };
            new.transition = Some(OdtTransition {
                from,
                to,
                since_ps: since,
                earliest_ps: since + lo,
                latest_ps: since + hi,
            });
        }
        if let Some(tr) = new.transition
            && t >= tr.latest_ps
        {
            new.transition = None;
        }
        self.last_cause_async = !ctx.mr.dll_enable();
        self.cur = new;
    }

    pub(crate) fn drive(&mut self, _ctx: &mut Ctx, out: &mut PinsOut) {
        out.rtt_dq = self.cur.dq;
        out.rtt_dqs = self.cur.dqs;
        out.rtt_tdqs = self.cur.tdqs;
    }
}
