// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The HDMI 2.0 TMDS link checker ([`Link20`]): it judges what a Source does to a 2.0 Sink over the TMDS pins and the DDC / SCDC bus, and what the Sink's SCDC answers.
//!
//! Inputs (all with the simulation time in ps): the raw TMDS characters ([`Link20::chars`], descrambled by [`Descr`] and then judged by the 1.4 [`Checker`]), the TMDS clock
//! pin edges ([`Link20::clock_edge`]: the measured period and the TMDS_Bit_Clock_Ratio give the character rate, 6.1.3.2), the SCDC reads and writes ([`Link20::scdc_write`] /
//! [`Link20::scdc_read`]), Hot Plug Detect and +5 V ([`Link20::hpd`], [`Link20::p5v`]), the DDC bus levels with the sink's SDA pull ([`Link20::bus`], the Read Request rules) and
//! the sink's own events ([`Link20::sink_raise`], [`Link20::ced_error`], [`Link20::status_change`]) that tell the checker what the sink register file must reflect.
//! Reports are [`V20`] items (rule id, time, message); the 1.4 rules the descrambled stream violates are included under their `HDMI-*` ids.

use crate::checker::{CheckCfg, Checker};
use crate::descr::{DFault, Descr};
use crate::hf_vsdb::HfVsdb;
use crate::mutation::{enabled, lim};
use crate::rev::Rev;
use crate::scdc::{off, upd};
use crate::tmds;
use crate::stream::Triple;
use crate::{MS, Ps, US};
use std::collections::BTreeSet;

/// One report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V20 {
    pub id: &'static str,
    pub t: Ps,
    pub msg: String,
}

#[derive(Clone, Debug)]
pub struct Cfg20 {
    /// Configuration of the 1.4 checker the descrambled stream goes through (its `rev` is forced to 2.0).
    pub inner: CheckCfg,
    /// The sink's HF-VSDB as the source read it (`None`: no HF-VSDB: SCDC_Present = 0).
    pub hf: Option<HfVsdb>,
    /// Test equipment may set FLT_no_retrain.
    pub test_equipment: bool,
    /// The stream carries YCbCr 4:2:0 (what the source was configured to send), its colour depth in bits (24, 30, 36, 48) and whether the video format is interlaced.
    pub sends_420: bool,
    pub depth_bits: u32,
    pub interlaced: bool,
    /// The pixel clock of the video format (overrides the one derived from the measured character rate: the 4:2:0 rule HDMI2-Y1).
    pub pixel_clock_hz: Option<u64>,
    /// Video is active from this time on (the polling rule S7 and the field rule R7 apply from then); `None`: from the first character.
    pub video_from: Option<Ps>,
}

impl Cfg20 {
    pub fn new(tmds_hz: u64) -> Cfg20 {
        let mut inner = CheckCfg::new(tmds_hz);
        inner.rev = Rev::V20;
        Cfg20 { inner, hf: Some(HfVsdb::scdc()), test_equipment: false, sends_420: false, depth_bits: 24, interlaced: false, pixel_clock_hz: None, video_from: None }
    }
}

#[derive(Debug)]
pub struct Link20 {
    pub cfg: Cfg20,
    pub descr: Descr,
    pub inner: Checker,
    pub reports: Vec<V20>,
    // shadow of the SCDC registers the source wrote
    scr_en: bool,
    ratio40: bool,
    rr_en: bool,
    frl4: bool,
    p5v: bool,
    // scrambling
    t_enable: Option<Ps>,
    start_reported: bool,
    last_activity: Option<Ps>,
    sscp_seen: usize,
    sscp_in_field: usize,
    last_vs: Option<bool>,
    vs_edges: Vec<Ps>,
    chars_seen: u64,
    /// After a descrambler fault the 1.4 checker restarts at the first control period that follows the next period (defined here): 0 open, 1 waiting for a non-control character, 2 waiting for the control period after it.
    gate: u8,
    t0: Option<Ps>,
    // clock
    last_edge: Option<Ps>,
    pending_ratio_write: Option<Ps>,
    pub char_rate_hz: Option<u64>,
    reported_rate: BTreeSet<&'static str>,
    // SCDC bookkeeping
    last_flags_read: Option<Ps>,
    pending_wb: u8,
    cleared: Vec<(Ps, u8)>,
    sink_sets: Vec<(Ps, u8)>,
    expects: Vec<(u8, Ps, &'static str)>,
    hpd_low_since: Option<Ps>,
    reset_cause: Option<&'static str>,
    dirty: BTreeSet<u8>,
    ced_block: [Option<u8>; 11],
    ced_expect_zero: bool,
    status_reads: Vec<(Ps, u8)>,
    // read request
    free_since: Option<Ps>,
    last_scl: bool,
    last_sink_lo: bool,
    rr_start: Option<Ps>,
    rr_scl_fall: Option<Ps>,
    timed_out_at: Option<Ps>,
    /// HDMI2-Q3 has been reported for the request in progress (the sink still holds SDA after the 1 ms time-out)
    rr_overrun: bool,
    new_flag_since_timeout: bool,
    test_rr: Option<(Ps, u8)>,
    raise_pending: Option<Ps>,
}

impl Link20 {
    pub fn new(cfg: Cfg20) -> Link20 {
        let mut ic = cfg.inner.clone();
        ic.rev = Rev::V20;
        Link20 {
            descr: Descr::new(),
            inner: Checker::new(ic),
            cfg,
            reports: Vec::new(),
            scr_en: false,
            ratio40: false,
            rr_en: false,
            frl4: false,
            p5v: true,
            t_enable: None,
            start_reported: false,
            last_activity: None,
            sscp_seen: 0,
            sscp_in_field: 0,
            last_vs: None,
            vs_edges: Vec::new(),
            chars_seen: 0,
            gate: 0,
            t0: None,
            last_edge: None,
            pending_ratio_write: None,
            char_rate_hz: None,
            reported_rate: BTreeSet::new(),
            last_flags_read: None,
            pending_wb: 0,
            cleared: Vec::new(),
            sink_sets: Vec::new(),
            expects: Vec::new(),
            hpd_low_since: None,
            reset_cause: None,
            dirty: BTreeSet::new(),
            ced_block: [None; 11],
            ced_expect_zero: false,
            status_reads: Vec::new(),
            free_since: None,
            last_scl: true,
            last_sink_lo: false,
            rr_start: None,
            rr_scl_fall: None,
            timed_out_at: None,
            rr_overrun: false,
            new_flag_since_timeout: false,
            test_rr: None,
            raise_pending: None,
        }
    }

    /// The sorted distinct rule ids reported so far (2.x rules and the 1.4 rules of the descrambled stream).
    pub fn ids(&self) -> Vec<String> {
        let mut s: BTreeSet<String> = self.reports.iter().map(|r| r.id.to_string()).collect();
        for v in &self.inner.violations {
            s.insert(v.rule.id().to_string());
        }
        s.into_iter().collect()
    }

    fn flag(&mut self, id: &'static str, t: Ps, msg: String) {
        if enabled(id) {
            self.reports.push(V20 { id, t, msg });
        }
    }

    /// R13 for the ratio write `w`, seen at `t`. Attribution (defined here, one defect one rule): when the same write also enabled scrambling, the clock outage is the
    /// only defect; the scrambled video that cannot start while the clock is off is its consequence, so R4 is not reported for that write.
    fn ratio_resume_late(&mut self, w: Ps, t: Ps, msg: String) {
        self.flag("HDMI2-R13", t, msg);
        if self.t_enable.is_some_and(|te| w >= te) {
            self.start_reported = true;
        }
    }

    fn scdc_present(&self) -> bool {
        self.cfg.hf.as_ref().is_some_and(|h| h.scdc_present)
    }

    pub fn last_activity(&self) -> Option<Ps> {
        self.last_activity
    }

    pub fn field_period(&self) -> Option<Ps> {
        self.field_ps()
    }

    fn field_ps(&self) -> Option<Ps> {
        let n = self.vs_edges.len();
        if n >= 2 { Some(self.vs_edges[n - 1] - self.vs_edges[n - 2]) } else { None }
    }

    // ---- TMDS characters -------------------------------------------------------------------------------------------------------------------------------------

    /// One character triple at time `t` (the character clock).
    pub fn chars(&mut self, t: Ps, raw: Triple) -> Vec<Triple> {
        let mut canon = Vec::new();
        self.t0.get_or_insert(t);
        self.chars_seen += 1;
        let outs = self.descr.step(t, raw);
        // descrambler faults -> rules
        let faults: Vec<(Ps, DFault)> = self.descr.faults.drain(..).collect();
        for (ft, f) in faults {
            let id = match f {
                DFault::ScrambledWhileOff => "HDMI2-R3",
                DFault::SscpLength { .. } => "HDMI2-R5",
                DFault::SscpChannels => "HDMI2-R6",
                DFault::ControlLane { .. } => "HDMI2-R8",
                DFault::Toggle { .. } => "HDMI2-R9",
                DFault::VideoBalance { .. } => "HDMI2-R10",
                DFault::Desync => "HDMI2-R11",
            };
            if id == "HDMI2-R5" {
                // a short unscrambled run is an attempt at an SSCP: the field is not reported again as having none (defined here: one defect, one rule)
                self.sscp_in_field += 1;
            }
            self.flag(id, ft, format!("{f:?}"));
        }
        if self.descr.sscps.len() > self.sscp_seen {
            self.sscp_in_field += self.descr.sscps.len() - self.sscp_seen;
            self.sscp_seen = self.descr.sscps.len();
            self.last_activity = Some(t);
        }
        if let Some(ft) = self.descr.first_scrambled
            && let Some(te) = self.t_enable
                && !self.start_reported && ft > te + lim("V20.scr_start_ps", 100 * MS as i64) as u64 {
                    self.start_reported = true;
                    self.flag("HDMI2-R4", ft, format!("scrambled video {} ps after Scrambling_Enable", ft - te));
                }
        if raw.iter().all(|c| crate::scramble::scv_of(*c).is_some()) {
            self.last_activity = Some(t);
        }
        for o in outs {
            if o.valid {
                canon.push(o.tri);
            }
            if o.restart {
                self.gate = 1;
            }
            if self.gate != 0 && o.valid {
                let is_ctl = control_syncs(o.tri).is_some() && o.tri.iter().all(|c| tmds::decode_control(*c).is_some());
                if self.gate == 1 && !is_ctl {
                    self.gate = 2;
                } else if self.gate == 2 && is_ctl {
                    self.gate = 0;
                    self.inner = Checker::new({
                        let mut c = self.cfg.inner.clone();
                        c.rev = Rev::V20;
                        c
                    });
                }
                if self.gate != 0 {
                    continue;
                }
            }
            // field boundary: the active edge of VSYNC in the canonical control characters (also while the stream is unusable: the LFSRs stay in step after most defects)
            if let Some((_, vs)) = control_syncs(o.tri) {
                let active = if self.cfg.inner.vs_active_high { vs } else { !vs };
                if self.last_vs == Some(!active) && active {
                    self.field_boundary(o.t);
                }
                self.last_vs = Some(active);
            }
            if o.valid {
                self.inner.step(o.t, o.tri);
            }
        }
        canon
    }

    fn field_boundary(&mut self, t: Ps) {
        self.vs_edges.push(t);
        let active_video = self.cfg.video_from.is_none_or(|v| t >= v);
        if self.descr.scrambled && self.descr.usable() && self.sscp_seen > 0 && self.sscp_in_field == 0 && self.vs_edges.len() > 2 && active_video {
            self.flag("HDMI2-R7", t, "no SSCP in the field".into());
        }
        self.sscp_in_field = 0;
    }

    // ---- clock -----------------------------------------------------------------------------------------------------------------------------------------------

    /// A rising edge of the TMDS clock pin at time `t`.
    pub fn clock_edge(&mut self, t: Ps) {
        if let Some(w) = self.pending_ratio_write {
            let gap = t - w;
            if gap < lim("V20.ratio_resume_min_ps", MS as i64) as u64 {
                self.flag("HDMI2-R12", t, format!("clock resumed {gap} ps after the ratio write"));
            } else if gap > lim("V20.ratio_resume_max_ps", 100 * MS as i64) as u64 {
                self.ratio_resume_late(w, t, format!("clock resumed {gap} ps after the ratio write"));
            }
            self.pending_ratio_write = None;
            self.last_edge = Some(t);
            return;
        }
        if let Some(le) = self.last_edge {
            let period = t - le;
            if period < MS {
                let k: u128 = if self.ratio40 { 4 } else { 1 };
                let limit = u128::from(lim("V20.char_rate_limit_hz", 340_000_000) as u64);
                let above = k * 1_000_000_000_000u128 > limit * u128::from(period);
                self.char_rate_hz = Some((k * 1_000_000_000_000u128 / u128::from(period.max(1))) as u64);
                if above && !self.scr_en && self.reported_rate.insert("HDMI2-R1") {
                    self.flag("HDMI2-R1", t, format!("character rate {:?} Hz without Scrambling_Enable", self.char_rate_hz));
                }
                if above != self.ratio40 && self.reported_rate.insert("HDMI2-R2") {
                    self.flag("HDMI2-R2", t, format!("ratio 1/{} at character rate {:?} Hz", if self.ratio40 { 40 } else { 10 }, self.char_rate_hz));
                }
            }
        }
        self.last_edge = Some(t);
    }

    // ---- SCDC ------------------------------------------------------------------------------------------------------------------------------------------------

    pub fn scdc_write(&mut self, t: Ps, o: u8, v: u8) {
        if !self.scdc_present() {
            self.flag("HDMI2-S1", t, format!("write of offset {o:#04x} without SCDC_Present"));
        }
        self.dirty.insert(o);
        match o {
            off::SOURCE_VERSION if v != 1 => self.flag("HDMI2-S3", t, format!("Source_Version {v}")),
            off::UPDATE_0 => {
                self.cleared.push((t, v));
                self.pending_wb &= !v;
                self.expects.retain(|e| e.0 & v == 0 || e.1 > t);
            }
            off::TMDS_CONFIG => {
                let en = v & 1 != 0;
                let ratio = v & 2 != 0;
                if en && !self.scr_en {
                    self.t_enable = Some(t);
                    self.start_reported = false;
                }
                if !en {
                    self.t_enable = None;
                }
                self.descr.set_enabled(en);
                if ratio != self.ratio40 {
                    self.pending_ratio_write = Some(t);
                    self.last_edge = None;
                }
                self.scr_en = en;
                self.ratio40 = ratio;
                self.reported_rate.clear();
            }
            off::CONFIG_0 => {
                if v & 1 != 0 && !self.cfg.hf.as_ref().is_some_and(|h| h.rr_capable) {
                    self.flag("HDMI2-S15", t, "RR_Enable without RR_Capable".into());
                }
                if v & 2 != 0 && !self.cfg.test_equipment {
                    self.flag("HDMI2-S16", t, "FLT_no_retrain set by a Source".into());
                }
                self.rr_en = v & 1 != 0;
            }
            off::CONFIG_1 => self.frl4 = v & 0xF >= 3,
            off::TEST_READ_REQUEST
                if v & 0x80 != 0 => {
                    self.test_rr = Some((t, v & 0x7F));
                }
            _ => {}
        }
    }

    pub fn scdc_read(&mut self, t: Ps, o: u8, v: u8) {
        if !self.scdc_present() {
            self.flag("HDMI2-S1", t, format!("read of offset {o:#04x} without SCDC_Present"));
        }
        let defined = matches!(o, 0x01 | 0x02 | 0x10 | 0x11 | 0x20 | 0x21 | 0x30 | 0x31 | 0x35 | 0x40..=0x42 | 0x50..=0x5A | 0xC0 | 0xD0..=0xFF);
        if !defined && v != 0 {
            self.flag("HDMI2-S4", t, format!("reserved offset {o:#04x} reads {v:#04x}"));
        }
        if matches!(o, off::SOURCE_VERSION | off::TMDS_CONFIG | off::CONFIG_0 | off::CONFIG_1 | off::TEST_READ_REQUEST) && !self.dirty.contains(&o) && v != 0 {
            let id = if self.reset_cause == Some("hpd") && o == off::SOURCE_VERSION { "HDMI2-S5" } else if self.reset_cause == Some("5v") { "HDMI2-S10" } else { "HDMI2-S9" };
            if self.reset_cause.is_some() {
                self.flag(id, t, format!("offset {o:#04x} reads {v:#04x} after the reset"));
            }
        }
        match o {
            off::SINK_VERSION if v != 1 => self.flag("HDMI2-S2", t, format!("Sink_Version {v}")),
            off::UPDATE_0 => {
                if self.pending_wb != 0 {
                    self.flag("HDMI2-S8", t, "update flags read again without writing the previous value back".into());
                    self.pending_wb = 0;
                }
                // a bit read set after a clear of it: the sink must have raised it since
                let mut stuck = 0u8;
                for (tc, m) in self.cleared.clone() {
                    let raised = self.sink_sets.iter().any(|(ts, sm)| *ts >= tc && sm & m & v != 0);
                    if v & m != 0 && !raised {
                        stuck |= v & m;
                        self.flag("HDMI2-S6", t, format!("flag {:#04x} still set after the write of {m:#04x} at {tc}", v & m));
                    }
                }
                self.cleared.clear();
                let mut done = Vec::new();
                for e in self.expects.clone() {
                    if v & e.0 == 0 && t >= e.1 {
                        self.flag(e.2, t, format!("update flag {:#04x} not set since {}", e.0, e.1));
                        done.push(e);
                    } else if v & e.0 != 0 {
                        done.push(e);
                    }
                }
                self.expects.retain(|e| !done.contains(e));
                self.pending_wb |= v & !stuck;
                self.last_flags_read = Some(t);
                self.raise_pending = None;
            }
            off::SCRAMBLER_STATUS => self.status_read(t, v),
            0x50..=0x5A => {
                self.ced_block[(o - 0x50) as usize] = Some(v);
                if o == 0x56 && self.ced_block[..7].iter().all(Option::is_some) && !self.frl4 {
                    self.ced_sum(t, 7);
                }
                if o == 0x58 && self.frl4 && self.ced_block[..9].iter().all(Option::is_some) {
                    self.ced_sum(t, 9);
                }
                let high = matches!(o, 0x51 | 0x53 | 0x55 | 0x58 | 0x5A);
                let count = matches!(o, 0x50..=0x55 | 0x57..=0x5A);
                if count && self.ced_expect_zero && (if high { v & 0x7F } else { v }) != 0 {
                    self.flag("HDMI2-S12", t, format!("counter {o:#04x} not cleared by the previous read"));
                }
            }
            _ => {}
        }
    }

    fn ced_sum(&mut self, t: Ps, n: usize) {
        let sum = self.ced_block[..n].iter().fold(0u8, |a, b| a.wrapping_add(b.unwrap()));
        if sum != 0 {
            self.flag("HDMI2-S11", t, format!("CED registers sum to {sum:#04x}"));
        }
        let nonzero = self.ced_block[..n].iter().enumerate().any(|(i, b)| i != 6 && b.unwrap() & 0x7F != 0);
        self.ced_expect_zero = nonzero;
    }

    /// End of an SCDC I2C transaction (STOP).
    pub fn scdc_stop(&mut self, _t: Ps) {
        self.ced_block = [None; 11];
    }

    fn status_read(&mut self, t: Ps, v: u8) {
        self.status_reads.push((t, v));
        let scrambled_codes = self.descr.first_scrambled.is_some_and(|f| f <= t);
        if v & 1 != 0 && !self.scr_en {
            self.flag("HDMI2-R17", t, "TMDS_Scrambler_Status set while Scrambling_Enable is 0".into());
        } else if v & 1 != 0 && !scrambled_codes {
            self.flag("HDMI2-R14", t, "TMDS_Scrambler_Status set before scrambled control codes".into());
        } else if v & 1 == 0 && self.scr_en && scrambled_codes && self.sscp_seen >= 2 && self.active_recent(t) {
            self.flag("HDMI2-R15", t, "TMDS_Scrambler_Status clear after two SSCPs".into());
        } else if v & 1 != 0
            && let (Some(la), Some(fp)) = (self.last_activity, self.field_ps())
                && t > la + 2 * fp {
                    self.flag("HDMI2-R16", t, "TMDS_Scrambler_Status still set two fields after the last scrambled codes".into());
                }
    }

    fn active_recent(&self, t: Ps) -> bool {
        match (self.last_activity, self.field_ps()) {
            (Some(la), Some(fp)) => t <= la + 2 * fp,
            (Some(_), None) => true,
            _ => false,
        }
    }

    // ---- sink events -----------------------------------------------------------------------------------------------------------------------------------------

    /// The sink raised update flags `mask` at `t` (a 0 to 1 transition).
    pub fn sink_raise(&mut self, t: Ps, mask: u8) {
        self.sink_sets.push((t, mask));
        if self.rr_en && self.p5v {
            self.raise_pending.get_or_insert(t);
        }
        self.new_flag_since_timeout = true;
    }

    /// A character error was counted on `lane` (`n_in_window`: the sink's count of errors in the last second after this one): CED_Update must be visible.
    pub fn ced_error(&mut self, t: Ps, n_in_window: usize) {
        self.ced_expect_zero = false;
        if n_in_window > lim("V20.ced_threshold", 4) as usize && !self.expects.iter().any(|e| e.2 == "HDMI2-S13") {
            self.expects.push((upd::CED_UPDATE, t, "HDMI2-S13"));
        }
    }

    /// Offset 0x40 changed at `t`: Status_Update must be visible.
    pub fn status_change(&mut self, t: Ps) {
        if !self.expects.iter().any(|e| e.2 == "HDMI2-S14") {
            self.expects.push((upd::STATUS_UPDATE, t, "HDMI2-S14"));
        }
    }

    pub fn hpd(&mut self, t: Ps, level: bool) {
        if !level {
            self.hpd_low_since.get_or_insert(t);
        } else {
            if let Some(s) = self.hpd_low_since
                && t >= s + lim("V20.hpd_reset_ps", 100 * MS as i64) as u64 {
                    self.reset_cause = Some("hpd");
                    self.dirty.clear();
                }
            self.hpd_low_since = None;
        }
    }

    pub fn p5v(&mut self, t: Ps, on: bool) {
        let _ = t;
        if self.p5v && !on {
            self.reset_cause = Some("5v");
            self.dirty.clear();
            self.rr_en = false;
            self.scr_en = false;
            self.descr.set_enabled(false);
        }
        self.p5v = on;
    }

    // ---- time and the DDC bus --------------------------------------------------------------------------------------------------------------------------------

    /// Advance time without an event: pending timers (start of scrambling, polling, request timers).
    pub fn tick(&mut self, t: Ps) {
        // R13 is judged first: a clock outage that overruns its own limit is one defect, whose consequence (no video in the R4 window) is not a second one
        if let Some(w) = self.pending_ratio_write
            && t > w + lim("V20.ratio_resume_max_ps", 100 * MS as i64) as u64 {
                self.pending_ratio_write = None;
                self.ratio_resume_late(w, t, "clock not resumed within 100 ms of the ratio write".into());
            }
        if let (Some(te), None) = (self.t_enable, self.descr.first_scrambled)
            && !self.start_reported && self.chars_seen > 0 && t > te + lim("V20.scr_start_ps", 100 * MS as i64) as u64 {
                self.start_reported = true;
                self.flag("HDMI2-R4", t, "no scrambled video within 100 ms of Scrambling_Enable".into());
            }
        if !self.rr_en {
            let from = self.cfg.video_from.or(self.t0);
            if let Some(f) = from {
                let last = self.last_flags_read.unwrap_or(f).max(f);
                if t > last + lim("V20.poll_ps", 250 * MS as i64) as u64 && self.chars_seen > 0 && self.scdc_present() {
                    self.flag("HDMI2-S7", t, format!("update flags not read for {} ps", t - last));
                    self.last_flags_read = Some(t);
                }
            }
        }
        if let Some((tw, d)) = self.test_rr {
            let delay = u64::from(d) * MS;
            let late = tw + delay + (MS).max(delay / 5);
            if t > late && self.rr_start.is_none() {
                self.flag("HDMI2-Q7", t, "no test Read Request in the window".into());
                self.test_rr = None;
            }
        }
        if let Some(r) = self.raise_pending
            && t > r + lim("V20.rr_request_ps", 20 * MS as i64) as u64 && self.rr_start.is_none() && self.rr_en {
                self.flag("HDMI2-Q8", t, "update flag raised but no Read Request".into());
                self.raise_pending = None;
            }
        if self.rr_start.is_some() && !self.last_sink_lo {
            self.rr_start = None;
        }
        if let Some(t0) = self.rr_start
            && self.last_sink_lo && self.rr_scl_fall.is_none() && !self.rr_overrun && t > t0 + lim("V20.rr_timeout_ps", MS as i64) as u64 {
                // the request stays open until the sink releases SDA, so that the hold-off of Q4 runs from the (late) release
                self.flag("HDMI2-Q3", t, "SDA still held low after the 1 ms time-out".into());
                self.rr_overrun = true;
            }
    }

    /// The DDC bus at time `t`: resolved SCL / SDA and whether the sink pulls SDA low.
    pub fn bus(&mut self, t: Ps, scl: bool, sda: bool, sink_lo: bool) {
        self.tick(t);
        if scl && sda {
            self.free_since.get_or_insert(t);
        } else if !sink_lo {
            self.free_since = None;
        }
        if sink_lo && !self.last_sink_lo {
            // the sink starts pulling SDA low
            let tbuf = lim("V20.rr_tbuf_ps", 4_700_000) as u64;
            let idle = self.free_since.is_some_and(|f| t >= f + tbuf) && scl;
            if !idle {
                self.flag("HDMI2-Q1", t, "Read Request START before the bus was free for tBUF".into());
            }
            if !self.rr_en || !self.p5v {
                self.flag("HDMI2-Q5", t, "Read Request while disabled".into());
            }
            if let Some(to) = self.timed_out_at
                && t < to + lim("V20.rr_holdoff_ps", 10 * MS as i64) as u64 && !self.new_flag_since_timeout {
                    self.flag("HDMI2-Q4", t, "retry before the 10 ms hold-off".into());
                }
            if let Some((tw, d)) = self.test_rr {
                let delay = u64::from(d) * MS;
                let early = (tw + delay).saturating_sub(lim("V20.rr_test_early_ps", 500 * US as i64) as u64);
                // too late (Q7) is judged by `tick`, which `bus` runs first: a request that starts after the window has already been reported there
                if t < early {
                    self.flag("HDMI2-Q6", t, "test Read Request too early".into());
                }
                self.test_rr = None;
            }
            self.rr_start = Some(t);
            self.rr_overrun = false;
            self.rr_scl_fall = None;
            self.raise_pending = None;
            self.new_flag_since_timeout = false;
        }
        if !scl && self.last_scl && self.rr_start.is_some() && self.rr_scl_fall.is_none() {
            self.rr_scl_fall = Some(t);
        }
        if let (Some(f), true) = (self.rr_scl_fall, sink_lo)
            && t > f + lim("V20.rr_tvd_ack_ps", 3_450_000) as u64 && self.rr_start.is_some() {
                self.flag("HDMI2-Q2", t, "sink holds SDA after SCL went low".into());
                self.rr_start = None;
            }
        if !sink_lo && self.last_sink_lo {
            if let (Some(_), None) = (self.rr_start, self.rr_scl_fall) {
                // the sink gave up on its own (no SCL fall): a time-out, the hold-off of Q4 starts now. A release later than 1 ms after the start was already reported as Q3 by
                // `tick`, which `bus` runs first.
                self.timed_out_at = Some(t);
            }
            self.rr_start = None;
        }
        self.last_scl = scl;
        self.last_sink_lo = sink_lo;
    }

    // ---- end ---------------------------------------------------------------------------------------------------------------------------------------------------

    /// End of the run: judge the 4:2:0 rules and settle pending timers.
    pub fn finish(&mut self, t: Ps) {
        self.tick(t);
        if let Some(avi) = self.inner.last_avi {
            let y420 = avi[0] >> 5 & 3 == 3;
            if self.cfg.sends_420 != y420 {
                self.flag("HDMI2-Y3", t, format!("AVI Y = {} but 4:2:0 is {}", avi[0] >> 5 & 3, self.cfg.sends_420));
            }
            if self.cfg.sends_420 && avi[4] & 0xF != 0 {
                self.flag("HDMI2-Y2", t, "pixel repetition with 4:2:0".into());
            }
        }
        if self.cfg.sends_420 {
            let bpc = u64::from(self.cfg.depth_bits / 3).max(8);
            let pix = self.cfg.pixel_clock_hz.or(self.char_rate_hz.map(|cr| 2 * cr * 8 / bpc));
            if let Some(pix) = pix {
                {
                if pix < lim("V20.y420_min_pixclk_hz", 590_000_000) as u64 {
                    self.flag("HDMI2-Y1", t, format!("pixel clock {pix} Hz"));
                }
                }
            }
            if let Some(hf) = self.cfg.hf.as_ref() {
                let ok = match self.cfg.depth_bits {
                    30 => hf.dc_30_420,
                    36 => hf.dc_36_420,
                    48 => hf.dc_48_420,
                    _ => true,
                };
                if !ok {
                    self.flag("HDMI2-Y4", t, "Deep Color 4:2:0 not declared".into());
                }
            }
            if self.cfg.depth_bits > 24 {
                let cd = match self.cfg.depth_bits {
                    30 => 5,
                    36 => 6,
                    _ => 7,
                };
                if self.inner.last_cd != cd {
                    self.flag("HDMI2-Y5", t, format!("CD {} for {} bit", self.inner.last_cd, self.cfg.depth_bits));
                }
            }
            if self.cfg.interlaced {
                self.flag("HDMI2-Y6", t, "4:2:0 with an interlaced format".into());
            }
        }
    }
}

/// (HSYNC, VSYNC) of a canonical control triple (channel 0 carries D0 = HSYNC, D1 = VSYNC).
pub fn control_syncs(t: Triple) -> Option<(bool, bool)> {
    tmds::decode_control(t[0]).map(|d| (d & 1 != 0, d & 2 != 0))
}
