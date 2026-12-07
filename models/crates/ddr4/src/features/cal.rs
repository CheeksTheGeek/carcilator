// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CS_n to command/address latency, CAL (JESD79-4C §4.15).
//!
//! With MR4 A8:A6 = CAL (3, 4, 5, 6 or 8 clocks, Table 72) the DRAM samples CS_n at a CK rising edge and the
//! command/address pins (ACT_n, RAS_n/CAS_n/WE_n, A, BG, BA, C, PAR) `tCAL` clocks later (Fig 39); consecutive
//! commands overlap (Fig 40). A command therefore executes at edge `e` iff CS_n was registered low at edge
//! `e - CAL`; CKE and ODT keep their own timing (Figs 45-47: CKE falls with the command, "ODT timing relationship
//! relative to the command/address bus as when CAL is disabled", §4.24.7 note 6), and the read latency RL is
//! counted from the command edge `e` (not from the CS_n edge; JESD79-4C does not state it in prose: Figs 122-123
//! label RL from the command cycle - features.md UNRESOLVED part 2 item 4).
//!
//! Rules: the programmed CAL must be at least tCAL(min) = max(3 nCK, 3.748 ns) (Tables 70/71); an MRS that enables or
//! changes CAL, or any MRS while CAL is on, is followed by tMOD_CAL = tMOD + tCAL before the next command (Figs
//! 41/42) and by tMRD_CAL = tMOD + tCAL before the next MRS (Figs 43/44), computed with the new setting; with
//! gear-down enabled odd CAL values are unsupported (checked by `gear_down`).
//!
//! Limits of the model: tIS/tIH are checked by the core on the raw pins at the command edge (the CS_n edge is
//! where a real DRAM's CS_n setup applies); the command pins are not setup-checked at the delayed edge.

use crate::command::{CaFrame, Command};
use crate::device::mrs_exemptions;
use crate::feature::{CommandAction, Ctx, Feature, FrameAction};
use crate::pins::Bits;
use crate::rules::Rule;
use std::collections::VecDeque;

/// The longest CAL setting (Table 72: 8 clocks).
const MAX_CAL: u64 = 8;

#[derive(Clone, Debug, Default)]
pub struct Cal {
    /// CS_n level registered at the last rising edges: (cycle, level; `None` = X/Z). Only edges after the last
    /// change of the CAL setting count (an MRS that changes CAL discards the pulses of the old regime).
    hist: VecDeque<(u64, Option<bool>)>,
    /// The last MRS: (cycle, CAL after it, it was exempt from tMOD, it was exempt from tMRD, it changed CAL).
    last_mrs: Option<LastMrs>,
}

#[derive(Clone, Copy, Debug)]
struct LastMrs {
    cycle: u64,
    cal: u64,
    mod_exempt: bool,
    mrd_exempt: bool,
    changed_cal: bool,
}

impl Cal {
    /// The effective latency for the frame at `cycle`: CS_n registered at `cycle - cal` (high when the history does
    /// not reach back that far or was discarded).
    fn shifted_cs(&self, cycle: u64, cal: u64) -> Bits {
        let want = cycle - cal.min(cycle);
        match self.hist.iter().find(|(c, _)| *c == want) {
            Some((_, Some(l))) => Bits::bit(*l),
            Some((_, None)) => Bits::x(1),
            None => Bits::bit(true),
        }
    }
}

impl Feature for Cal {
    fn name(&self) -> &'static str {
        "cal"
    }
    crate::features::feature_any!();

    fn on_frame(&mut self, ctx: &mut Ctx, frame: &mut CaFrame) -> FrameAction {
        let cal = ctx.mr.cal().unwrap_or(0) as u64;
        let level = frame.cs_n.level();
        self.hist.push_back((frame.cycle, level));
        while self.hist.len() > (MAX_CAL as usize + 2) {
            self.hist.pop_front();
        }
        if cal != 0 {
            frame.cs_n = self.shifted_cs(frame.cycle, cal);
        }
        FrameAction::Decode
    }

    fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        let cal = ctx.mr.cal().unwrap_or(0) as u64;
        let cal_bits = 7 << 6;
        let changed_cal = mr == 4 && (old ^ new) & cal_bits != 0;
        if changed_cal {
            // The CS_n pulses up to and including the MRS belong to the old regime (the MRS itself and the DES
            // that follow it were sampled without or with the old latency).
            self.hist.retain(|(c, _)| *c > ctx.cycle);
            // The programmed latency must be at least tCAL(min) (Tables 70/71).
            if cal != 0 {
                let min = ctx.timings.t("tCAL");
                if (cal as i64) < min.nck {
                    ctx.report(
                        Rule::tCAL,
                        None,
                        None,
                        format!(
                            "MR4 CAL = {cal} nCK < tCAL(min) {} nCK (max(3 nCK, 3.748 ns))",
                            min.nck
                        ),
                    );
                }
            }
        }
        let (mod_ex, mrd_ex) = mrs_exemptions(mr);
        let ch = old ^ new;
        self.last_mrs = Some(LastMrs {
            cycle: ctx.cycle,
            cal,
            mod_exempt: ch != 0 && ch & !mod_ex == 0,
            mrd_exempt: ch != 0 && ch & !mrd_ex == 0,
            changed_cal,
        });
    }

    fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) -> CommandAction {
        let Some(l) = self.last_mrs else {
            return CommandAction::Core;
        };
        if cmd.is_des()
            || matches!(cmd, Command::Nop | Command::Pde | Command::Pdx | Command::Srx { .. })
        {
            return CommandAction::Core;
        }
        // The MRS being processed right now registered itself in `on_mrs` (after this hook); a command at the same
        // cycle as `last_mrs` is the MRS of the previous call chain and cannot be compared.
        if l.cal == 0 || ctx.cycle <= l.cycle {
            return CommandAction::Core;
        }
        // tMOD + tCAL with the new setting; never below tCAL(min).
        let tcal = (l.cal as i64).max(ctx.timings.t("tCAL").nck);
        let need = ctx.timings.t("tMOD").nck + tcal;
        let need_mrd = need + crate::features::lit_i("tMRD_tCAL");
        let need_mod = need + crate::features::lit_i("tMOD_tCAL");
        let have = (ctx.cycle - l.cycle) as i64;
        if matches!(cmd, Command::Mrs { .. }) {
            let need = need_mrd;
            if (l.changed_cal || !l.mrd_exempt) && have < need {
                ctx.report(
                    Rule::tMRD_tCAL,
                    Some("MRS"),
                    None,
                    format!("MRS {have} nCK after the previous MRS < tMRD_CAL = tMOD + tCAL = {need} nCK"),
                );
            }
        } else if !l.mod_exempt && have < need_mod {
            let need = need_mod;
            ctx.report(
                Rule::tMOD_tCAL,
                Some(cmd.abbr()),
                cmd.bank(),
                format!("{} {have} nCK after an MRS < tMOD_CAL = tMOD + tCAL = {need} nCK", cmd.abbr()),
            );
        }
        CommandAction::Core
    }
}
