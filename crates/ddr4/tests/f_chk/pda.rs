// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the per-DRAM addressability rules (JESD79-4C §4.14): tMRD_PDA, tMOD_PDA, tPDA_S, tPDA_H, and the tMOD
//! between the PDA-enabling MRS and the first qualified MRS.

use crate::common::feat::*;
use crate::common::*;
use ddr4::{Density, Rule, Width};

fn ready(enabled: bool) -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    if enabled {
        h.mrs_set(3, |op| op | 1 << 4);
    }
    h
}

fn frac_ceil(micro: i64, tck: i64) -> u64 {
    (-((-micro * tck).div_euclid(1_000_000))) as u64
}

/// An MRS qualified by DQ0 with the given eye (DQ0 stable before the first rising edge) and hold after the last
/// falling edge.
fn pda_mrs(h: &mut Harness, mr: u32, op: u32, dq0: bool, eye: u64, hold: u64) -> u64 {
    let wl = h.dev.latency().wl() as u64;
    let mask = 0xffu32;
    let c = h.tick_ex(Cmd::Mrs { mr, op }, Ex::default());
    let times = h.dqs_burst(1, c + wl, 8, 1);
    h.dq_at(times[0] - eye, if dq0 { mask } else { 0 }, 0, mask);
    h.dq_at(times[7] + hold, 0, mask, mask);
    c
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // MRS to MRS in PDA mode: AL + CWL + BL/2 - 0.5 tCK + tMRD_PDA + PL.
    case!(Rule::tMRD_PDA, &[], |bad| {
        let mut h = ready(true);
        let tck = h.tck;
        let lat = *h.dev.latency();
        let need_ps = (lat.al + lat.cwl + lat.pl + 4) as u64 * tck - tck / 2
            + h.dev.timings().t("tMRD_PDA").ps as u64;
        let k = need_ps.div_ceil(tck) - bad as u64;
        let op = h.dev.mode_registers().op[1];
        let c = pda_mrs(&mut h, 1, op, true, tck / 2, tck / 2);
        h.until_x(c + k);
        pda_mrs(&mut h, 1, op, true, tck / 2, tck / 2);
        h.des_x(40);
        h
    });
    // After the exit MRS the next command waits tMOD_PDA.
    case!(Rule::tMOD_PDA, &[], |bad| {
        let mut h = ready(true);
        let tck = h.tck;
        let op = h.dev.mode_registers().op[3] & !(1 << 4);
        let x = pda_mrs(&mut h, 3, op, false, tck / 2, tck / 2);
        let need = h.dev.timings().t("tMOD_PDA").nck as u64;
        h.at_cycle_x(
            x + need - bad as u64,
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
            Ex::default(),
        );
        h.des_x(5);
        h
    });
    // DQ0 stable tPDA_S (0.25 tCK) before the first DQS rising edge.
    case!(Rule::tPDA_S, &[], |bad| {
        let mut h = ready(true);
        let tck = h.tck;
        let d = frac_ceil(250_000, tck as i64) - bad as u64;
        let op = h.dev.mode_registers().op[1];
        pda_mrs(&mut h, 1, op, false, d, tck / 2);
        h.des_x(40);
        h
    });
    // DQ0 stable tPDA_H after the last DQS falling edge.
    case!(Rule::tPDA_H, &[], |bad| {
        let mut h = ready(true);
        let tck = h.tck;
        let d = frac_ceil(250_000, tck as i64) - bad as u64;
        let op = h.dev.mode_registers().op[1];
        pda_mrs(&mut h, 1, op, false, tck / 2, d);
        h.des_x(40);
        h
    });
    v
}

/// The first qualified MRS waits tMOD after the PDA-enabling MRS (reported as tMOD).
pub fn extended_cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::tMOD, &[], |bad| {
        let mut h = ready(false);
        let tck = h.tck;
        let op3 = h.dev.mode_registers().op[3] | 1 << 4;
        let e = h.tick_ex(Cmd::Mrs { mr: 3, op: op3 }, Ex::default());
        let need = h.dev.timings().t("tMOD").nck as u64;
        h.until_x(e + need - bad as u64);
        let op = h.dev.mode_registers().op[1];
        pda_mrs(&mut h, 1, op, true, tck / 2, tck / 2);
        h.des_x(40);
        h
    });
    v
}
