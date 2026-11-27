// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Per-DRAM addressability (JESD79-4C §4.14).
//!
//! MR3 A4 = 1 enables PDA. The enabling MRS itself reaches every DRAM; from then on every MRS (including the one that
//! clears MR3 A4) is qualified by DQ0 (x4/x8) or DQL0 (x16): the controller drives it like write data, WL after the MRS
//! with a DQS burst, and the DRAM executes the MRS only when DQ0 is sampled low (on the first falling DQS edge, which
//! both BC4 and BL8 bursts have); a DRAM that sees DQ0 high ignores the MRS. The MRS is therefore held back by the core
//! (`CommandAction::DeferMrs`) and released or discarded with the DQ0 decision. In PDA mode only MRS is allowed
//! (`STATE`).
//!
//! Timing: MRS to MRS `AL + CWL + BL/2 - 0.5 + tMRD_PDA + PL` clocks (`tMRD_PDA`); the first qualified MRS tMOD after
//! the enabling MRS (reported as tMOD); the next command tMOD_PDA after the exit MRS (`tMOD_PDA`); DQ0 stable from
//! tPDA_S (0.25 tCK) before the first DQS rising edge until tPDA_H (0.25 tCK) after the last falling edge
//! (`tPDA_S`/`tPDA_H`; a DQ0 change inside the burst is reported as tPDA_H). A DQ0 that is X, or a burst whose DQS
//! never arrives, discards the MRS (`X(write data)` / `WR(strobe)`). PDA with write CRC is prohibited (§4.16.9).

use crate::command::Command;
use crate::feature::{CommandAction, Ctx, Request};
use crate::mr::BurstMode;
use crate::pins::PinsIn;
use crate::rules::Rule;

#[derive(Clone, Copy, Debug)]
struct Pending {
    reg_cycle: u64,
    reg_t: u64,
    wl: u64,
    nedges: u32,
    /// DQS edges seen / expected, time of the first rising and of the last edge.
    seen: u32,
    first_rise_t: Option<u64>,
    last_edge_t: u64,
    decided: bool,
    bad_setup: bool,
}

/// The per-DRAM addressability module.
#[derive(Clone, Debug, Default)]
pub struct Pda {
    pending: Option<Pending>,
    /// Registration time/cycle of the previous qualified MRS and of the enabling / exit MRS.
    last_mrs_t: Option<u64>,
    enable_cycle: Option<u64>,
    exit_cycle: Option<u64>,
    dq0_change_t: Option<u64>,
    /// A decided burst whose hold window (until the last edge + tPDA_H) is still open.
    hold_until: Option<u64>,
    hold_reported: bool,
    /// The last MRS released by DQ0 (its registration cycle), used for the exit timing.
    committing: Option<u64>,
}

impl Pda {
    pub(crate) fn on_reset(&mut self) {
        *self = Pda::default();
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        let now = ctx.cycle;
        let tm = ctx.timings;
        let tck = ctx.cfg.tck_ps as u64;
        // Next command after the exit MRS.
        if let Some(x) = self.exit_cycle
            && !cmd.is_des()
            && !matches!(cmd, Command::Nop)
        {
            let need = tm.t("tMOD_PDA").nck;
            let have = now as i64 - x as i64;
            if have < need {
                ctx.report(
                    Rule::tMOD_PDA,
                    None,
                    cmd.bank(),
                    format!(
                        "{} {have} nCK after the PDA exit MRS < tMOD_PDA {need} nCK",
                        cmd.abbr()
                    ),
                );
            } else {
                self.exit_cycle = None;
            }
        }
        if !ctx.mr.pda() {
            return CommandAction::Core;
        }
        match *cmd {
            Command::Des | Command::Nop | Command::CkeLow => CommandAction::Core,
            Command::Mrs { .. } => {
                // The first MRS after the enabling MRS waits tMOD (the core exempts MR3 A4 from tMOD/tMRD).
                if let Some(e) = self.enable_cycle.take() {
                    let need = tm.t("tMOD").nck;
                    let have = now as i64 - e as i64;
                    if have < need {
                        ctx.report(
                            Rule::tMOD,
                            Some("MRS"),
                            None,
                            format!("PDA-qualified MRS {have} nCK after the PDA-enabling MRS < tMOD {need} nCK"),
                        );
                    }
                }
                let lat = *ctx.latency;
                let half = if ctx.mr.burst_mode() == BurstMode::Bc4Fixed {
                    2
                } else {
                    4
                };
                if let Some(p) = self.last_mrs_t {
                    // AL + CWL + BL/2 - 0.5 tCK + tMRD_PDA + PL.
                    let need_ps = (lat.al + lat.cwl + lat.pl + half) * tck as i64 - tck as i64 / 2
                        + tm.t("tMRD_PDA").ps;
                    let have = ctx.t_ps as i64 - p as i64;
                    if have < need_ps {
                        ctx.report(
                            Rule::tMRD_PDA,
                            Some("MRS"),
                            None,
                            format!(
                                "PDA MRS to MRS {have} ps < AL + CWL + BL/2 - 0.5 tCK + tMRD_PDA + PL = {need_ps} ps"
                            ),
                        );
                    }
                }
                self.last_mrs_t = Some(ctx.t_ps);
                self.pending = Some(Pending {
                    reg_cycle: now,
                    reg_t: ctx.t_ps,
                    wl: lat.wl() as u64,
                    nedges: 2 * half as u32,
                    seen: 0,
                    first_rise_t: None,
                    last_edge_t: 0,
                    decided: false,
                    bad_setup: false,
                });
                CommandAction::DeferMrs
            }
            _ => {
                ctx.report(
                    Rule::state,
                    None,
                    cmd.bank(),
                    format!(
                        "{} is not allowed in PDA mode: only MRS (§4.14)",
                        cmd.abbr()
                    ),
                );
                CommandAction::Handled
            }
        }
    }

    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr != 3 {
            return;
        }
        let (a, b) = ((old >> 4) & 1, (new >> 4) & 1);
        if a == 0 && b == 1 {
            self.enable_cycle = Some(ctx.cycle);
            self.last_mrs_t = None;
            if ctx.mr.write_crc() {
                ctx.report(
                    Rule::mr_combination,
                    None,
                    None,
                    "per-DRAM addressability with write CRC is prohibited (§4.16.9)".into(),
                );
            }
        } else if a == 1 && b == 0 {
            // The exit MRS was held back: its registration cycle is the reference for tMOD_PDA.
            self.exit_cycle = self.committing.take().or(Some(ctx.cycle));
            self.last_mrs_t = None;
        }
    }

    /// DQ0 changes: tPDA_S/tPDA_H.
    pub(crate) fn on_input(&mut self, ctx: &mut Ctx, prev: &PinsIn) {
        if ctx.pins.dq.get(0) == prev.dq.get(0) {
            return;
        }
        let t = ctx.t_ps;
        self.dq0_change_t = Some(t);
        let open = self
            .pending
            .as_ref()
            .is_some_and(|p| p.first_rise_t.is_some() && p.seen < p.nedges);
        let hold = self.hold_until.is_some_and(|h| t < h);
        if (open || hold) && !self.hold_reported {
            self.hold_reported = true;
            ctx.report(
                Rule::tPDA_H,
                Some("MRS"),
                None,
                "DQ0/DQL0 changed during the PDA data transfer or within tPDA_H of its last DQS edge".into(),
            );
        }
    }

    pub(crate) fn on_dqs_edge(&mut self, ctx: &mut Ctx, lane: usize, rising: bool) {
        if lane != 0 {
            return;
        }
        let t = ctx.t_ps;
        let tck = ctx.cfg.tck_ps as i64;
        let Some(mut p) = self.pending else { return };
        let expect = p.reg_t as i64 + p.wl as i64 * tck;
        if p.first_rise_t.is_none() {
            // The burst's first rising edge: within a clock of WL.
            if !rising || (t as i64 - expect).abs() > tck {
                return;
            }
            p.first_rise_t = Some(t);
            self.hold_reported = false;
            if let (Some(m), Some(c)) = (ctx.timings.frac("tPDA_S").0, self.dq0_change_t)
                && ((t - c) as i64) * 1_000_000 < m * tck
            {
                p.bad_setup = true;
                ctx.report(
                    Rule::tPDA_S,
                    Some("MRS"),
                    None,
                    format!(
                        "DQ0/DQL0 changed {} ps before the first DQS rising edge < tPDA_S",
                        t - c
                    ),
                );
            }
        }
        p.seen += 1;
        p.last_edge_t = t;
        if !rising && !p.decided {
            p.decided = true;
            match ctx.pins.dq.get(0) {
                Some(false) if !p.bad_setup => {
                    self.committing = Some(p.reg_cycle);
                    ctx.request(Request::CommitMrs);
                }
                Some(_) if !p.bad_setup => ctx.request(Request::DiscardMrs),
                _ => {
                    if ctx.pins.dq.get(0).is_none() {
                        ctx.report(
                            Rule::x_data,
                            Some("MRS"),
                            None,
                            "DQ0/DQL0 is X/Z at the first falling DQS edge of a PDA MRS: the MRS is ignored".into(),
                        );
                    }
                    ctx.request(Request::DiscardMrs);
                }
            }
        }
        if p.seen >= p.nedges {
            let h = ctx.timings.frac("tPDA_H").0.unwrap_or(0);
            self.hold_until = Some(t + ((h * tck + 999_999) / 1_000_000) as u64);
            self.pending = None;
        } else {
            self.pending = Some(p);
        }
    }

    /// A PDA MRS whose DQS never came: the MRS is dropped.
    pub(crate) fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        if !rising {
            return;
        }
        if let Some(p) = self.pending
            && p.first_rise_t.is_none()
        {
            let tck = ctx.cfg.tck_ps;
            let limit = p.reg_t + (p.wl + 6) * tck as u64;
            if ctx.t_ps > limit {
                self.pending = None;
                ctx.report(
                    Rule::wr_strobe,
                    Some("MRS"),
                    None,
                    "no DQS burst for a PDA-qualified MRS: DQ0 was never sampled, the MRS is ignored".into(),
                );
                ctx.request(Request::DiscardMrs);
            }
        }
    }
}
