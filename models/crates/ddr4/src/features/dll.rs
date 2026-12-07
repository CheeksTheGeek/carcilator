// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DLL-off mode and the DLL on/off switching procedures (JESD79-4C §4.4, §4.5).
//!
//! * **DLL-off mode** is MR1 A0 = 0. Only CL = 10 with CWL = 9 is supported, and the speed-bin tables do not apply
//!   (the core's MR legality knows it); CA parity is not allowed; the maximum clock frequency is tCKDLL_OFF: the
//!   clock period must stay in `tCK(DLL_OFF)` = 8 ns .. 20 ns (Table 169/170; "no minimum frequency" in the prose
//!   against 20 ns in the table: both limits are checked). tDQSCK starts (AL + CL - 1) cycles after a read command
//!   instead of (AL + CL): the core's read latency is RL = AL + CL - 1 while the DLL is off (Fig 14, a core edit in
//!   `recompute_latency`); the read data pins change at the clock edges as in DLL-on mode (tDQSCK(DLL_off) is vendor
//!   specific and produced at its nominal 0 like tDQSCK(DLL on)). tDQSQ/tQH are unaffected.
//! * **DLL on -> off** (§4.4.2): from idle, RTT_NOM disabled before the MRS (checked against the previous MR1), MRS MR1
//!   A0 = 0, tMOD, SRE, change frequency (`freq_change`), SRX, tXS_FAST/tXS_ABORT/tXS and the MRS updates of CL and
//!   CWL (the core's tMOD/tXS rules and legality). The clock limit above applies from the first SRX after the MRS (the
//!   old clock runs until the frequency change in self refresh) - or from the MRS when DLL-off is selected at
//!   initialization.
//! * **DLL off -> on** (§4.4.3): after tXS (not tXS_FAST: MR1 A0 is not in the fast MRS list) MRS MR1 A0 = 1, tMRD,
//!   MRS MR0 A8 = 1 (DLL reset), tMRD, remaining MRS; reads wait tDLLK after the reset; CKE must stay high until tDLLK
//!   after the DLL reset (PDE/SRE inside that window is reported as `tDLLK`). A read after the DLL was enabled and
//!   before a DLL reset is reported as `tDLLK`.
//!
//! Asynchronous ODT in DLL-off mode (tAONAS, tAOFAS, tADC) belongs to the ODT feature.

use crate::command::Command;
use crate::feature::{CommandAction, Ctx, Feature};
use crate::rules::Rule;

#[derive(Clone, Debug, Default)]
pub struct Dll {
    /// MR1 A0 = 1 was seen since reset (a DLL-off MRS is then a run-time switch, not a DLL-off initialization).
    was_on: bool,
    /// A run-time DLL-off switch happened: the slow clock is checked from the next SRX.
    pending_switch: bool,
    /// The clock limit of DLL-off mode applies.
    check_clock: bool,
    in_sr: bool,
    prev_rise_t: Option<u64>,
    /// The DLL was enabled by MR1 A0 0 -> 1 and has not been reset since.
    needs_reset: bool,
    /// Switching off -> on: CKE must stay high until this cycle (DLL reset + tDLLK).
    relock_until: Option<u64>,
    switching_on: bool,
}

impl Feature for Dll {
    fn name(&self) -> &'static str {
        "dll"
    }
    crate::features::feature_any!();

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        match mr {
            1 => {
                let was = old & 1 == 1;
                let now = new & 1 == 1;
                if was && !now {
                    // DLL on -> off.
                    if (old >> 8) & 7 != 0 {
                        ctx.report(
                            Rule::dll_off,
                            Some("MRS"),
                            None,
                            "RTT_NOM must be disabled (high-Z) before the MRS that disables the DLL (§4.4.2 step 1)".into(),
                        );
                    }
                    if self.was_on {
                        self.pending_switch = true;
                    } else {
                        self.check_clock = true;
                    }
                    if ctx.mr.pl().unwrap_or(0) != 0 {
                        ctx.report(
                            Rule::dll_off,
                            Some("MRS"),
                            None,
                            "CA parity is not allowed in DLL-off mode (§4.5)".into(),
                        );
                    }
                } else if !was && now {
                    // DLL off -> on: needs a DLL reset.
                    self.needs_reset = true;
                    self.switching_on = true;
                    self.check_clock = false;
                    self.pending_switch = false;
                }
                if now {
                    self.was_on = true;
                }
            }
            0 => {
                if (new >> 8) & 1 == 1 {
                    self.needs_reset = false;
                    if self.switching_on {
                        self.relock_until =
                            Some(ctx.cycle + ctx.timings.t("tDLLK").nck as u64);
                        self.switching_on = false;
                    }
                }
            }
            5 => {
                let dll_off = ctx.mr.written[1] && !ctx.mr.dll_enable();
                if dll_off && ctx.mr.pl().unwrap_or(0) != 0 {
                    ctx.report(
                        Rule::dll_off,
                        Some("MRS"),
                        None,
                        "CA parity is not allowed in DLL-off mode (§4.5)".into(),
                    );
                }
            }
            _ => {}
        }
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        match cmd {
            Command::Sre => {
                self.in_sr = true;
                self.prev_rise_t = None;
                if let Some(u) = self.relock_until
                    && ctx.cycle < u
                {
                    ctx.report(
                        Rule::tDLLK,
                        Some("SRE"),
                        None,
                        format!("self refresh entry {} nCK before tDLLK after the DLL reset of the off -> on switch (§4.4.3 step 5)", u - ctx.cycle),
                    );
                }
            }
            Command::Pde => {
                if let Some(u) = self.relock_until
                    && ctx.cycle < u
                {
                    ctx.report(
                        Rule::tDLLK,
                        Some("PDE"),
                        None,
                        format!("power-down entry {} nCK before tDLLK after the DLL reset of the off -> on switch (§4.4.3 step 5)", u - ctx.cycle),
                    );
                }
            }
            Command::Srx { .. } => {
                self.in_sr = false;
                self.prev_rise_t = None;
                if self.pending_switch {
                    self.pending_switch = false;
                    self.check_clock = true;
                }
            }
            Command::Rd { .. } if ctx.mr.written[1] && !ctx.mr.dll_enable() => {
                if ctx.mr.cl() != Some(10) || ctx.mr.cwl() != Some(9) {
                    ctx.report(
                        Rule::dll_off,
                        Some(cmd.abbr()),
                        cmd.bank(),
                        format!(
                            "read in DLL-off mode with CL = {:?}, CWL = {:?}: only CL = 10 with CWL = 9 is supported (§4.5)",
                            ctx.mr.cl(),
                            ctx.mr.cwl()
                        ),
                    );
                }
            }
            Command::Rd { .. } if self.needs_reset && ctx.mr.dll_enable() => {
                ctx.report(
                    Rule::tDLLK,
                    Some(cmd.abbr()),
                    cmd.bank(),
                    "read after the DLL was enabled (MR1 A0 = 1) and before the DLL reset (MR0 A8 = 1) (§4.4.3 steps 6-7)".into(),
                );
            }
            _ => {}
        }
        if let Some(u) = self.relock_until
            && ctx.cycle >= u
        {
            self.relock_until = None;
        }
        CommandAction::Core
    }

    fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        if !rising {
            return;
        }
        let t = ctx.t_ps;
        if self.check_clock
            && !self.in_sr
            && let Some(p) = self.prev_rise_t
        {
            let period = (t - p) as i64;
            let param = ctx.timings.param("tCK(DLL_OFF)");
            let min = param.and_then(|p| p.min.time()).map(|x| x.ps);
            let max = param.and_then(|p| p.max.time()).map(|x| x.ps);
            if let Some(min) = min
                && period < min
            {
                ctx.report(
                    Rule::tCK_DLL_OFF,
                    None,
                    None,
                    format!("clock period {period} ps < tCK(DLL_OFF) min {min} ps in DLL-off mode (§4.5)"),
                );
            }
            if let Some(max) = max
                && period > max
            {
                ctx.report(
                    Rule::tCK_DLL_OFF,
                    None,
                    None,
                    format!("clock period {period} ps > tCK(DLL_OFF) max {max} ps in DLL-off mode (Table 169/170)"),
                );
            }
        }
        self.prev_rise_t = Some(t);
    }

    fn on_reset(&mut self) {
        *self = Dll::default();
    }
}
