// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! VrefDQ training (JESD79-4C §4.13).
//!
//! * Entry: MRS MR6 with A7 = 1 and A6 = range (A5:A0 are don't care and not captured); from then until the exit only
//!   ACT, WR(A), RD(A), PRE(A), DES and MRS are legal (`VrefDQ(sequence)`), and the first command other than DES
//!   waits tVREFDQE (150 ns, `tVREFDQE`).
//! * Each following MRS with A7 = 1 sets the VrefDQ value A5:A0 (range 1 = 60.00 % + 0.65 % x n, range 2 = 45.00 % +
//!   0.65 % x n, n = 0..50); A6 must keep the entry range (`VrefDQ(sequence)`). The internal VrefDQ is valid Vref_time
//!   (150 ns, Table 68) after the MRS: a write whose data is sampled earlier is sampled with an unsettled reference, so
//!   its data is X (and `Vref_time` is reported).
//! * Exit: MRS with A7 = 0 (A6:A0 not written; the last range and value written define the internal VrefDQ, held here
//!   in a shadow because the core stores the raw MR6). The exit MRS must come Vref_time after the last value MRS
//!   (`Vref_time`), then only DES until tVREFDQX (150 ns, `tVREFDQX`).
//! * The core exempts MR6 A7:A0 from tMRD/tMOD (§3.4.1); the replacements above are the VrefDQ timing.

use crate::command::Command;
use crate::datapath::WriteBurst;
use crate::feature::Ctx;
use crate::mr::ModeRegisters;
use crate::rules::Rule;

/// tVREFDQE, tVREFDQX (Table 67) and Vref_time (Table 68, max), in ps.
pub const T_VREFDQE_PS: u64 = 150_000;
pub const T_VREFDQX_PS: u64 = 150_000;
pub const VREF_TIME_PS: u64 = 150_000;

/// Percentage x 100 of VrefDQ range/code (Table 34: range 1 starts at 60.00 %, range 2 at 45.00 %, 0.65 % steps).
pub fn vref_percent_x100(range2: bool, code: u32) -> u32 {
    (if range2 { 4500 } else { 6000 }) + 65 * code
}

/// The VrefDQ training module.
#[derive(Clone, Debug, Default)]
pub struct VrefDq {
    training: bool,
    /// Range chosen at entry.
    range2: bool,
    /// The internal setting: (range 2, code), set by value MRSs.
    shadow: Option<(bool, u32)>,
    entry_t: Option<u64>,
    exit_t: Option<u64>,
    last_set_t: Option<u64>,
    settle_until: u64,
}

impl VrefDq {
    pub fn in_training(&self) -> bool {
        self.training
    }
    /// The internal VrefDQ setting (range 2?, code A5:A0), `None` before any value was written.
    pub fn effective(&self) -> Option<(bool, u32)> {
        self.shadow
    }
    /// Percent x 100 of the effective setting.
    pub fn percent_x100(&self) -> Option<u32> {
        self.shadow.map(|(r, c)| vref_percent_x100(r, c))
    }
    /// The effective setting or, before any was written, the MR6 contents.
    pub fn effective_or_mr(&self, mr: &ModeRegisters) -> (bool, u8) {
        match self.shadow {
            Some((r, c)) => (r, c as u8),
            None => (mr.vref_range2(), mr.vref_value() as u8),
        }
    }
    /// Time (ps) until which the internal VrefDQ is still settling.
    pub fn settle_until_ps(&self) -> u64 {
        self.settle_until
    }

    pub(crate) fn on_reset(&mut self) {
        *self = VrefDq::default();
    }

    pub(crate) fn on_command(&mut self, ctx: &mut Ctx, cmd: &Command) {
        if cmd.is_des() || matches!(cmd, Command::Nop) {
            return;
        }
        let t = ctx.t_ps;
        if self.training {
            if let Some(e) = self.entry_t
                && t < e + super::lit("tVREFDQE", T_VREFDQE_PS)
            {
                ctx.report(
                    Rule::tVREFDQE,
                    None,
                    cmd.bank(),
                    format!(
                        "{} {} ps after entering VrefDQ training < tVREFDQE {T_VREFDQE_PS} ps",
                        cmd.abbr(),
                        t - e
                    ),
                );
            }
            let legal = matches!(
                cmd,
                Command::Act { .. }
                    | Command::Wr { .. }
                    | Command::Rd { .. }
                    | Command::Pre { .. }
                    | Command::Prea
                    | Command::Mrs { .. }
            );
            if !legal {
                ctx.report(
                    Rule::vref_seq,
                    None,
                    cmd.bank(),
                    format!(
                        "{} is not a legal command in VrefDQ training mode (ACT, WR, WRA, RD, RDA, PRE, DES, MRS)",
                        cmd.abbr()
                    ),
                );
            }
        } else if let Some(x) = self.exit_t {
            if t < x + super::lit("tVREFDQX", T_VREFDQX_PS) {
                ctx.report(
                    Rule::tVREFDQX,
                    None,
                    cmd.bank(),
                    format!(
                        "{} {} ps after leaving VrefDQ training < tVREFDQX {T_VREFDQX_PS} ps",
                        cmd.abbr(),
                        t - x
                    ),
                );
            } else {
                self.exit_t = None;
            }
        }
    }

    /// MR6 writes (the core has already stored the raw opcode).
    pub(crate) fn on_mrs(&mut self, ctx: &mut Ctx, mr: u32, old: u32, new: u32) {
        if mr != 6 {
            return;
        }
        let t = ctx.t_ps;
        let a7_old = (old >> 7) & 1 == 1;
        let a7_new = (new >> 7) & 1 == 1;
        match (a7_old, a7_new) {
            (false, true) => {
                self.training = true;
                self.range2 = (new >> 6) & 1 == 1;
                self.entry_t = Some(t);
                self.last_set_t = None;
                self.exit_t = None;
            }
            (_, true) if self.training => {
                let range2 = (new >> 6) & 1 == 1;
                if range2 != self.range2 {
                    ctx.report(
                        Rule::vref_seq,
                        None,
                        None,
                        "MR6 A6 (VrefDQ range) changed inside training mode: it must stay as selected at entry".into(),
                    );
                }
                self.shadow = Some((self.range2, new & 0x3f));
                self.last_set_t = Some(t);
                self.settle_until = t + super::lit("Vref_time", VREF_TIME_PS);
            }
            (true, false) => {
                if let Some(s) = self.last_set_t
                    && t < s + super::lit("Vref_time", VREF_TIME_PS)
                {
                    ctx.report(
                        Rule::vref_time,
                        None,
                        None,
                        format!(
                            "VrefDQ training exit {} ps after the last value MRS < Vref_time {VREF_TIME_PS} ps",
                            t - s
                        ),
                    );
                }
                self.training = false;
                self.exit_t = Some(t);
            }
            _ => {}
        }
    }

    /// A write sampled while the internal VrefDQ is still moving has unreliable data.
    pub(crate) fn on_write_burst(&mut self, ctx: &mut Ctx, b: &mut WriteBurst) {
        let mut hit = false;
        for lane in b.beats.iter_mut() {
            for beat in lane.iter_mut().flatten() {
                if beat.t_ps < self.settle_until {
                    beat.setup_hold = true;
                    hit = true;
                }
            }
        }
        if hit {
            ctx.report(
                Rule::vref_time,
                Some("WR"),
                Some((b.bg, b.ba)),
                format!(
                    "write data sampled before VrefDQ settled (Vref_time {VREF_TIME_PS} ps after the VrefDQ MRS): data is X"
                ),
            );
        }
    }
}
