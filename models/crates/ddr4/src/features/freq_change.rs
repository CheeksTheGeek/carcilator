// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Input clock frequency change (JESD79-4C §4.6).
//!
//! The clock must stay stable once initialized; its frequency may change only in self refresh (after tCKSRE, with
//! the new frequency stable tCKSRX before SRX). The task text mentions precharge power-down as well: JESD79-4C §4.6
//! says "Outside Self-Refresh mode, it is illegal to change the clock frequency" and the model follows the text.
//!
//! * A new stable period outside self refresh is reported as `CK(frequency change)` (the core reports the
//!   individual periods as tCK(abs) as well).
//! * At SRX after a change the core's timings are re-resolved for the new clock (`Ctx::set_clock_period`): every
//!   nCK limit, CL/CWL legality and the read latency follow it, and the stable periods of the new clock count for
//!   tCKSRX. The new clock must lie within the speed grade (not faster than the bin, not slower than its slowest
//!   CL row unless the DLL is off - DLL-off operation is `dll`'s) and CA parity must be disabled (PL = 0 while the
//!   rate changes).
//! * MR settings that depend on the clock (CL, CWL, WR/RTP, MR6 tCCD_L) must be updated before the DRAM leaves IDLE
//!   (ACT, REF, RD, WR), unless it only enters self refresh, power-down or ZQ calibration. An MR6 write after the
//!   SR exit needs an MR0 DLL reset before the next read ("if MR6 is issued after Self Refresh Entry, then MR0 must
//!   be issued to reset the DLL").

use crate::command::Command;
use crate::config::{Config, Grade};
use crate::feature::{CommandAction, Ctx, Feature};
use crate::rules::Rule;
use crate::speedbin;
use crate::timing::{Timings, nck_13_5};

#[derive(Clone, Debug, Default)]
pub struct FreqChange {
    in_sr: bool,
    prev_rise_t: Option<u64>,
    /// The latest stable period run: (period ps, periods in the run).
    run: Option<(u64, u64)>,
    outside_reported: bool,
    /// After a change at SRX: the configuration with the new clock the MR settings are checked against, and the
    /// settings still to be updated.
    after: Option<Config>,
    pending: Vec<String>,
    mr6_needs_dll_reset: bool,
}

fn tol_ps(ctx: &Ctx, p: u64) -> u64 {
    let q = ctx.timings.param("tJIT(per)_tot");
    let jmin = q.and_then(|q| q.min.time()).map_or(0, |x| x.ps);
    let jmax = q.and_then(|q| q.max.time()).map_or(0, |x| x.ps);
    ((jmax - jmin).max(0) as u64).max(p / 100).max(1)
}

/// The clock dependent MR settings that are not legal for `cfg` (new clock) with the current mode registers.
fn stale_settings(ctx: &Ctx, cfg: &Config) -> Vec<String> {
    let mut v = Vec::new();
    let mr = ctx.mr;
    let tm = Timings::resolve_checker(cfg);
    let dll_off = mr.written[1] && !mr.dll_enable();
    if !dll_off {
        if let Some(cl) = mr.cl()
            && !speedbin::cl_legal(cfg, cl, mr.read_dbi())
        {
            v.push(format!("CL {cl} (legal {:?})", speedbin::legal_cls(cfg)));
        }
        if let Some(cwl) = mr.cwl() {
            let legal = speedbin::legal_cwls(cfg, mr.write_preamble() == 2);
            if !legal.contains(&cwl) {
                v.push(format!("CWL {cwl} (legal {legal:?})"));
            }
        }
    }
    if let Some((wr, rtp)) = mr.wr_rtp() {
        let need = tm.t("tWR").nck + i64::from(mr.write_preamble() == 2);
        if (wr as i64) < need {
            v.push(format!("WR {wr} < {need} nCK"));
        }
        if (rtp as i64) < tm.t("tRTP").nck {
            v.push(format!("RTP {rtp} < {} nCK", tm.t("tRTP").nck));
        }
    }
    if let Some(c) = mr.tccd_l()
        && (c as i64) < tm.t("tCCD_L").nck
    {
        v.push(format!("MR6 tCCD_L {c} < {} nCK", tm.t("tCCD_L").nck));
    }
    v
}

impl Feature for FreqChange {
    fn name(&self) -> &'static str {
        "freq_change"
    }
    crate::features::feature_any!();

    fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        if !rising {
            return;
        }
        let t = ctx.t_ps;
        if let Some(p) = self.prev_rise_t {
            let period = t - p;
            self.run = match self.run {
                Some((rp, n)) if period.abs_diff(rp) <= tol_ps(ctx, rp) => Some((period, n + 1)),
                _ => Some((period, 1)),
            };
            if let Some((rp, n)) = self.run
                && !self.in_sr
                && n >= 5
                && !self.outside_reported
                && rp.abs_diff(ctx.cfg.tck_ps as u64) > tol_ps(ctx, ctx.cfg.tck_ps as u64)
            {
                self.outside_reported = true;
                ctx.report(
                    Rule::freq_change,
                    None,
                    None,
                    format!(
                        "the clock period changed from {} ps to {rp} ps outside self refresh (§4.6)",
                        ctx.cfg.tck_ps
                    ),
                );
            }
        }
        self.prev_rise_t = Some(t);
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        match cmd {
            Command::Sre => {
                self.in_sr = true;
                self.prev_rise_t = None;
                self.run = None;
                self.outside_reported = false;
            }
            Command::Srx { .. } => {
                self.in_sr = false;
                self.mr6_needs_dll_reset = false;
                self.after = None;
                self.pending.clear();
                if let Some((rp, n)) = self.run {
                    let cur = ctx.cfg.tck_ps as u64;
                    if rp.abs_diff(cur) > tol_ps(ctx, cur) {
                        self.changed(ctx, rp as u32, n);
                    }
                }
            }
            Command::Act { .. } | Command::Ref { .. } | Command::Rd { .. } | Command::Wr { .. } => {
                if !self.pending.is_empty() {
                    ctx.report(
                        Rule::freq_change,
                        Some(cmd.abbr()),
                        cmd.bank(),
                        format!(
                            "{} leaves IDLE before the clock dependent MR settings were updated for the new clock: {} (§4.6)",
                            cmd.abbr(),
                            self.pending.join(", ")
                        ),
                    );
                }
                if matches!(cmd, Command::Rd { .. }) && self.mr6_needs_dll_reset {
                    ctx.report(
                        Rule::freq_change,
                        Some(cmd.abbr()),
                        cmd.bank(),
                        "read after an MR6 write following the self refresh exit without an MR0 DLL reset (§4.6)".into(),
                    );
                }
            }
            _ => {}
        }
        CommandAction::Core
    }

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if let Some(cfg) = self.after.clone() {
            if matches!(mr, 0 | 1 | 2 | 4 | 6) {
                self.pending = stale_settings(ctx, &cfg);
            }
            if mr == 6 && (old ^ new) & 0x1c00 != 0 {
                self.mr6_needs_dll_reset = true;
            }
            if mr == 0 && (new >> 8) & 1 == 1 {
                self.mr6_needs_dll_reset = false;
            }
        }
    }

    fn on_reset(&mut self) {
        *self = FreqChange::default();
    }
}

impl FreqChange {
    /// The stable clock after the self refresh differs from the configured one.
    fn changed(&mut self, ctx: &mut Ctx, ps: u32, stable: u64) {
        if Grade::ac_column(ps as i64).is_none() {
            ctx.report(
                Rule::freq_change,
                Some("SRX"),
                None,
                format!("new clock period {ps} ps is faster than DDR4-3200 (§4.6: within the operating frequency of the speed grade)"),
            );
            return;
        }
        let mut cfg = ctx.cfg.clone();
        cfg.tck_ps = ps;
        let dll_off = ctx.mr.written[1] && !ctx.mr.dll_enable();
        if !dll_off {
            if let Some(fastest) = Config::bin_tck_ps(ctx.cfg.bin.name)
                && ps < fastest
            {
                ctx.report(
                    Rule::freq_change,
                    Some("SRX"),
                    None,
                    format!("new clock period {ps} ps is faster than the speed bin {} ({fastest} ps, §4.6)", ctx.cfg.bin.name),
                );
            } else if speedbin::legal_cls(&cfg).is_empty() {
                ctx.report(
                    Rule::freq_change,
                    Some("SRX"),
                    None,
                    format!("new clock period {ps} ps is below the minimum operating frequency of {}: switch the DLL off first (§4.6, §4.4.2)", ctx.cfg.bin.name),
                );
            }
        }
        if ctx.mr.pl().unwrap_or(0) != 0 {
            ctx.report(
                Rule::freq_change,
                Some("SRX"),
                None,
                "CA parity latency must be disabled (MR5 A2:A0 = 0) while the clock rate changes (§4.6)".into(),
            );
        }
        // The clock must have been stable tCKSRX at the new rate (counted by the core from `stable`).
        let tcksrx = super::lit("freq.tcksrx", nck_13_5(10_000, ps as i64).max(5) as u64);
        if stable >= tcksrx {
            ctx.set_clock_period(ps, stable);
        }
        self.pending = stale_settings(ctx, &cfg);
        self.after = Some(cfg);
    }
}
