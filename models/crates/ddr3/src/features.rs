// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ODT (JESD79-3F §5), write leveling (§4.8) and the multi-purpose register (§4.10) as `impl Device` extensions.
//!
//! Device-produced behaviours (the `Produced` rules) are produced at fixed nominal values that lie inside the spec window: the ODT transitions
//! follow ODTLon / ODTLoff exactly (tAON = tAOF = 0 ps, window +-tAON), the asynchronous transitions use the minimum of tAONPD / tAOFPD, the
//! write-leveling feedback is returned at the DQS edge (tWLO = 0, tWLOE = 0). `NOMINAL_*` below name them for the tests.

use crate::command::CaFrame;
use crate::config::Width;
use crate::device::{Device, Rank};
use crate::pins::{Bits, PinsIn};
use crate::rules::Rule;
use std::collections::{BTreeMap, VecDeque};

/// Nominal produced output timing (ps): RTT turn-on / turn-off at the programmed latency, write-leveling feedback at the DQS edge.
pub const NOMINAL_TAON_PS: i64 = 0;
/// tAOF and tADC are printed in tCK(avg): 0.3 .. 0.7; the model turns off at mid-window (millionths of tCK).
pub const NOMINAL_TAOF_MICRO: i64 = 500_000;
pub const NOMINAL_TADC_MICRO: i64 = 500_000;
pub const NOMINAL_TWLO_PS: i64 = 0;
pub const NOMINAL_TWLOE_PS: i64 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OdtEv {
    NomOn,
    NomOff,
    WrOn,
    WrOff,
}

/// ODT state (§5): the synchronous schedule, dynamic ODT and the ODT pin history.
#[derive(Clone, Debug, Default)]
pub struct OdtState {
    /// ODT pin sampled high continuously since this cycle.
    pub high_since: Option<u64>,
    /// ODT pin sampled low continuously since this cycle.
    pub low_since: Option<u64>,
    /// Earliest cycle at which ODT may be registered low: ODTH4 after ODT high, ODTH4 / ODTH8 after a WR registered with ODT high (§5.2.2, Figure 77).
    pub min_low: u64,
    /// RTT_Nom (from the ODT pin) is on.
    pub nom_on: bool,
    /// RTT_WR (dynamic ODT) is on.
    pub wr_on: bool,
    pub(crate) sched: BTreeMap<u64, Vec<OdtEv>>,
    /// Sampled ODT of the current CK edge (for the write that is registered at it).
    pub sampled_high: bool,
    /// Read windows (first, last cycle) in which the termination must be off.
    pub(crate) rd_windows: VecDeque<(u64, u64, bool)>,
    pub(crate) mrs_guard_until: Option<u64>,
}

impl OdtState {
    /// Effective termination now (ohms of RTT_WR / RTT_Nom, 0 = off) for the given registers.
    pub fn effective(&self, nom: u32, wr: u32) -> u32 {
        if self.wr_on && wr != 0 {
            wr
        } else if self.nom_on {
            nom
        } else {
            0
        }
    }
}

/// Write-leveling lane state.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct WlLane {
    pub level: Option<bool>,
    pub since: u64,
    pub prev_since: u64,
    /// Value returned on this lane's DQs (None = X).
    pub val: Option<bool>,
    pub pending: Option<u64>,
    pub driven: bool,
}

/// Write-leveling state (§4.8).
#[derive(Clone, Debug, Default)]
pub struct WlState {
    pub entry: Option<(u64, u64)>,
    pub(crate) lanes: [WlLane; 2],
    pub(crate) first_rise: bool,
    pub(crate) last_cross_t: Option<u64>,
    pub(crate) en_reported: bool,
    pub(crate) drove_dq: u32,
    /// Number of feedback samples returned.
    pub samples: u64,
}

impl WlState {
    pub fn active(&self) -> bool {
        self.entry.is_some()
    }
}

/// MPR state (§4.10).
#[derive(Clone, Debug, Default)]
pub struct MprState {
    /// Cycle at which the last MPR read burst ends (tMPRR is measured from it, §4.10.3).
    pub last_read: Option<u64>,
    pub reads: u64,
}

/// MPR predefined pattern bit of beat `k` (§4.10.3 Table 13: 0,1,0,1,0,1,0,1).
pub fn mpr_bit(k: usize) -> bool {
    k % 2 == 1
}

fn driven(p: &PinsIn, l: usize) -> bool {
    matches!((p.dqs_t.get(l as u32), p.dqs_c.get(l as u32)), (Some(a), Some(b)) if a != b)
}

impl Device {
    // ------------------------------------------------------------------ ODT

    pub(crate) fn odt_lat(&self) -> (i64, i64) {
        // ODTLon = ODTLoff = WL - 2 (§5.2 Table 16 / features.md)
        let w = self.lat.wl() - 2;
        (w, w)
    }

    fn odt_async(&self) -> bool {
        matches!(
            self.rank,
            Rank::PowerDown {
                active: false,
                slow: true,
                ..
            }
        ) || !self.mr.dll_enable()
    }

    fn odt_sched(&mut self, at: u64, ev: OdtEv) {
        self.odt.sched.entry(at).or_default().push(ev);
    }

    /// Sample ODT at a CK rising edge: tIS/tIH are checked with the other pins; here the schedule, ODTH and the pin history.
    pub(crate) fn odt_edge(&mut self, f: &CaFrame) {
        let now = self.cyc;
        let nom = self.mr.rtt_nom().unwrap_or(0);
        let enabled = nom != 0;
        let high = f.odt.level();
        self.odt.sampled_high = high == Some(true);
        // Due events: RTT_Nom turns ON at the rising edge (tAON = 0 inside +-tAON); the other transitions (turn-off tAOF, the dynamic change tADC)
        // land mid-clock (`odt_fall`, 0.5 tCK inside 0.3 .. 0.7 tCK).
        self.apply_odt_events(now, true);
        while self
            .odt
            .rd_windows
            .front()
            .is_some_and(|&(_, b, _)| b < now)
        {
            self.odt.rd_windows.pop_front();
        }
        if self.odt.nom_on || self.odt.wr_on {
            let mut bad = None;
            for w in self.odt.rd_windows.iter_mut() {
                if now >= w.0 && now <= w.1 && !w.2 {
                    w.2 = true;
                    bad = Some((w.0, w.1));
                }
            }
            if let Some((a, b)) = bad {
                self.report(
                    Rule::odt_read,
                    None,
                    format!("termination on at cycle {now} inside the read window [{a}, {b}]"),
                );
            }
        }
        let Some(h) = high else {
            if enabled {
                self.report(
                    Rule::x_cmd,
                    None,
                    "ODT is X/Z while on-die termination is enabled".into(),
                );
            }
            return;
        };
        let (lon, loff) = self.odt_lat();
        if h {
            if self.odt.high_since.is_none() {
                self.odt.high_since = Some(now);
                self.odt.min_low = now + self.tm.t("ODTH4").nck as u64;
                self.odt.low_since = None;
                if self.odt.mrs_guard_until.is_some_and(|g| now < g) && enabled {
                    self.report(
                        Rule::odt_mrs,
                        None,
                        "ODT high inside tMOD after an MRS while RTT_Nom is enabled".into(),
                    );
                }
                if enabled {
                    if !self.mr.dll_enable() {
                        self.report(
                            Rule::dll_off,
                            None,
                            "ODT asserted with the DLL off (RTT_Nom not supported)".into(),
                        );
                    } else if !self.odt_async() {
                        // Synchronous ODT needs a locked DLL (§3.4.2.4) and, after SRX, tXSDLL (Table 7 note 8).
                        if self.dll_lock.is_none_or(|l| now < l) {
                            self.report(
                                Rule::tDLLK,
                                None,
                                "ODT asserted before the DLL is locked".into(),
                            );
                        }
                        if let Some(sx) = self.srx {
                            let n = self.tm.t("tXSDLL").nck;
                            self.need(Rule::tXSDLL, Some(sx), n, None, "ODT after SRX");
                        }
                    }
                    if self.mr.dll_enable() && self.odt_async() {
                        let d = crate::timing::nck_ceil(self.tm.t("tAONPD").ps, self.tck()).max(1);
                        self.odt_sched(now + d as u64, OdtEv::NomOn);
                    } else {
                        self.odt_sched(now + lon.max(0) as u64, OdtEv::NomOn);
                    }
                }
            }
        } else {
            if self.odt.low_since.is_none() {
                self.odt.low_since = Some(now);
            }
            if self.odt.high_since.take().is_some() && enabled {
                {
                    let lim = self.odt.min_low as i64 + crate::mutation::rule_delta("ODTH");
                    if (now as i64) < lim {
                        self.report(
                            Rule::odth,
                            None,
                            format!(
                                "ODT registered low {} nCK before the minimum high time ends",
                                lim - now as i64
                            ),
                        );
                    }
                    if self.odt_async() {
                        let d = crate::timing::nck_ceil(self.tm.t("tAOFPD").ps, self.tck()).max(1);
                        self.odt_sched(now + d as u64, OdtEv::NomOff);
                    } else {
                        self.odt_sched(now + loff.max(0) as u64, OdtEv::NomOff);
                    }
                }
            }
        }
    }

    /// Apply scheduled events due at or before `cyc`; with `rising_only` the events of cycle `cyc` itself are limited to the turn-on of RTT_Nom.
    fn apply_odt_events(&mut self, cyc: u64, rising_only: bool) {
        let keys: Vec<u64> = self.odt.sched.range(..=cyc).map(|(&k, _)| k).collect();
        for k in keys {
            let evs = self.odt.sched.remove(&k).unwrap_or_default();
            let mut keep = Vec::new();
            for e in evs {
                if rising_only && k == cyc && e != OdtEv::NomOn {
                    keep.push(e);
                    continue;
                }
                match e {
                    OdtEv::NomOn => self.odt.nom_on = true,
                    OdtEv::NomOff => self.odt.nom_on = false,
                    OdtEv::WrOn => self.odt.wr_on = true,
                    OdtEv::WrOff => self.odt.wr_on = false,
                }
            }
            if !keep.is_empty() {
                self.odt.sched.insert(k, keep);
            }
        }
    }

    /// CK falling edge: the mid-clock ODT transitions of this cycle.
    pub(crate) fn odt_fall(&mut self) {
        let c = self.cyc;
        self.apply_odt_events(c, false);
    }

    /// A WR was registered: dynamic ODT (§5.3) and the ODTH8 requirement.
    pub(crate) fn odt_on_write(&mut self, bc4: bool) {
        let now = self.cyc;
        let wr = self.mr.rtt_wr().unwrap_or(0);
        if self.odt.sampled_high && self.mr.rtt_nom().unwrap_or(0) != 0 {
            // ODTH8 after a BL8 write registered with ODT high, ODTH4 after BC4 (Figure 77).
            let need = if bc4 {
                self.tm.t("ODTH4").nck
            } else {
                self.tm.t("ODTH8").nck
            };
            self.odt.min_low = self.odt.min_low.max(now + need as u64);
        }
        if wr == 0 {
            return;
        }
        if !self.mr.dll_enable() {
            self.report(
                Rule::dll_off,
                None,
                "dynamic ODT (RTT_WR) with the DLL off".into(),
            );
            return;
        }
        let (lon, loff) = self.odt_lat();
        // ODTLcnw = WL - 2; ODTLcwn4 = 4 + ODTLoff, ODTLcwn8 = 6 + ODTLoff.
        self.odt_sched(now + lon.max(0) as u64, OdtEv::WrOn);
        let cwn = if bc4 { 4 } else { 6 } + loff;
        self.odt_sched(now + cwn.max(0) as u64, OdtEv::WrOff);
    }

    /// A read was registered: the termination must be off from half a clock before the read preamble to the end of the postamble (§5.2.3);
    /// checked per cycle in `odt_edge` while the window is open.
    pub(crate) fn odt_on_read(&mut self, rl: i64, nbeats: u32) {
        let now = self.cyc;
        let first = now + (rl - 1).max(0) as u64;
        let last = now + rl as u64 + (nbeats as u64).div_ceil(2);
        self.odt.rd_windows.push_back((first, last, false));
    }

    /// Publish the effective termination and drive the write-leveling feedback (called after every evaluation).
    pub(crate) fn update_rtt_out(&mut self) {
        let nom = self.mr.rtt_nom().unwrap_or(0);
        let wr = self.mr.rtt_wr().unwrap_or(0);
        let r = self.odt.effective(nom, wr) as u16;
        let wl = self.mr.write_leveling();
        // Write leveling terminates DQS only (Table 9): the DQ lanes carry feedback instead.
        let lanes = self.cfg.width.lanes();
        for l in 0..2 {
            self.out.rtt_dq[l] = if l < lanes && !wl { r } else { 0 };
            self.out.rtt_dqs[l] = if l < lanes { r } else { 0 };
        }
        let x8_tdqs = self.cfg.width == Width::X8 && self.mr.tdqs();
        self.out.tdqs_on = x8_tdqs;
        self.out.rtt_tdqs = if x8_tdqs { r } else { 0 };
        self.drive_wl();
    }

    // ------------------------------------------------------------------ write leveling

    pub(crate) fn wl_mrs(&mut self, old: u32, new: u32) {
        let (a, b) = ((old >> 7) & 1, (new >> 7) & 1);
        if a == 0 && b == 1 {
            self.wl = WlState {
                entry: Some((self.cyc, self.t)),
                ..WlState::default()
            };
        } else if a == 1 && b == 0 {
            self.wl = WlState {
                drove_dq: self.wl.drove_dq,
                ..WlState::default()
            };
        }
    }

    fn frac_lt(&self, ps: i64, micro: i64) -> bool {
        ps * 1_000_000 < micro * self.tck_ps
    }

    /// A CK crossing: close a pending tWLH check.
    pub(crate) fn wl_ck_crossing(&mut self, _rising: bool) {
        let t = self.t;
        self.wl.last_cross_t = Some(t);
        if self.wl.entry.is_none() {
            return;
        }
        let tlh = self.tm.t("tWLH").ps + crate::mutation::rule_delta("tWLH");
        for l in 0..2 {
            if let Some(td) = self.wl.lanes[l].pending.take()
                && ((t - td) as i64) < tlh
            {
                self.wl.lanes[l].val = None;
                self.report(Rule::tWLH, None, format!("CK crosses {} ps after the DQS rising edge of lane {l} < tWLH: the sample is X", t - td));
            }
        }
    }

    /// DQS drive start (tWLDQSEN) and levels, from every input change.
    pub(crate) fn wl_input(&mut self, prev: &PinsIn) {
        let Some((_, t0)) = self.wl.entry else { return };
        let p = self.pins;
        let t = self.t;
        for l in 0..self.cfg.width.lanes() {
            let now = driven(&p, l);
            let was = driven(prev, l);
            let lvl = if now { p.dqs_t.get(l as u32) } else { None };
            if lvl != self.wl.lanes[l].level {
                self.wl.lanes[l].prev_since = self.wl.lanes[l].since;
                self.wl.lanes[l].since = t;
                self.wl.lanes[l].level = lvl;
            }
            if now && !was && !self.wl.en_reported {
                let need = self.tm.t("tWLDQSEN").nck as u64 * self.tck_ps as u64;
                let rule_nck = crate::mutation::rule_delta("tWLDQSEN");
                let need = (need as i64 + rule_nck * self.tck_ps) as u64;
                if t < t0 + need {
                    self.wl.en_reported = true;
                    self.report(Rule::tWLDQSEN, None, format!("DQS lane {l} driven {} ps after the write-leveling MRS < tWLDQSEN {need} ps", t - t0));
                }
            }
            self.wl.lanes[l].driven = now;
        }
    }

    pub(crate) fn wl_dqs_edge(&mut self, lane: usize, rising: bool) {
        let Some((_, t0)) = self.wl.entry else { return };
        if lane > 1 {
            return;
        }
        let t = self.t;
        let held = t - self.wl.lanes[lane].prev_since;
        let (rule, name) = if rising {
            (Rule::tDQSL, "tDQSL")
        } else {
            (Rule::tDQSH, "tDQSH")
        };
        if let (Some(m), _) = self.tm.frac(name)
            && self.frac_lt(held as i64, m)
        {
            self.report(
                rule,
                None,
                format!(
                    "write-leveling DQS lane {lane} {} for {held} ps < {name} min",
                    if rising { "low" } else { "high" }
                ),
            );
        }
        if !rising {
            return;
        }
        if !self.wl.first_rise {
            self.wl.first_rise = true;
            let need = (self.tm.t("tWLMRD").nck + crate::mutation::rule_delta("tWLMRD")) as u64
                * self.tck_ps as u64;
            if t < t0 + need {
                self.report(Rule::tWLMRD, None, format!("first DQS rising edge {} ps after the write-leveling MRS < tWLMRD {need} ps", t - t0));
            }
        }
        let ck = match (self.pins.ck_t.level(), self.pins.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        let mut val = ck;
        let tls = self.tm.t("tWLS").ps + crate::mutation::rule_delta("tWLS");
        if let Some(c) = self.wl.last_cross_t
            && ((t - c) as i64) < tls
        {
            val = None;
            self.report(
                Rule::tWLS,
                None,
                format!(
                    "DQS lane {lane} rises {} ps after the CK crossing < tWLS: the sample is X",
                    t - c
                ),
            );
        }
        self.wl.lanes[lane].val = val;
        self.wl.lanes[lane].pending = Some(t);
        self.wl.samples += 1;
    }

    fn drive_wl(&mut self) {
        let width = self.cfg.width;
        if self.wl.entry.is_some() && !self.mr.qoff() {
            for l in 0..width.lanes() {
                let m = self.lane_dq_mask(l);
                let (v, u) = match self.wl.lanes[l].val {
                    Some(true) => (m, 0),
                    Some(false) => (0, 0),
                    None => (0, m),
                };
                self.out.dq = Bits::new((self.out.dq.val & !m) | v, (self.out.dq.unk & !m) | u);
                self.out.dq_oe |= m;
                self.wl.drove_dq |= m;
            }
        } else if self.wl.drove_dq != 0 {
            self.out.dq_oe &= !self.wl.drove_dq;
            self.wl.drove_dq = 0;
        }
    }

    /// MPR read data for one beat (the same bit on every DQ; locations 1-3 are RFU and read X).
    pub(crate) fn mpr_word(&self, loc: u32, beat: usize) -> Bits {
        let m = self.dq_mask();
        if loc != 0 {
            return Bits { val: 0, unk: m };
        }
        Bits::known(if mpr_bit(beat) { m } else { 0 })
    }
}
