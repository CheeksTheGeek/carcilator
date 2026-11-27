// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command/address parity (JESD79-4C §4.17).
//!
//! * PAR is even parity over ACT_n, RAS_n/A16, CAS_n/A15, WE_n/A14, the address bus (A17 only on x4), the bank-group
//!   and bank-address bits (BG1 only on x4/x8) and, for 3DS, C2:C0; CKE, ODT and CS_n are not covered; pins the
//!   device does not have count as 0 (the monolithic core ignores C2:C0). A frame is valid when the number of ones
//!   across the covered pins plus PAR is even.
//! * MR5 A2:A0 = parity latency (4/5/6/8 nCK); PL is already part of RL and WL in the core, so a valid command is
//!   executed at its own edge (the data and the other timings are the same as executing it PL clocks later).
//! * On an error in a command qualified by CS_n (while PL != 0 and parity checking is on): the command is ignored
//!   (the frame is rewritten to DES, so an errant SRE is masked into PDE, Fig 60); the first errant frame is logged
//!   for MPR page 1; MR5 A4 (status) is set; ALERT_n goes low within tPAR_ALERT_ON (here PL nCK after the error) for
//!   a width inside [tPAR_ALERT_PW min, max] (here the middle); no command is executed during tPAR_ALERT_ON +
//!   tPAR_ALERT_PW, then the device is in the precharged state (every bank closed); afterwards parity checking is
//!   OFF until the controller writes 0 to MR5 A4 (unless MR5 A9 persistent mode is on). Commands in the tPAR_UNKNOWN
//!   (PL nCK) window before the error are executed (one of the two outcomes the spec allows; the controller must
//!   not rely on either).
//! * tPAR_ALERT_RSP (persistent mode): the controller must send DES within tPAR_ALERT_RSP of ALERT_n going low.
//! * tMRD_PAR/tMOD_PAR (= tMOD + PL after an MRS that changes the parity mode, with the PL of the mode being entered or
//!   left), tXP_PAR (tXP + PL), tCKESR_PAR and tCKSRE_PAR are checked as the PL-extended forms of tMRD/tMOD/tXP/tCKESR/
//!   tCKSRE and reported under those rules.

use super::{AlertPulses, max_time};
use crate::command::{CaFrame, Command};
use crate::config::Width;
use crate::feature::{Ctx, Request};
use crate::pins::Bits;
use crate::rules::Rule;

/// The errant frame as stored for MPR page 1 (Table 76).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParityLog {
    /// A17..A0 (A16/A15/A14 are RAS_n/CAS_n/WE_n).
    pub a: u32,
    pub act_n: bool,
    pub bg: u8,
    pub ba: u8,
    pub par: bool,
    /// C2:C0.
    pub c: u8,
}

impl ParityLog {
    /// MPR location 0..2 of page 1 (MPR3 also holds the live status bits, built by the MPR module).
    pub fn mpr_byte(&self, loc: u32) -> u8 {
        match loc {
            0 => (self.a & 0xff) as u8,
            // [7] CAS_n/A15, [6] WE_n/A14, [5:0] A13..A8.
            1 => ((self.a >> 8) & 0xff) as u8,
            // [7] PAR, [6] ACT_n, [5] BG1, [4] BG0, [3] BA1, [2] BA0, [1] A17, [0] RAS_n/A16.
            2 => {
                (self.par as u8) << 7
                    | (self.act_n as u8) << 6
                    | ((self.bg >> 1) & 1) << 5
                    | (self.bg & 1) << 4
                    | ((self.ba >> 1) & 1) << 3
                    | (self.ba & 1) << 2
                    | (((self.a >> 17) & 1) as u8) << 1
                    | ((self.a >> 16) & 1) as u8
            }
            _ => 0,
        }
    }
}

/// The parity bit a controller must send with a command (even parity over the covered pins, §4.17).
pub fn compute_par(width: Width, act_n: bool, a: u32, bg: u32, ba: u32) -> bool {
    covered_ones(width, act_n as u32, a, bg, ba) & 1 == 1
}

fn covered_ones(width: Width, act_n: u32, a: u32, bg: u32, ba: u32) -> u32 {
    let amask = if width == Width::X4 { 0x3ffff } else { 0x1ffff };
    let bgmask = if width == Width::X16 { 1 } else { 3 };
    (act_n & 1) + (a & amask).count_ones() + (bg & bgmask).count_ones() + (ba & 3).count_ones()
}

/// PL in clocks of the MR5 A2:A0 code (None = disabled or reserved).
fn pl_nck(op: u32) -> u32 {
    match op & 7 {
        1 => 4,
        2 => 5,
        3 => 6,
        4 => 8,
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug)]
struct ParMrs {
    cycle: u64,
    pl: u32,
    /// The MRS changed only MR5 A2:A0 (the core exempts it from tMRD and tMOD).
    exempt_only: bool,
}

/// The CA-parity module.
#[derive(Clone, Debug)]
pub struct CaParity {
    checking: bool,
    /// MR5 A4 as the device holds it.
    flag: bool,
    log: Option<ParityLog>,
    alerts: AlertPulses,
    cke_prev: bool,
    last_rise_t: u64,
    precharge_pending: bool,
    rsp_reported: bool,
    par_mrs: Option<ParMrs>,
    pdx_cycle: Option<u64>,
    /// (entry cycle, entry time, SRE?) of the latest SRE/PDE with parity enabled.
    entry: Option<(u64, u64, bool)>,
    errors: u64,
}

impl Default for CaParity {
    fn default() -> Self {
        CaParity {
            checking: true,
            flag: false,
            log: None,
            alerts: AlertPulses::default(),
            cke_prev: false,
            last_rise_t: 0,
            precharge_pending: false,
            rsp_reported: false,
            par_mrs: None,
            pdx_cycle: None,
            entry: None,
            errors: 0,
        }
    }
}

impl CaParity {
    /// The first errant frame since the status bit was last cleared.
    pub fn log(&self) -> Option<ParityLog> {
        self.log
    }
    /// MR5 A4 (CA parity error status) as held by the device.
    pub fn error_status(&self) -> bool {
        self.flag
    }
    pub fn errors(&self) -> u64 {
        self.errors
    }
    pub(crate) fn alert_low(&self) -> bool {
        self.alerts.low()
    }

    pub(crate) fn on_reset(&mut self) {
        *self = CaParity::default();
    }

    pub(crate) fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        self.alerts.on_edge(ctx.t_ps);
        if !rising {
            return;
        }
        let prev = self.last_rise_t;
        self.last_rise_t = ctx.t_ps;
        // tCKSRE_PAR: a valid clock for tCKSRE + PL after SRE / PDE (the core checks the tCKSRE part after SRE).
        if let Some((cyc, _, sre)) = self.entry {
            let n = ctx.timings.t_lat("tCKSRE_PAR", ctx.latency).nck;
            let core_n = if sre { ctx.timings.t("tCKSRE").nck } else { 0 };
            let since = ctx.cycle as i64 - cyc as i64;
            if since > n {
                self.entry = None;
            } else if since > core_n && prev != 0 {
                let tck = ctx.cfg.tck_ps as i64;
                let (jmin, jmax) = ctx.timings.param("tJIT(per)_tot").map_or((0, 0), |p| {
                    (
                        p.min.time().map_or(0, |x| x.ps),
                        p.max.time().map_or(0, |x| x.ps),
                    )
                });
                let period = (ctx.t_ps - prev) as i64;
                if period < tck + jmin || period > tck + jmax {
                    ctx.report(
                        Rule::tCKSRE_PAR,
                        None,
                        None,
                        format!("clock period {period} ps {since} nCK after SRE/PDE (tCKSRE_PAR = {n} nCK)"),
                    );
                    self.entry = None;
                }
            }
        }
    }

    /// Check the frame; rewrite it to DES when it must be ignored.
    pub(crate) fn on_frame(&mut self, ctx: &mut Ctx, frame: &mut CaFrame) {
        let cke = frame.cke.level().unwrap_or(false);
        let was_high = self.cke_prev;
        self.cke_prev = cke;
        // End of the error window: the device is back in the precharged state (every bank closed).
        if self.precharge_pending && !self.alerts.busy() {
            self.precharge_pending = false;
            ctx.request(Request::PrechargeAll);
        }
        let cs_low = frame.cs_n.level() == Some(false);
        if self.alerts.busy() {
            // tPAR_ALERT_ON + tPAR_ALERT_PW: no command is executed.
            if cs_low {
                self.rsp_check(ctx);
            }
            frame.cs_n = Bits::known(1);
            return;
        }
        let pl = pl_nck(ctx.mr.op[5]);
        if pl == 0 || !self.checking || !cs_low || !was_high {
            return;
        }
        let width = ctx.cfg.width;
        let amask = if width == Width::X4 { 0x3ffff } else { 0x1ffff };
        let bgmask = if width == Width::X16 { 1 } else { 3 };
        let unknown = frame.act_n.unk != 0
            || frame.a.unk & amask != 0
            || frame.bg.unk & bgmask != 0
            || frame.ba.unk != 0
            || frame.par.unk != 0;
        let ones = covered_ones(
            width,
            frame.act_n.val,
            frame.a.val,
            frame.bg.val,
            frame.ba.val,
        ) + (frame.par.val & 1);
        if !unknown && ones.is_multiple_of(2) {
            return;
        }
        self.error(ctx, frame, pl, unknown);
    }

    fn error(&mut self, ctx: &mut Ctx, frame: &mut CaFrame, pl: u32, unknown: bool) {
        self.errors += 1;
        let persistent = (ctx.mr.op[5] >> 9) & 1 == 1;
        if self.log.is_none() {
            self.log = Some(ParityLog {
                a: frame.a.val,
                act_n: frame.act_n.val & 1 == 1,
                bg: frame.bg.val as u8,
                ba: frame.ba.val as u8,
                par: frame.par.val & 1 == 1,
                c: frame.c.val as u8,
            });
        }
        self.flag = true;
        ctx.request(Request::MrBits {
            mr: 5,
            mask: 1 << 4,
            val: 1 << 4,
        });
        if !persistent {
            self.checking = false;
        }
        let tck = ctx.cfg.tck_ps as u64;
        let (pw_min, pw_max) = (
            ctx.timings.t("tPAR_ALERT_PW").nck,
            max_time(ctx.timings, "tPAR_ALERT_PW").map_or(0, |t| t.nck),
        );
        let width = ((pw_min + pw_max) / 2) as u64 * tck;
        // ALERT_n low PL nCK after the errant edge (tPAR_ALERT_ON max = PL + 6 ns), at the first CK crossing.
        self.alerts.schedule(ctx.t_ps + pl as u64 * tck, width);
        self.precharge_pending = true;
        self.rsp_reported = false;
        ctx.report(
            Rule::ca_parity_error,
            None,
            None,
            format!(
                "command/address parity error ({}; PL {pl}): command ignored, ALERT_n follows",
                if unknown {
                    "PAR or a covered pin is X/Z"
                } else {
                    "odd number of ones"
                }
            ),
        );
        // The errant command is not executed: DES (CKE is kept, so an errant SRE becomes PDE).
        frame.cs_n = Bits::known(1);
    }

    fn rsp_check(&mut self, ctx: &mut Ctx) {
        let persistent = (ctx.mr.op[5] >> 9) & 1 == 1;
        if !persistent || self.rsp_reported {
            return;
        }
        let (Some(start), Some(rsp)) = (
            self.alerts.first_start(),
            max_time(ctx.timings, "tPAR_ALERT_RSP"),
        ) else {
            return;
        };
        if ctx.t_ps as i64 - start as i64 > rsp.ps {
            self.rsp_reported = true;
            ctx.report(
                Rule::tPAR_ALERT_RSP,
                None,
                None,
                format!(
                    "command {} ps after ALERT_n went low (> tPAR_ALERT_RSP {} ps): the controller must send DES",
                    ctx.t_ps - start,
                    rsp.ps
                ),
            );
        }
    }

    /// PL-extended recovery times (tMRD_PAR, tMOD_PAR, tXP_PAR, tCKESR_PAR).
    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) {
        let now = ctx.cycle;
        if let Some(p) = self.par_mrs {
            let tmod = ctx.timings.t("tMOD").nck;
            let need = tmod + p.pl as i64;
            let have = now as i64 - p.cycle as i64;
            match cmd {
                Command::Des | Command::CkeLow | Command::Nop => {}
                Command::Mrs { .. } => {
                    let core = if p.exempt_only {
                        0
                    } else {
                        ctx.timings.t("tMRD").nck
                    };
                    if have >= core && have < need {
                        ctx.report(
                            Rule::tMRD,
                            None,
                            None,
                            format!("MRS {have} nCK after a CA-parity MRS < tMRD_PAR = tMOD + PL = {need} nCK"),
                        );
                    }
                }
                _ => {
                    let core = if p.exempt_only { 0 } else { tmod };
                    if have >= core && have < need {
                        ctx.report(
                            Rule::tMOD,
                            None,
                            None,
                            format!(
                                "{} {have} nCK after a CA-parity MRS < tMOD_PAR = tMOD + PL = {need} nCK",
                                cmd.abbr()
                            ),
                        );
                    }
                }
            }
            if have >= need {
                self.par_mrs = None;
            }
        }
        let pl = ctx.latency.pl;
        match cmd {
            Command::Pdx => self.pdx_cycle = Some(now),
            Command::Des | Command::CkeLow | Command::Nop => {}
            _ => {
                if let Some(x) = self.pdx_cycle.take()
                    && pl != 0
                {
                    let txp = ctx.timings.t("tXP").nck;
                    let have = now as i64 - x as i64;
                    if have >= txp && have < txp + pl {
                        ctx.report(
                            Rule::tXP,
                            None,
                            None,
                            format!(
                                "{} {have} nCK after PDX < tXP_PAR = tXP + PL = {} nCK",
                                cmd.abbr(),
                                txp + pl
                            ),
                        );
                    }
                }
            }
        }
        match cmd {
            Command::Sre | Command::Pde if pl != 0 => {
                self.entry = Some((now, ctx.t_ps, matches!(cmd, Command::Sre)));
            }
            Command::Srx { .. } => {
                if let Some((_, t0, true)) = self.entry
                    && pl != 0
                {
                    let tck = ctx.cfg.tck_ps as i64;
                    let par = ctx.timings.t_lat("tCKESR_PAR", ctx.latency).nck * tck;
                    let base = ctx.timings.t("tCKESR").nck * tck;
                    let have = (ctx.t_ps - t0) as i64;
                    if have >= base && have < par {
                        ctx.report(
                            Rule::tCKESR_PAR,
                            None,
                            None,
                            format!(
                                "self refresh for {have} ps < tCKESR_PAR {par} ps (tCKE + 1 + PL)"
                            ),
                        );
                    }
                }
                self.entry = None;
            }
            Command::Pdx => self.entry = None,
            _ => {}
        }
    }

    /// MR5: PL mode rules and the device-owned status bit A4.
    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr == 1 && (new & 1) == 0 && pl_nck(ctx.mr.op[5]) != 0 {
            ctx.report(
                Rule::mr_combination,
                None,
                None,
                "CA parity is not allowed with the DLL off (§4.17)".into(),
            );
        }
        if mr != 5 {
            return;
        }
        // Status bit: only a 0 can be written (the DRAM blocks a 1).
        if (new >> 4) & 1 == 0 {
            if self.flag {
                self.flag = false;
                self.log = None;
            }
            self.checking = true;
        } else if !self.flag {
            ctx.request(Request::MrBits {
                mr: 5,
                mask: 1 << 4,
                val: 0,
            });
        }
        let (opl, npl) = (pl_nck(old), pl_nck(new));
        if opl == npl {
            return;
        }
        if opl != 0 && npl != 0 {
            ctx.report(
                Rule::mr_combination,
                None,
                None,
                format!("CA parity latency changed {opl} -> {npl} without disabling first (Table 75 note 2)"),
            );
        }
        if opl == 0 && (new >> 4) & 1 == 1 {
            ctx.report(
                Rule::mr_combination,
                None,
                None,
                "CA parity enabled with the parity error status bit (MR5 A4) = 1 (§4.17)".into(),
            );
        }
        if npl != 0 && (npl as i64) < ctx.timings.t("PL").nck {
            ctx.report(
                Rule::mr_combination,
                None,
                None,
                format!(
                    "PL {npl} below the {} nCK of this speed grade (Table 75)",
                    ctx.timings.t("PL").nck
                ),
            );
        }
        if npl != 0 && !ctx.mr.dll_enable() {
            ctx.report(
                Rule::mr_combination,
                None,
                None,
                "CA parity is not allowed with the DLL off (§4.17)".into(),
            );
        }
        self.par_mrs = Some(ParMrs {
            cycle: ctx.cycle,
            pl: if opl == 0 { npl } else { opl },
            exempt_only: (old ^ new) & !7 == 0,
        });
    }
}
