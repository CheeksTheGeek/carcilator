// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Read preamble training (JESD79-4C §4.20.3) and the programmable preambles (§4.20).
//!
//! **Programmable preambles.** MR4 A12 (write) and A11 (read) select 1 or 2 tCK; the 2 tCK modes exist for
//! DDR4-2400 and faster only. The core implements them: the 2 tCK read preamble is driven from RL-2 and the write
//! preamble is captured from WL - 2 tCK, tCCD = 5 is rejected, tWTR gets +1 nCK, the programmed WR +1, the legal
//! CWLs are MR2 Table 21's "2tCK" entries (or, with `Options::wpre2_cwl = Wpre2Cwl::OnePlus`, the figures'
//! "at least one clock greater than the lowest CWL" reading). The postamble is fixed at 0.5 tCK (§4.21); no 1.5 tCK
//! postamble exists in JESD79-4C.
//!
//! **Read preamble training.** MR4 A10 = 1 is legal only while the DRAM is in MPR mode (MR3 A2 = 1) - the entry
//! MRS outside MPR mode, or leaving MPR mode with the training still enabled, is reported as `RPT(mode)`. After
//! the MRS the DRAM drives DQS_t/DQS_c (at the preamble level: DQS_t low, DQS_c high) within `tSDO` = tMOD + 9 ns
//! (Table 77: the model starts at the edge tMOD after the MRS and keeps driving until the training is disabled);
//! the DQ outputs stay quiet between reads, a read burst of the core's data path toggles DQS as usual and returns
//! to the static level. "Illegal READ commands, any command during the READ process or initiating the READS
//! process" are not allowed: only RD, RDA, MRS and DES (and CKE-only commands) are accepted while the training is
//! enabled. tSDO itself is a device output guarantee (produced, not checked).

use crate::command::Command;
use crate::feature::{CommandAction, Ctx, Feature};
use crate::pins::{Bits, PinsOut};
use crate::rules::Rule;

#[derive(Clone, Debug, Default)]
pub struct ReadPreambleTraining {
    /// Training enabled (MR4 A10 = 1 entered while in MPR mode): DQS is driven from this cycle on.
    active_from: Option<u64>,
    driving: bool,
}

impl Feature for ReadPreambleTraining {
    fn name(&self) -> &'static str {
        "read_preamble_training"
    }
    crate::features::feature_any!();

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        let rpt = |op: u32| (op >> 10) & 1 == 1;
        if mr == 4 {
            if !rpt(old) && rpt(new) {
                if !ctx.mr.mpr() {
                    ctx.report(
                        Rule::rpt_mode,
                        Some("MRS"),
                        None,
                        "read preamble training enabled (MR4 A10 = 1) while the DRAM is not in MPR mode (§4.20.3)".into(),
                    );
                } else {
                    self.active_from = Some(ctx.cycle + ctx.timings.t("tMOD").nck as u64);
                }
            } else if rpt(old) && !rpt(new) {
                self.active_from = None;
            }
        }
        if mr == 3 && self.active_from.is_some() && !ctx.mr.mpr() {
            ctx.report(
                Rule::rpt_mode,
                Some("MRS"),
                None,
                "MPR mode left while read preamble training is still enabled (§4.20.3)".into(),
            );
            self.active_from = None;
        }
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        if self.active_from.is_some()
            && !cmd.is_des()
            && !matches!(
                cmd,
                Command::Rd { .. }
                    | Command::Mrs { .. }
                    | Command::Pde
                    | Command::Pdx
                    | Command::Sre
                    | Command::Srx { .. }
            )
        {
            ctx.report(
                Rule::rpt_mode,
                Some(cmd.abbr()),
                cmd.bank(),
                format!("{} while read preamble training is enabled: only reads, MRS and DES are allowed (§4.20.3)", cmd.abbr()),
            );
        }
        CommandAction::Core
    }

    fn drive(&mut self, ctx: &mut Ctx, out: &mut PinsOut) {
        let on = self.active_from.is_some_and(|c| ctx.cycle >= c);
        if on {
            if out.dqs_oe == 0 {
                let pairs = (1u32 << ctx.cfg.width.dqs_pairs()) - 1;
                out.dqs_t = Bits::known(0);
                out.dqs_c = Bits::known(pairs);
                out.dqs_oe = pairs;
                self.driving = true;
            }
        } else if self.driving {
            out.dqs_oe = 0;
            self.driving = false;
        }
    }

    fn on_reset(&mut self) {
        self.active_from = None;
        self.driving = false;
    }
}
