// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write leveling (JESD79-4C §4.7).
//!
//! MR1 A7 = 1 enters write-leveling mode (MR2 A11:A9 must be 000 first, Table 39 note 2). In the mode only DES and
//! the MRS that exits it (it may also change MR1 A12:A8 and A2:A1) or changes Qoff (A12) are allowed (`STATE`).
//! The DRAM samples CK_t - CK_c with every rising edge of DQS_t - DQS_c and returns the sampled level on all DQ pins of
//! that byte lane (x16: DQL carries the DQSL result, DQU the DQSU result) at once (tWLO nominal 0, limit 9.5 ns; the
//! uncertainty between DQ bits tWLOE is 0, limit 2 ns); with Qoff = 1 (MR1 A12) the outputs stay off. Before the first
//! sample the DQs are driven X (undefined driving mode).
//!
//! Controller obligations checked: the first DQS rising edge at least tWLMRD (40 nCK) after the entry MRS, DQS driven
//! no earlier than tWLDQSEN (25 nCK) after it and, when ODT was asserted, no earlier than DODTLon + tADC(max) (DLL on)
//! or tAONAS(max) (DLL off) after ODT was sampled high (Fig 16 note 8), DQS high/low pulses at least tDQSH/tDQSL, and
//! the CK crossing at least tWLS (0.13 tCK) before and tWLH (0.13 tCK) after the rising DQS edge. A DQS edge inside
//! that window samples a CK that is changing: the byte lane returns X (the controller's delay sweep necessarily
//! crosses the window, so these are reported as `tWLS`/`tWLH` and are expected during a real leveling run).

use crate::command::{CaFrame, Command};
use crate::config::Width;
use crate::feature::{CommandAction, Ctx};
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::rules::Rule;

#[derive(Clone, Copy, Debug, Default)]
struct Lane {
    /// The DQS level (Some(true) = DQS_t high) and when it last changed (and the change before that).
    level: Option<bool>,
    since: u64,
    prev_since: u64,
    /// Value returned on this lane's DQs: None = X.
    val: Option<bool>,
    /// A rising edge waits for the next CK crossing to check tWLH: (DQS edge time).
    pending: Option<u64>,
}

/// The write-leveling module.
#[derive(Clone, Debug, Default)]
pub struct WriteLeveling {
    entry: Option<(u64, u64)>,
    lanes: [Lane; 2],
    first_rise: bool,
    last_cross_t: Option<u64>,
    odt_high_t: Option<u64>,
    dqs_driven: [bool; 2],
    drove_dq: u32,
    en_reported: bool,
}

fn driven(p: &PinsIn, l: usize) -> bool {
    matches!((p.dqs_t.get(l as u32), p.dqs_c.get(l as u32)), (Some(a), Some(b)) if a != b)
}

fn lane_mask(w: Width, l: usize) -> u32 {
    match (w, l) {
        (Width::X4, _) => 0xf,
        (Width::X8, _) => 0xff,
        (Width::X16, 0) => 0xff,
        _ => 0xff00,
    }
}

impl WriteLeveling {
    /// MR1 A7 is set (write-leveling mode entered and not left).
    pub fn active(&self) -> bool {
        self.entry.is_some()
    }
    pub(crate) fn on_reset(&mut self) {
        *self = WriteLeveling::default();
    }

    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr != 1 {
            return;
        }
        let (a, b) = ((old >> 7) & 1, (new >> 7) & 1);
        if a == 0 && b == 1 {
            if (ctx.mr.op[2] >> 9) & 7 != 0 {
                ctx.report(
                    Rule::mr_combination,
                    None,
                    None,
                    "write leveling entered with dynamic ODT (MR2 A11:A9) on: it must be 000 (Table 39 note 2)".into(),
                );
            }
            *self = WriteLeveling {
                entry: Some((ctx.cycle, ctx.t_ps)),
                ..WriteLeveling::default()
            };
            self.entry = Some((ctx.cycle, ctx.t_ps));
        } else if a == 1 && b == 0 {
            *self = WriteLeveling {
                drove_dq: self.drove_dq,
                ..WriteLeveling::default()
            };
        }
    }

    pub(crate) fn on_frame(&mut self, ctx: &mut Ctx, frame: &CaFrame) {
        let Some((_, t0)) = self.entry else { return };
        if self.odt_high_t.is_none()
            && frame.odt.level() == Some(true)
            && ctx.t_ps >= t0 + ctx.timings.t("tMOD").ps as u64
        {
            self.odt_high_t = Some(ctx.t_ps);
        }
    }

    /// Only DES and the permitted MRSs while leveling.
    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        if self.entry.is_none() {
            return CommandAction::Core;
        }
        match *cmd {
            Command::Des | Command::Nop | Command::CkeLow => CommandAction::Core,
            Command::Mrs { mr, op, .. } => {
                let cur = ctx.mr.op[1];
                let allowed = if (op >> 7) & 1 == 0 {
                    1 << 7 | 0x1f << 8 | 3 << 1
                } else {
                    1 << 12
                };
                if mr != 1 || (cur ^ op) & !allowed != 0 {
                    ctx.report(
                        Rule::state,
                        None,
                        None,
                        "MRS in write-leveling mode may only change Qoff (MR1 A12) or exit (MR1 A7 = 0, with A12:A8 and A2:A1)".into(),
                    );
                    return CommandAction::Handled;
                }
                CommandAction::Core
            }
            _ => {
                ctx.report(
                    Rule::state,
                    None,
                    cmd.bank(),
                    format!("{} is not allowed in write-leveling mode: only DES and the leveling MRS (§4.7.2)", cmd.abbr()),
                );
                CommandAction::Handled
            }
        }
    }

    fn frac_lt(ctx: &Ctx, ps: i64, micro: i64) -> bool {
        ps * 1_000_000 < micro * ctx.cfg.tck_ps as i64
    }

    pub(crate) fn on_edge(&mut self, ctx: &mut Ctx, _rising: bool) {
        let t = ctx.t_ps;
        self.last_cross_t = Some(t);
        if self.entry.is_none() {
            return;
        }
        let (tlh, _) = ctx.timings.frac("tWLH");
        for l in 0..2 {
            if let Some(td) = self.lanes[l].pending.take() {
                if let Some(m) = tlh
                    && Self::frac_lt(ctx, (t - td) as i64, m)
                {
                    self.lanes[l].val = None;
                    ctx.report(
                        Rule::tWLH,
                        None,
                        None,
                        format!(
                            "CK crosses {} ps after the DQS rising edge of lane {l} < tWLH: the sample is X",
                            t - td
                        ),
                    );
                }
            }
        }
    }

    /// DQS drive start (tWLDQSEN) and DQS pulse widths, from every input change.
    pub(crate) fn on_input(&mut self, ctx: &mut Ctx, prev: &PinsIn) {
        let Some((_, t0)) = self.entry else { return };
        let t = ctx.t_ps;
        let pairs = ctx.cfg.width.dqs_pairs() as usize;
        for l in 0..pairs {
            let now = driven(ctx.pins, l);
            let was = driven(prev, l);
            let lvl = if now {
                ctx.pins.dqs_t.get(l as u32)
            } else {
                None
            };
            if lvl != self.lanes[l].level {
                self.lanes[l].prev_since = self.lanes[l].since;
                self.lanes[l].since = t;
                self.lanes[l].level = lvl;
            }
            if now && !was && !self.en_reported {
                let tck = ctx.cfg.tck_ps as u64;
                let en = ctx.timings.t("tWLDQSEN").nck as u64 * tck;
                let mut need = en;
                let mut why = format!("tWLDQSEN {en} ps");
                if let Some(o) = self.odt_high_t {
                    let dll = ctx.mr.dll_enable();
                    let wl = ctx.latency.wl() - if ctx.latency.wpre == 2 { 3 } else { 2 };
                    let tadc = ctx.timings.frac("tADC").1.unwrap_or(0);
                    let extra = if dll {
                        wl as u64 * tck + (tadc as u64 * tck).div_ceil(1_000_000)
                    } else {
                        super::max_time(ctx.timings, "tAONAS").map_or(0, |x| x.ps as u64)
                    };
                    if o + extra > t0 + need {
                        need = o + extra - t0;
                        why = format!(
                            "ODT high at {o} ps + {} ps (DODTLon + tADC max / tAONAS max)",
                            extra
                        );
                    }
                }
                if t < t0 + need {
                    self.en_reported = true;
                    ctx.report(
                        Rule::tWLDQSEN,
                        None,
                        None,
                        format!(
                            "DQS lane {l} driven {} ps after the write-leveling MRS < {why}",
                            t - t0
                        ),
                    );
                }
            }
            self.dqs_driven[l] = now;
        }
    }

    pub(crate) fn on_dqs_edge(&mut self, ctx: &mut Ctx, lane: usize, rising: bool) {
        let Some((_, t0)) = self.entry else { return };
        if lane > 1 {
            return;
        }
        let t = ctx.t_ps;
        // Pulse widths (the level before this edge lasted since `prev_since`).
        let held = t - self.lanes[lane].prev_since;
        let (rule, name) = if rising {
            (Rule::tDQSL, "tDQSL")
        } else {
            (Rule::tDQSH, "tDQSH")
        };
        if let (Some(m), _) = ctx.timings.frac(name)
            && Self::frac_lt(ctx, held as i64, m)
        {
            ctx.report(
                rule,
                None,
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
        let tck = ctx.cfg.tck_ps as u64;
        if !self.first_rise {
            self.first_rise = true;
            let need = ctx.timings.t("tWLMRD").nck as u64 * tck;
            if t < t0 + need {
                ctx.report(
                    Rule::tWLMRD,
                    None,
                    None,
                    format!(
                        "first DQS rising edge {} ps after the write-leveling MRS < tWLMRD {need} ps",
                        t - t0
                    ),
                );
            }
        }
        let ck = match (ctx.pins.ck_t.level(), ctx.pins.ck_c.level()) {
            (Some(a), Some(b)) if a != b => Some(a),
            _ => None,
        };
        let mut val = ck;
        if let (Some(m), Some(c)) = (ctx.timings.frac("tWLS").0, self.last_cross_t)
            && Self::frac_lt(ctx, (t - c) as i64, m)
        {
            val = None;
            ctx.report(
                Rule::tWLS,
                None,
                None,
                format!(
                    "DQS lane {lane} rises {} ps after the CK crossing < tWLS: the sample is X",
                    t - c
                ),
            );
        }
        self.lanes[lane].val = val;
        self.lanes[lane].pending = Some(t);
    }

    /// Drive the sampled levels on the DQs of each byte lane.
    pub(crate) fn drive(&mut self, ctx: &mut Ctx, out: &mut PinsOut) {
        let width = ctx.cfg.width;
        let pairs = width.dqs_pairs() as usize;
        if self.entry.is_some() && !ctx.mr.qoff() {
            for l in 0..pairs {
                let m = lane_mask(width, l);
                let (v, u) = match self.lanes[l].val {
                    Some(true) => (m, 0),
                    Some(false) => (0, 0),
                    None => (0, m),
                };
                out.dq = Bits::new((out.dq.val & !m) | v, (out.dq.unk & !m) | u);
                out.dq_oe |= m;
                self.drove_dq |= m;
            }
        } else if self.drove_dq != 0 {
            out.dq_oe &= !self.drove_dq;
            self.drove_dq = 0;
        }
    }
}
