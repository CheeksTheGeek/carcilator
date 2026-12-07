// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TDQS (JESD79-4C §4.11, x8 only).
//!
//! The x8 DM_n/DBI_n/TDQS_t pin carries the TDQS function when MR1 A11 = 1: it "does not drive an actual level on
//! the pin", DM, write DBI and read DBI are not supported (MR5 A10/A11/A12 must be 0: Table 59, the core reports
//! the combination as MR(combination)), and TDQS_t/TDQS_c get the same termination resistance function as
//! DQS_t/DQS_c (`PinsOut::tdqs_oe` = the termination function is on; the shell applies the termination the ODT
//! feature computes for DQS to the TDQS pair too). x4 and x16 parts must keep MR1 A11 = 0 (core rule).
//!
//! While TDQS is enabled the DM_n/DBI_n pin is not interpreted: write beats are taken as if DM_n/DBI_n were high
//! (no mask, no inversion) and a read never inverts or drives DBI_n, even if the host enabled DM/DBI against the
//! rules (the combination is reported by the core, the data path behaves as if the functions were off).

use crate::config::Width;
use crate::datapath::{ReadBurst, WriteBurst};
use crate::feature::{Ctx, Feature, WriteAction};
use crate::pins::{Bits, PinsOut};

#[derive(Clone, Debug, Default)]
pub struct Tdqs {
    was_on: bool,
}

fn enabled(ctx: &Ctx) -> bool {
    ctx.cfg.width == Width::X8 && ctx.mr.tdqs()
}

impl Feature for Tdqs {
    fn name(&self) -> &'static str {
        "tdqs"
    }
    crate::features::feature_any!();

    fn on_read_burst(&mut self, ctx: &mut Ctx, burst: &mut ReadBurst) {
        if !enabled(ctx) || !burst.drive_dbi {
            return;
        }
        // Undo the read DBI the core applied: lanes sent inverted (DBI_n low) are inverted back.
        let lane = 0xffu32;
        for (d, dbi) in burst.dq.iter_mut().zip(burst.dbi_n.iter()) {
            if dbi.val & 1 == 0 && dbi.unk & 1 == 0 {
                d.val ^= lane & !d.unk;
            }
        }
        burst.drive_dbi = false;
        for b in burst.dbi_n.iter_mut() {
            *b = Bits::known(0);
        }
    }

    fn on_write_burst(&mut self, ctx: &mut Ctx, burst: &mut WriteBurst) -> WriteAction {
        if enabled(ctx) {
            for lane in burst.beats.iter_mut() {
                for b in lane.iter_mut().flatten() {
                    b.dm_n = Bits::known(0xffff);
                }
            }
        }
        WriteAction::Commit
    }

    fn drive(&mut self, ctx: &mut Ctx, out: &mut PinsOut) {
        let on = enabled(ctx);
        if on {
            out.tdqs_oe = true;
            // The pin is TDQS_t: no level is driven on it.
            out.dm_oe = 0;
        } else if self.was_on {
            out.tdqs_oe = false;
        }
        self.was_on = on;
    }
}
