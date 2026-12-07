// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Maximum power saving mode, MPSM (JESD79-4C §4.29).
//!
//! * **Entry** (§4.29.2, Figs 174/175): MRS MR4 A1 = 1 with CA parity, CAL and gear-down disabled. Only DES until
//!   `tMPED` = tMOD(min) + tCPDED(min); the clock must stay valid for `tCKMPE` (the same value) and may then stop.
//!   After tMPED the DRAM ignores every input except CS_n, CKE and RESET_n (the core is told the clock and the
//!   refresh are a don't care, `Ctx::set_dormant`; frames are consumed).
//! * **In the mode** (§4.29.3, Fig 176): CKE may toggle; to stay in the mode CS_n must be high at the CKE
//!   low-to-high edge with set-up `tMPX_S` = tIS(min) + tIH(min) and hold `tMPX_HH` = tXP(min).
//! * **Exit** (§4.29.4, Fig 177): CS_n low at the CKE low-to-high edge (CK receivers are off, so CS_n is captured by
//!   the rising edge of CKE, with set-up `tMPX_S`), the clock restarted and stable `tCKMPX` = tCKSRX(min) before;
//!   NOPs while CS_n is low (`tMPX_LH`: at least 12 ns, at most tXMP - 10 ns, tXMP being the actual exit time of
//!   the system); `tXMP` = tXS(min) to any command but DES, `tXMPDLL` = tXMP(min) + tXSDLL(min) to commands that
//!   need a locked DLL (reads). The DRAM clears MR4 A1.
//! * **Data**: no retention is guaranteed from the entry on (§4.29.1): with the default option the array reads X
//!   after the exit ([`Mpsm::retain_data`] keeps it instead).
//!
//! Times of async events (CKE, CS_n) are compared in ps; clock-based rules use the §13.5 nCK limits.

use crate::command::{self, CaFrame, Command, DecodeCtx};
use crate::feature::{Ctx, Feature, FrameAction};
use crate::mr::BurstMode;
use crate::pins::PinsIn;
use crate::rules::Rule;

/// 12 ns: tMPX_LH(min) (Table 90).
const TMPX_LH_MIN_PS: u64 = 12_000;
/// 10 ns: tMPX_LH(max) = tXMP - 10 ns.
const TMPX_LH_MAX_SLACK_PS: u64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Normal,
    /// The entry MRS was registered at `cycle`; only DES until tMPED.
    Entering { cycle: u64 },
    /// Inputs other than CS_n, CKE and RESET_n are ignored.
    In,
    /// CKE rose with CS_n low at `cke_t`; waiting for tXMP / tXMPDLL.
    Exiting { cke_t: u64 },
}

#[derive(Clone, Debug)]
pub struct Mpsm {
    /// Keep the array through MPSM (default false: no data retention is guaranteed, §4.29.1).
    retain_data: bool,
    state: State,
    /// Rising edges since the entry MRS (clock validity for tCKMPE).
    edges_since_entry: u64,
    prev_rise: Option<u64>,
    /// Consecutive rising edges with a good period (for tCKMPX).
    good: u64,
    tckmpe_reported: bool,
    cs_level: Option<bool>,
    cs_since: u64,
    /// When CS_n went high after the exit's CKE edge.
    cs_high_t: Option<u64>,
    /// (CKE edge, until): CS_n must stay high until `until` (tMPX_HH after a CKE edge that kept the mode).
    hold_until: Option<(u64, u64)>,
}

impl Default for Mpsm {
    fn default() -> Self {
        Mpsm {
            retain_data: false,
            state: State::Normal,
            edges_since_entry: 0,
            prev_rise: None,
            good: 0,
            tckmpe_reported: false,
            cs_level: None,
            cs_since: 0,
            cs_high_t: None,
            hold_until: None,
        }
    }
}

fn period_good(ctx: &Ctx, period: u64) -> bool {
    let p = ctx.timings.param("tJIT(per)_tot");
    let jmin = p.and_then(|p| p.min.time()).map_or(0, |x| x.ps);
    let jmax = p.and_then(|p| p.max.time()).map_or(0, |x| x.ps);
    let tck = ctx.cfg.tck_ps as i64;
    (period as i64) >= tck + jmin && (period as i64) <= tck + jmax
}

impl Mpsm {
    /// Keep the array through MPSM instead of losing it (no retention is guaranteed by the specification).
    pub fn retaining(mut self, keep: bool) -> Self {
        self.retain_data = keep;
        self
    }

    /// The clock restarted: reset the stability count.
    fn note_edge(&mut self, ctx: &Ctx) -> bool {
        let t = ctx.t_ps;
        let mut gap = false;
        if let Some(p) = self.prev_rise {
            if period_good(ctx, t - p) {
                self.good += 1;
            } else {
                self.good = 0;
                gap = t - p > 2 * ctx.cfg.tck_ps as u64;
            }
        }
        self.prev_rise = Some(t);
        gap
    }
}

impl Feature for Mpsm {
    fn name(&self) -> &'static str {
        "mpsm"
    }
    crate::features::feature_any!();

    fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        if !rising {
            return;
        }
        let gap = self.note_edge(ctx);
        if let State::Entering { .. } = self.state {
            let need = ctx.timings.t("tCKMPE").nck as u64;
            if gap && self.edges_since_entry < need && !self.tckmpe_reported {
                self.tckmpe_reported = true;
                ctx.report(
                    Rule::tCKMPE,
                    None,
                    None,
                    format!(
                        "clock stopped or changed {} nCK after the MPSM entry MRS < tCKMPE {need} nCK",
                        self.edges_since_entry
                    ),
                );
            }
            self.edges_since_entry += 1;
        }
    }

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr != 4 {
            return;
        }
        let was = (old >> 1) & 1 == 1;
        let now = (new >> 1) & 1 == 1;
        if was || !now {
            return;
        }
        // MPSM entry MRS.
        if ctx.mr.cal().unwrap_or(0) != 0 {
            ctx.report(
                Rule::mpsm_seq,
                Some("MRS"),
                None,
                "CAL must be disabled before the MPSM entry MRS (§4.29.2)".into(),
            );
        }
        if ctx.mr.geardown() {
            ctx.report(
                Rule::mpsm_seq,
                Some("MRS"),
                None,
                "gear-down must be disabled before the MPSM entry MRS (§4.29.2)".into(),
            );
        }
        if ctx.mr.pl().unwrap_or(0) != 0 {
            ctx.report(
                Rule::mpsm_seq,
                Some("MRS"),
                None,
                "CA parity must be disabled before the MPSM entry MRS (§4.29.2)".into(),
            );
        }
        self.state = State::Entering { cycle: ctx.cycle };
        self.edges_since_entry = 0;
        self.tckmpe_reported = false;
        self.hold_until = None;
    }

    fn on_frame(&mut self, ctx: &mut Ctx, frame: &mut CaFrame) -> FrameAction {
        match self.state {
            State::Normal => FrameAction::Decode,
            State::Entering { cycle } => {
                let have = (frame.cycle - cycle) as i64;
                let tmped = ctx.timings.t("tMPED").nck;
                let tckmpe = ctx.timings.t("tCKMPE").nck;
                if frame.cs_n.level() == Some(false) && have < tmped {
                    ctx.report(
                        Rule::tMPED,
                        None,
                        None,
                        format!("a command {have} nCK after the MPSM entry MRS: only DES is allowed until tMPED {tmped} nCK"),
                    );
                    return FrameAction::Consume;
                }
                if have >= tmped.max(tckmpe) {
                    self.state = State::In;
                    ctx.set_dormant(true);
                    return FrameAction::Consume;
                }
                FrameAction::Decode
            }
            State::In => FrameAction::Consume,
            State::Exiting { cke_t } => {
                let el = frame.t_ps.saturating_sub(cke_t) as i64;
                let txmp = ctx.timings.t("tXMP").ps;
                let txmpdll = ctx.timings.t("tXMPDLL").ps;
                let cs_low = frame.cs_n.level() == Some(false);
                if !cs_low {
                    if el >= txmpdll {
                        self.state = State::Normal;
                    }
                    return FrameAction::Decode;
                }
                let dctx = DecodeCtx {
                    cke_prev: true,
                    otf: ctx.mr.burst_mode() == BurstMode::Otf,
                    in_self_refresh: false,
                };
                match command::decode(frame, dctx) {
                    Command::Nop => FrameAction::Consume,
                    cmd => {
                        if el < txmp {
                            ctx.report(
                                Rule::tXMP,
                                Some(cmd.abbr()),
                                cmd.bank(),
                                format!("{} {el} ps after the MPSM exit CKE edge < tXMP {txmp} ps (only DES, then NOPs while CS_n is low)", cmd.abbr()),
                            );
                            return FrameAction::Consume;
                        }
                        if matches!(cmd, Command::Rd { .. }) && el < txmpdll {
                            ctx.report(
                                Rule::tXMPDLL,
                                Some(cmd.abbr()),
                                cmd.bank(),
                                format!("{} {el} ps after the MPSM exit CKE edge < tXMPDLL {txmpdll} ps (needs a locked DLL)", cmd.abbr()),
                            );
                            return FrameAction::Consume;
                        }
                        // tMPX_LH(max) = tXMP(actual) - 10 ns: CS_n must have gone high that long before this
                        // first valid command.
                        if let Some(h) = self.cs_high_t.take() {
                            let low = h.saturating_sub(cke_t);
                            let limit = (el as u64).saturating_sub(super::lit(
                                "tMPX_LH.max_slack",
                                TMPX_LH_MAX_SLACK_PS,
                            ));
                            if low > limit {
                                ctx.report(
                                    Rule::tMPX_LH,
                                    Some(cmd.abbr()),
                                    None,
                                    format!("CS_n held low {low} ps after the CKE edge > tXMP - 10 ns = {limit} ps (tXMP = {el} ps actual)"),
                                );
                            }
                        }
                        if el >= txmpdll {
                            self.state = State::Normal;
                        }
                        FrameAction::Decode
                    }
                }
            }
        }
    }

    fn on_pins(&mut self, ctx: &mut Ctx, prev: &PinsIn) -> bool {
        let t = ctx.t_ps;
        let p = ctx.pins;
        let cs_prev = self.cs_level;
        let cs_now = p.cs_n.level();
        if p.cs_n != prev.cs_n {
            self.cs_level = cs_now;
            self.cs_since = t;
            if cs_prev == Some(false)
                && cs_now == Some(true)
                && let State::Exiting { cke_t } = self.state
                && self.cs_high_t.is_none()
            {
                self.cs_high_t = Some(t);
                let low = t - cke_t;
                if low < super::lit("tMPX_LH.min", TMPX_LH_MIN_PS) {
                    ctx.report(
                        Rule::tMPX_LH,
                        None,
                        None,
                        format!("CS_n held low {low} ps after the exit CKE edge < tMPX_LH(min) 12 ns"),
                    );
                }
            }
            if cs_now == Some(false)
                && let Some((from, until)) = self.hold_until
                && t < until
            {
                ctx.report(
                    Rule::tMPX_HH,
                    None,
                    None,
                    format!("CS_n fell {} ps after the CKE edge that kept MPSM < tMPX_HH {} ps", t - from, until - from),
                );
                self.hold_until = None;
            }
        } else if self.cs_level.is_none() && cs_now.is_some() {
            self.cs_level = cs_now;
        }
        let rise = prev.cke.level() == Some(false) && p.cke.level() == Some(true);
        if !rise || !matches!(self.state, State::In) {
            return false;
        }
        // CKE low-to-high in MPSM: CS_n decides (captured by the CKE edge).
        let setup = ctx.timings.t("tMPX_S").ps as u64;
        let have = t - self.cs_since;
        if have < setup {
            ctx.report(
                Rule::tMPX_S,
                None,
                None,
                format!("CS_n stable {have} ps before the CKE rising edge < tMPX_S {setup} ps"),
            );
        }
        match cs_now {
            Some(true) => {
                self.hold_until =
                    Some((t, t + super::lit("tMPX_HH", ctx.timings.t("tXP").ps as u64)));
            }
            Some(false) => {
                // Exit.
                let need = ctx.timings.t("tCKMPX").nck as u64;
                if self.good < need {
                    ctx.report(
                        Rule::tCKMPX,
                        None,
                        None,
                        format!("clock stable for {} nCK before the MPSM exit < tCKMPX {need} nCK", self.good),
                    );
                }
                self.state = State::Exiting { cke_t: t };
                self.cs_high_t = None;
                ctx.set_dormant(false);
                let op = ctx.mr.op[4] & !(1 << 1);
                ctx.set_mode_register(4, op);
                if !self.retain_data {
                    ctx.mem.lose_contents();
                }
            }
            None => ctx.report(
                Rule::mpsm_seq,
                None,
                None,
                "CS_n is X/Z at the CKE rising edge in MPSM".into(),
            ),
        }
        false
    }

    fn on_reset(&mut self) {
        self.state = State::Normal;
        self.good = 0;
        self.prev_rise = None;
        self.cs_high_t = None;
        self.hold_until = None;
    }
}
