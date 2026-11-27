// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Temperature-controlled refresh and low power auto self refresh (JESD79-4C §4.8, §4.27.1).
//!
//! **Source.** The model's temperature is `Device::set_temperature_c` (degrees Celsius); `Options::hot` makes the
//! initial value 90 C (else 25 C).
//!
//! **Refresh range.** tREFI is 7.8 us up to 85 C and 3.9 us from 85 to 95 C (Table 168 note 6): the effective range
//! is "hot" when the temperature is above 85 C or when temperature-controlled refresh is enabled in its extended
//! range (MR4 A3 = 1, A2 = 1, §4.8.2: the controller refreshes at the extended-range tREFI and the DRAM adjusts
//! internally by skipping external REF - not observable). `Ctx::set_hot` re-resolves the timings of the core
//! (tREFI1/2/4, the refresh debt limits) whenever the range changes.
//!
//! **Retention checks** (`TEMP(range)`, reported once per excursion):
//! * TCR normal mode (A3 = 1, A2 = 0): TCASE must not exceed 85 C (§4.8.1: "the system guarantees"); TCR extended
//!   mode and TCR disabled: not above 95 C (§4.8.2, Table 168).
//! * Low power auto self refresh, MR2 A7:A6 (Tables 86/87; the generated table reads A7 A6): 00 manual normal
//!   (<= 85 C), 10 manual extended (<= 95 C), 01 manual reduced (<= 45 C), 11 ASR (all ranges; no check). The peak
//!   temperature since the self refresh entry is compared at the exit (a manual mode may not be changed in self
//!   refresh, so one comparison covers the whole stay).
//!
//! The internal skipping of REF below 45 C (at most 3/4 in normal, 7/8 in extended range) is automatic and not
//! observable at the pins. The temperature sensor status of MPR page 2 (MR3 A5, MPR0 [4:3]) has no encoding in the
//! specification (features.md UNRESOLVED 1) and is not modelled.

use crate::command::Command;
use crate::feature::{CommandAction, Ctx, Feature};
use crate::rules::Rule;

/// 85 C: the normal operating range limit.
pub const T_NORMAL_MAX_C: i32 = 85;
/// 95 C: the extended operating range limit.
pub const T_EXTENDED_MAX_C: i32 = 95;
/// 45 C: the LP ASR reduced range limit.
pub const T_REDUCED_MAX_C: i32 = 45;

/// MR2 A7:A6 of Tables 86/87.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LpAsr {
    ManualNormal,
    ManualExtended,
    ManualReduced,
    Auto,
}

/// The LP ASR mode of an MR2 opcode (A7 = bit 7, A6 = bit 6).
pub fn lpasr(mr2: u32) -> LpAsr {
    match (mr2 >> 6) & 3 {
        0b00 => LpAsr::ManualNormal,
        0b10 => LpAsr::ManualExtended,
        0b01 => LpAsr::ManualReduced,
        _ => LpAsr::Auto,
    }
}

/// The refresh range tREFI is taken from: hot (85 < T <= 95 C) when above 85 C or in the TCR extended range.
pub fn refresh_hot(temp_c: i32, mr4: u32) -> bool {
    let tcr = (mr4 >> 3) & 1 == 1;
    let ext = (mr4 >> 2) & 1 == 1;
    temp_c > T_NORMAL_MAX_C || (tcr && ext)
}

#[derive(Clone, Debug, Default)]
pub struct Temperature {
    last_hot: Option<bool>,
    /// The TCR / absolute range excursion is currently reported.
    tcr_reported: bool,
    in_sr: bool,
}

impl Temperature {
    fn update(&mut self, ctx: &mut Ctx) {
        let hot = refresh_hot(ctx.temp_c, ctx.mr.op[4]);
        if self.last_hot != Some(hot) {
            self.last_hot = Some(hot);
            ctx.set_hot(hot);
        }
        let tcr = (ctx.mr.op[4] >> 3) & 1 == 1;
        let ext = (ctx.mr.op[4] >> 2) & 1 == 1;
        let (limit, label) = if tcr && !ext {
            (T_NORMAL_MAX_C, "TCR normal mode (§4.8.1)")
        } else if tcr {
            (T_EXTENDED_MAX_C, "TCR extended mode (§4.8.2)")
        } else {
            (T_EXTENDED_MAX_C, "operating range (Table 168 note 6)")
        };
        if ctx.temp_c > limit {
            if !self.tcr_reported {
                self.tcr_reported = true;
                ctx.report(
                    Rule::temp_range,
                    None,
                    None,
                    format!(
                        "{} C above the {limit} C limit of the {label}: data retention is not guaranteed",
                        ctx.temp_c
                    ),
                );
            }
        } else {
            self.tcr_reported = false;
        }
    }
}

impl Feature for Temperature {
    fn name(&self) -> &'static str {
        "temperature"
    }
    crate::features::feature_any!();

    fn on_edge(&mut self, ctx: &mut Ctx, rising: bool) {
        if rising && !self.in_sr {
            self.update(ctx);
        }
    }

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, _old: u32, _new: u32) {
        if mr == 4 {
            self.update(ctx);
        }
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        match cmd {
            Command::Sre => {
                self.update(ctx);
                self.in_sr = true;
            }
            Command::Srx { .. } => {
                self.in_sr = false;
                let (limit, label) = match lpasr(ctx.mr.op[2]) {
                    LpAsr::ManualNormal => (Some(T_NORMAL_MAX_C), "manual normal range (Table 87)"),
                    LpAsr::ManualExtended => {
                        (Some(T_EXTENDED_MAX_C), "manual extended range (Table 87)")
                    }
                    LpAsr::ManualReduced => (Some(T_REDUCED_MAX_C), "manual reduced range (Table 87)"),
                    LpAsr::Auto => (None, ""),
                };
                if let Some(limit) = limit
                    && ctx.temp_peak_c > limit
                {
                    ctx.report(
                        Rule::temp_range,
                        Some("SRX"),
                        None,
                        format!(
                            "{} C during self refresh above the {limit} C limit of LP ASR {label}: data retention is not guaranteed",
                            ctx.temp_peak_c
                        ),
                    );
                }
                self.update(ctx);
            }
            _ => {}
        }
        CommandAction::Core
    }

    fn on_reset(&mut self) {
        self.last_hot = None;
        self.tcr_reported = false;
        self.in_sr = false;
    }
}
