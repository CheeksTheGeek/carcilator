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
pub const NOMINAL_TAOF_PS: i64 = 0;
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
    /// Minimum ODT-high length (nCK) required for the current high pulse (ODTH4 / ODTH8).
    pub need_high: i64,
    /// RTT_Nom (from the ODT pin) is on.
    pub nom_on: bool,
    /// RTT_WR (dynamic ODT) is on.
    pub wr_on: bool,
    pub(crate) sched: BTreeMap<u64, Vec<OdtEv>>,
    /// Sampled ODT of the current CK edge (for the write that is registered at it).
    pub sampled_high: bool,
    /// Read windows (first, last cycle) in which the termination must be off.
    pub(crate) rd_windows: VecDeque<(u64, u64)>,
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
    /// Cycle of the last MPR read (tMPRR).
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
        matches!(self.rank, Rank::PowerDown { active: false, slow: true, .. }) || !self.mr.dll_enable()
    }

    fn odt_sched(&mut self, at: u64, ev: OdtEv) {
        self.odt.sched.entry(at).or_default().push(ev);
        if matches!(ev, OdtEv::NomOn | OdtEv::WrOn) && self.mr.rtt_nom().unwrap_or(0) + self.mr.rtt_wr().unwrap_or(0) != 0 {
            let windows: Vec<(u64, u64)> = self.odt.rd_windows.iter().copied().collect();
            if windows.iter().any(|&(a, b)| at >= a && at <= b) {
                self.report(Rule::odt_read, None, format!("RTT turns on at cycle {at} inside a read window"));
            }
        }
    }

    /// Sample ODT at a CK rising edge: tIS/tIH are checked with the other pins; here the schedule, ODTH and the pin history.
    pub(crate) fn odt_edge(&mut self, f: &CaFrame) {
        let now = self.cyc;
        let nom = self.mr.rtt_nom().unwrap_or(0);
        let enabled = nom != 0;
        let high = f.odt.level();
        self.odt.sampled_high = high == Some(true);
        // Apply due events.
        while let Some((&c, _)) = self.odt.sched.first_key_value() {
            if c > now {
                break;
            }
            let evs = self.odt.sched.remove(&c).unwrap_or_default();
            for e in evs {
                match e {
                    OdtEv::NomOn => self.odt.nom_on = true,
                    OdtEv::NomOff => self.odt.nom_on = false,
                    OdtEv::WrOn => self.odt.wr_on = true,
                    OdtEv::WrOff => self.odt.wr_on = false,
                }
            }
        }
        while self.odt.rd_windows.front().is_some_and(|&(_, b)| b < now) {
            self.odt.rd_windows.pop_front();
        }
        let Some(h) = high else {
            if enabled {
                self.report(Rule::x_cmd, None, "ODT is X/Z while on-die termination is enabled".into());
            }
            return;
        };
        let (lon, loff) = self.odt_lat();
        if h {
            if self.odt.high_since.is_none() {
                self.odt.high_since = Some(now);
                self.odt.need_high = self.tm.t("ODTH4").nck;
                self.odt.low_since = None;
                if self.odt.mrs_guard_until.is_some_and(|g| now < g) && enabled {
                    self.report(Rule::odt_mrs, None, "ODT high inside tMOD after an MRS while RTT_Nom is enabled".into());
                }
                if enabled {
                    if !self.mr.dll_enable() {
                        self.report(Rule::dll_off, None, "ODT asserted with the DLL off (RTT_Nom not supported)".into());
                    } else if self.odt_async() {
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
            if let Some(hs) = self.odt.high_since.take() {
                let need = self.odt.need_high;
                if enabled {
                    self.need(Rule::odth, Some(hs), need, None, "ODT high pulse");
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

    /// A WR was registered: dynamic ODT (§5.3) and the ODTH8 requirement.
    pub(crate) fn odt_on_write(&mut self, bc4: bool) {
        let now = self.cyc;
        let wr = self.mr.rtt_wr().unwrap_or(0);
        if self.odt.sampled_high && self.mr.rtt_nom().unwrap_or(0) != 0 {
            // ODTH8 after a BL8 write registered with ODT high, ODTH4 after BC4 (Figure 77).
            let need = if bc4 { self.tm.t("ODTH4").nck } else { self.tm.t("ODTH8").nck };
            self.odt.need_high = self.odt.need_high.max(need);
        }
        if wr == 0 {
            return;
        }
        if !self.mr.dll_enable() {
            self.report(Rule::dll_off, None, "dynamic ODT (RTT_WR) with the DLL off".into());
            return;
        }
        let (lon, loff) = self.odt_lat();
        // ODTLcnw = WL - 2; ODTLcwn4 = 4 + ODTLoff, ODTLcwn8 = 6 + ODTLoff.
        self.odt_sched(now + lon.max(0) as u64, OdtEv::WrOn);
        let cwn = if bc4 { 4 } else { 6 } + loff;
        self.odt_sched(now + cwn.max(0) as u64, OdtEv::WrOff);
    }

    /// A read was registered: the termination must be off from half a clock before the read preamble to the end of the postamble (§5.2.3).
    pub(crate) fn odt_on_read(&mut self, rl: i64, nbeats: u32) {
        let now = self.cyc;
        let first = now + (rl - 1).max(0) as u64;
        let last = now + rl as u64 + (nbeats as u64).div_ceil(2);
        if self.mr.rtt_nom().unwrap_or(0) + self.mr.rtt_wr().unwrap_or(0) != 0 {
            let eff_on = |s: &Self, c: u64| -> bool {
                let mut nom = s.odt.nom_on;
                let mut wr = s.odt.wr_on;
                for (&k, evs) in s.odt.sched.range(..=c) {
                    let _ = k;
                    for e in evs {
                        match e {
                            OdtEv::NomOn => nom = true,
                            OdtEv::NomOff => nom = false,
                            OdtEv::WrOn => wr = true,
                            OdtEv::WrOff => wr = false,
                        }
                    }
                }
                nom || wr
            };
            let mut bad = None;
            for c in first..=last {
                if eff_on(self, c) {
                    bad = Some(c);
                    break;
                }
            }
            if let Some(c) = bad {
                self.report(Rule::odt_read, None, format!("termination on at cycle {c} inside the read window [{first}, {last}]"));
            }
        }
        self.odt.rd_windows.push_back((first, last));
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
            self.wl = WlState { entry: Some((self.cyc, self.t)), ..WlState::default() };
        } else if a == 1 && b == 0 {
            self.wl = WlState { drove_dq: self.wl.drove_dq, ..WlState::default() };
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
        let (tlh, _) = self.tm.frac("tWLH");
        for l in 0..2 {
            if let Some(td) = self.wl.lanes[l].pending.take()
                && let Some(m) = tlh
                && self.frac_lt((t - td) as i64, m)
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
        let (rule, name) = if rising { (Rule::tDQSL, "tDQSL") } else { (Rule::tDQSH, "tDQSH") };
        if let (Some(m), _) = self.tm.frac(name)
            && self.frac_lt(held as i64, m)
        {
            self.report(rule, None, format!("write-leveling DQS lane {lane} {} for {held} ps < {name} min", if rising { "low" } else { "high" }));
        }
        if !rising {
            return;
        }
        if !self.wl.first_rise {
            self.wl.first_rise = true;
            let need = (self.tm.t("tWLMRD").nck + crate::mutation::rule_delta("tWLMRD")) as u64 * self.tck_ps as u64;
            if t < t0 + need {
                self.report(Rule::tWLMRD, None, format!("first DQS rising edge {} ps after the write-leveling MRS < tWLMRD {need} ps", t - t0));
            }
        }
        let ck = match (self.pins.ck_t.level(), self.pins.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        let mut val = ck;
        if let (Some(m), Some(c)) = (self.tm.frac("tWLS").0, self.wl.last_cross_t)
            && self.frac_lt((t - c) as i64, m)
        {
            val = None;
            self.report(Rule::tWLS, None, format!("DQS lane {lane} rises {} ps after the CK crossing < tWLS: the sample is X", t - c));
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
